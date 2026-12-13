// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the public USB firmware-generation command.

// Tests use process output and assertions to report failures.
#![allow(clippy::expect_used, clippy::panic)]

use std::process::{Command, Output};

use protocol_emulator::isa::{IMEM_WORDS, NOP_WORD};
use protocol_emulator::usb::firmware::compile_full_speed_packet;
use protocol_emulator::usb::{DataPid, UsbPacket};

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

    let invalid_byte = run(&["usb-fs-data", "data0", "100"]);
    assert_eq!(invalid_byte.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid_byte.stderr).contains("invalid USB data byte"));
}
