// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Exercises the Arty program loader through the public `cargo xtask fpga-load` CLI.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use common::Scratch;
use nix::poll::{PollFd, PollFlags, poll};
use nix::pty::openpty;
use nix::sys::termios::{BaudRate, ControlFlags, cfgetispeed, cfgetospeed, tcgetattr};
use nix::unistd::{read, ttyname};

const IMEM_WORDS: usize = 64;
const NOP: u16 = 0xe000;

fn write_text(directory: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
    let path = directory.join(name);
    fs::write(&path, text)?;
    Ok(path)
}

fn listing(directory: &Path, contents: &str) -> io::Result<PathBuf> {
    write_text(directory, "program.hex", contents)
}

fn invoke(root: &Path, arguments: &[&OsStr]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(root)
        .arg("fpga-load")
        .args(arguments)
        .output()
}

fn expected_imem(words: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(1 + 2 * IMEM_WORDS);
    bytes.push(0);
    for index in 0..IMEM_WORDS {
        bytes.extend(words.get(index).copied().unwrap_or(NOP).to_be_bytes());
    }
    bytes
}

fn os(value: &str) -> &OsStr {
    OsStr::new(value)
}

#[test]
fn imem_listing_skips_comments_pads_with_nops_and_streams_high_byte_first() -> io::Result<()> {
    let scratch = Scratch::new("fpga-load-imem").expect("create scratch directory");
    scratch.write("program.hex", "# header\nC802  # first\n\n0xCC80\n")?;
    let program = scratch.root().join("program.hex");
    let dump = scratch.root().join("stream.bin");
    let output = invoke(
        scratch.root(),
        &[os("--dump"), dump.as_os_str(), program.as_os_str()],
    )?;

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(dump)?, expected_imem(&[0xc802, 0xcc80]));
    assert!(String::from_utf8_lossy(&output.stdout).contains("wrote 129 bytes"));
    Ok(())
}

#[test]
fn invalid_imem_words_and_capacity_are_rejected() -> io::Result<()> {
    let scratch = Scratch::new("fpga-load-invalid-imem").expect("create scratch directory");
    let too_long = listing(scratch.root(), &"E000\n".repeat(IMEM_WORDS + 1))?;
    let output = invoke(scratch.root(), &[too_long.as_os_str()])?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("65 words"));

    for (name, contents, expected) in [
        ("text.hex", "XYZ\n", "not a hex word"),
        ("wide.hex", "1FFFF\n", "does not fit in 16 bits"),
    ] {
        let program = write_text(scratch.root(), name, contents)?;
        let output = invoke(scratch.root(), &[program.as_os_str()])?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "accepted {name}");
        assert!(stderr.contains(expected), "{stderr}");
        assert!(stderr.contains(name), "{stderr}");
    }
    Ok(())
}

#[test]
fn efpga_and_view_commands_are_sorted_before_the_imem_image() -> io::Result<()> {
    let scratch = Scratch::new("fpga-load-commands").expect("create scratch directory");
    let program = listing(scratch.root(), "C802\n")?;
    let config_zero = write_text(
        scratch.root(),
        "zero.hex",
        &format!(
            "# bridge 0\n{} # final byte\n",
            (0_u8..22)
                .map(|byte| format!("{byte:02X} "))
                .collect::<String>()
        ),
    )?;
    let config_two = write_text(scratch.root(), "two.hex", &"AA ".repeat(22))?;
    let dump = scratch.root().join("stream.bin");
    let config_zero_arg = format!("0={}", config_zero.display());
    let config_two_arg = format!("2={}", config_two.display());
    let output = invoke(
        scratch.root(),
        &[
            os("--view=6"),
            os("--efpga"),
            OsStr::new(&config_two_arg),
            os("--efpga"),
            OsStr::new(&config_zero_arg),
            os("--dump"),
            dump.as_os_str(),
            program.as_os_str(),
        ],
    )?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stream = fs::read(dump)?;
    assert_eq!(stream[0], 0x26);
    assert_eq!(stream[1], 0x10);
    assert_eq!(&stream[2..24], &(0_u8..22).collect::<Vec<_>>());
    assert_eq!(stream[24], 0x12);
    assert_eq!(&stream[25..47], &[0xaa; 22]);
    assert_eq!(stream[47], 0x00);
    assert_eq!(&stream[48..50], &[0xc8, 0x02]);
    assert_eq!(stream.len(), 1 + 2 * (1 + 22) + 1 + 2 * IMEM_WORDS);
    Ok(())
}

#[test]
fn invalid_configuration_and_command_options_fail_with_context() -> io::Result<()> {
    let scratch = Scratch::new("fpga-load-invalid-options").expect("create scratch directory");
    let program = listing(scratch.root(), "E000\n")?;
    let short_config = write_text(scratch.root(), "short.hex", &"00 ".repeat(21))?;
    let wide_config = write_text(scratch.root(), "wide-config.hex", "100 ")?;
    let short_arg = format!("0={}", short_config.display());
    let wide_arg = format!("0={}", wide_config.display());
    let missing_config_arg = format!("4={}", short_config.display());
    let missing_file = scratch.root().join("missing.hex");
    let dump_parent_missing = scratch.root().join("missing/stream.bin");

    for (arguments, expected) in [
        (
            vec![os("--efpga"), OsStr::new(&short_arg), program.as_os_str()],
            "takes 22",
        ),
        (
            vec![os("--efpga"), OsStr::new(&wide_arg), program.as_os_str()],
            "8 bits",
        ),
        (
            vec![
                os("--efpga"),
                OsStr::new(&missing_config_arg),
                program.as_os_str(),
            ],
            "BRIDGE 0 to 3",
        ),
        (
            vec![os("--efpga"), os("1=missing.hex"), program.as_os_str()],
            "read missing.hex",
        ),
        (
            vec![os("--view"), os("16"), program.as_os_str()],
            "--view takes 0 to 15",
        ),
        (
            vec![os("--view"), os("not-a-number"), program.as_os_str()],
            "--view must be between 0 and 15",
        ),
        (
            vec![os("--unknown"), program.as_os_str()],
            "unknown fpga-load option",
        ),
        (
            vec![program.as_os_str(), program.as_os_str()],
            "only one program listing",
        ),
        (
            vec![
                os("--dump"),
                dump_parent_missing.as_os_str(),
                program.as_os_str(),
            ],
            "write stream",
        ),
        (vec![missing_file.as_os_str()], "read"),
    ] {
        let output = invoke(scratch.root(), &arguments)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "accepted {arguments:?}");
        assert!(stderr.contains(expected), "{arguments:?}: {stderr}");
    }
    Ok(())
}

#[test]
fn help_prints_usage_without_needing_a_program() -> io::Result<()> {
    let scratch = Scratch::new("fpga-load-help").expect("create scratch directory");
    let output = invoke(scratch.root(), &[os("--help")])?;
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("usage: cargo xtask fpga-load"));
    Ok(())
}

#[test]
fn serial_cli_transmits_the_stream_with_115200_8n1_settings()
-> Result<(), Box<dyn std::error::Error>> {
    let scratch = Scratch::new("fpga-load-serial").expect("create scratch directory");
    let program = listing(scratch.root(), "C802\n")?;
    let pty = openpty(None, None)?;
    let port = ttyname(&pty.slave)?;
    let expected = expected_imem(&[0xc802]);
    let child = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(scratch.root())
        .args(["fpga-load", "--port"])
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

    let settings = tcgetattr(&pty.slave)?;
    assert_eq!(cfgetispeed(&settings), BaudRate::B115200);
    assert_eq!(cfgetospeed(&settings), BaudRate::B115200);
    assert!(
        settings
            .control_flags
            .contains(ControlFlags::CS8 | ControlFlags::CREAD | ControlFlags::CLOCAL)
    );
    assert!(
        !settings
            .control_flags
            .intersects(ControlFlags::PARENB | ControlFlags::CSTOPB | ControlFlags::CRTSCTS)
    );
    Ok(())
}
