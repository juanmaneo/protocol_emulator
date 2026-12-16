// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the public USB firmware-generation command.

// Tests use process output and assertions to report failures.
#![allow(clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::{Command, Output, Stdio};

use protocol_emulator::isa::{IMEM_WORDS, NOP_WORD};
use protocol_emulator::usb::firmware::compile_full_speed_packet;
use protocol_emulator::usb::{DataPid, UsbPacket};
use xtask::Task;

/// Runs the xtask binary with its command-line arguments.
fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(arguments)
        .output()
        .expect("run xtask")
}

/// Parses each output line as one 16-bit hex instruction word.
fn output_words(output: &Output) -> Vec<u16> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| u16::from_str_radix(line, 16).expect("word is hexadecimal"))
        .collect()
}

#[test]
fn data_packet_command_emits_a_nop_padded_image_for_the_requested_pid_and_payload() {
    for (pid_name, pid, payload, payload_arguments) in [
        (
            "data0",
            DataPid::Data0,
            vec![0xFF, 0xFF],
            &["FF", "0xFF"][..],
        ),
        ("data1", DataPid::Data1, vec![], &[][..]),
    ] {
        let mut expected = compile_full_speed_packet(&UsbPacket::data(pid, payload))
            .expect("packet fits instruction memory");
        expected.resize(IMEM_WORDS, NOP_WORD);

        let mut arguments = vec!["usb-fs-data", pid_name];
        arguments.extend_from_slice(payload_arguments);
        let output = run(&arguments);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output_words(&output), expected);
    }
}

#[test]
fn data_packet_command_reports_invalid_pids_and_payload_bytes() {
    let invalid_pid = run(&["usb-fs-data", "data2"]);
    assert_eq!(invalid_pid.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid_pid.stderr).contains("use data0 or data1"));

    let invalid_byte_length = run(&["usb-fs-data", "data0", "100"]);
    assert_eq!(invalid_byte_length.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid_byte_length.stderr).contains("one or two hex digits"));

    let invalid_byte_hex = run(&["usb-fs-data", "data0", "GG"]);
    assert_eq!(invalid_byte_hex.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid_byte_hex.stderr).contains("expected hexadecimal"));
}

#[test]
fn data_packet_command_reports_a_packet_larger_than_instruction_memory() {
    let payload = vec!["00"; 64];
    let mut arguments = vec!["usb-fs-data", "data0"];
    arguments.extend(payload);

    let output = run(&arguments);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("packet needs"),
        "unexpected error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn usb_fs_data_task_reports_a_missing_pid() {
    let error = Task::UsbFsData(Vec::new())
        .run(Path::new("."))
        .expect_err("a missing DATA PID is rejected");

    assert!(
        matches!(
            error,
            xtask::Error::UsbFs(xtask::UsbFsDataError::MissingPid)
        ),
        "expected a typed missing-PID error: {error:?}"
    );
}

#[test]
fn data_packet_command_reports_a_closed_output_pipe() {
    let (reader, writer) = nix::unistd::pipe().expect("create output pipe");
    // Close before spawning so the child cannot finish its small write first.
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["usb-fs-data", "data0"])
        .stdout(Stdio::from(writer))
        .stderr(Stdio::piped())
        .output()
        .expect("run xtask with an already closed output pipe");

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("write CPU image"),
        "unexpected error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
