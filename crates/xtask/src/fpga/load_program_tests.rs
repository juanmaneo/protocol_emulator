// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the Arty program loader. They exercise the user-facing Python CLI until
//! that utility itself is replaced; the test orchestration and assertions live in Rust/xtask.

use std::fs;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use nix::poll::{PollFd, PollFlags, poll};
use nix::pty::openpty;
use nix::unistd::{read, ttyname};

use crate::tools::Scratch;

const IMEM_WORDS: usize = 64;
const NOP: u16 = 0xe000;

fn scratch(root: &Path) -> Result<Scratch, Box<dyn std::error::Error>> {
    Ok(Scratch::new(root, "load-program-test")?)
}

fn write_text(directory: &Path, name: &str, text: &str) -> Result<PathBuf, std::io::Error> {
    let path = directory.join(name);
    fs::write(&path, text)?;
    Ok(path)
}

fn invoke(root: &Path, args: &[&std::ffi::OsStr]) -> Result<Output, std::io::Error> {
    Command::new("python3")
        .current_dir(root)
        .args(["-W", "error", "fpga/load_program.py"])
        .args(args)
        .output()
}

fn listing(dir: &Path, contents: &str) -> Result<PathBuf, std::io::Error> {
    write_text(dir, "program.hex", contents)
}

fn expected_imem(words: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(1 + IMEM_WORDS * 2);
    bytes.push(0x00);
    for index in 0..IMEM_WORDS {
        bytes.extend(words.get(index).copied().unwrap_or(NOP).to_be_bytes());
    }
    bytes
}

#[test]
fn imem_listing_skips_comments_pads_with_nops_and_streams_high_byte_first()
-> Result<(), Box<dyn std::error::Error>> {
    let root = crate::workspace_root()?;
    let scratch = scratch(root)?;
    let program = listing(scratch.path(), "# header\nC802  # first\n\n0xCC80\n")?;
    let dump = scratch.path().join("stream.bin");
    let output = invoke(
        root,
        &[
            std::ffi::OsStr::new("--dump"),
            dump.as_os_str(),
            program.as_os_str(),
        ],
    )?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(dump)?, expected_imem(&[0xc802, 0xcc80]));
    Ok(())
}

#[test]
fn invalid_or_oversized_imem_listings_are_rejected() -> Result<(), Box<dyn std::error::Error>> {
    let root = crate::workspace_root()?;
    let scratch = scratch(root)?;
    let too_long = listing(scratch.path(), &"E000\n".repeat(IMEM_WORDS + 1))?;
    let output = invoke(root, &[too_long.as_os_str()])?;
    assert!(!output.status.success());

    for (name, contents) in [("text.hex", "XYZ\n"), ("wide.hex", "1FFFF\n")] {
        let program = write_text(scratch.path(), name, contents)?;
        let output = invoke(root, &[program.as_os_str()])?;
        assert!(!output.status.success(), "accepted {name}");
    }
    Ok(())
}

#[test]
fn efpga_and_view_commands_precede_the_imem_image() -> Result<(), Box<dyn std::error::Error>> {
    let root = crate::workspace_root()?;
    let scratch = scratch(root)?;
    let program = listing(scratch.path(), "C802\n")?;
    let config = write_text(
        scratch.path(),
        "config.hex",
        &format!(
            "# eFPGA configuration\n{}  # final byte\n",
            (0..22)
                .map(|byte| format!("{byte:02X} "))
                .collect::<String>()
        ),
    )?;
    let dump = scratch.path().join("stream.bin");
    let config_arg = format!("2={}", config.display());
    let output = Command::new("python3")
        .current_dir(root)
        .args([
            "-W",
            "error",
            "fpga/load_program.py",
            "--view",
            "6",
            "--efpga",
        ])
        .arg(config_arg)
        .arg("--dump")
        .arg(&dump)
        .arg(&program)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stream = fs::read(dump)?;
    assert_eq!(stream[0], 0x26);
    assert_eq!(stream[1], 0x12);
    assert_eq!(&stream[2..24], (0_u8..22).collect::<Vec<_>>());
    assert_eq!(stream[24], 0x00);
    assert_eq!(&stream[25..27], &[0xc8, 0x02]);
    assert_eq!(stream.len(), 1 + 1 + 22 + 1 + IMEM_WORDS * 2);
    Ok(())
}

#[test]
fn efpga_configuration_must_contain_22_bytes() -> Result<(), Box<dyn std::error::Error>> {
    let root = crate::workspace_root()?;
    let scratch = scratch(root)?;
    let program = listing(scratch.path(), "E000\n")?;
    let config = write_text(scratch.path(), "short.hex", &"00 ".repeat(21))?;
    let config_arg = format!("0={}", config.display());
    let output = Command::new("python3")
        .current_dir(root)
        .args(["-W", "error", "fpga/load_program.py", "--efpga"])
        .arg(config_arg)
        .arg(&program)
        .output()?;
    assert!(!output.status.success());
    Ok(())
}

#[cfg(unix)]
#[test]
fn serial_cli_transmits_the_complete_stream_to_a_pseudoterminal()
-> Result<(), Box<dyn std::error::Error>> {
    let root = crate::workspace_root()?;
    let scratch = scratch(root)?;
    let program = listing(scratch.path(), "C802\n")?;
    let pty = openpty(None, None)?;
    let port = ttyname(&pty.slave)?;
    let expected = expected_imem(&[0xc802]);
    let child = Command::new("python3")
        .current_dir(root)
        .args(["-W", "error", "fpga/load_program.py", "--port"])
        .arg(port)
        .arg(&program)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()?;

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut received = Vec::with_capacity(expected.len());
    while received.len() < expected.len() && Instant::now() < deadline {
        let mut descriptors = [PollFd::new(pty.master.as_fd(), PollFlags::POLLIN)];
        if poll(&mut descriptors, 100_u16)? == 0 {
            continue;
        }
        let mut bytes = [0_u8; 256];
        let count = read(&pty.master, &mut bytes)?;
        received.extend_from_slice(&bytes[..count]);
    }
    let output = child.wait_with_output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(received, expected);
    Ok(())
}
