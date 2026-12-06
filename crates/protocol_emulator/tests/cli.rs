// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs the `protocol_emulator` command-line tool and checks its stdout, stderr and exit status.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

/// Returns the path of `examples/<name>.hex`, which the tests pass to the tool as a program.
fn example(name: &str) -> String {
    common::example_path(name, "hex")
        .to_str()
        .expect("UTF-8 path")
        .to_string()
}

/// Runs the built tool with `args` and captures its output, so each test can check it.
fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_protocol_emulator"))
        .args(args)
        .output()
        .expect("run protocol_emulator")
}

/// Writes `text` to a file in the test temporary directory, for programs that are not examples.
fn write_program(name: &str, text: &str) -> String {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, text).expect("write program");
    path.to_str().expect("UTF-8 path").to_string()
}

/// Returns the tool's output as text, which fails the test if it is not UTF-8.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("UTF-8 output")
}

#[test]
fn prints_one_trace_line_per_cycle() {
    let out = run(&[&example("toggle"), "3"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out.stdout), "1 01 00\n2 02 00\n3 03 00\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn input_pins_are_echoed_with_or_without_prefix() {
    for pins in ["0xA5", "A5"] {
        let out = run(&[&example("wait_echo"), "10", pins]);
        assert_eq!(out.status.code(), Some(0));
        let trace = text(&out.stdout);
        let tail: Vec<&str> = trace.lines().skip(5).collect();
        assert_eq!(
            tail,
            ["6 00 A5", "7 01 A5", "8 02 A5", "9 03 A5", "10 04 A5"],
            "pins {pins}"
        );
    }
}

#[test]
fn illegal_instruction_halts_with_status_one() {
    let out = run(&[&example("trap"), "10"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stdout),
        "1 01 00\n2 02 00\n3 03 00\n4 04 00\n5 05 05\n6 06 05\n"
    );
    assert_eq!(
        text(&out.stderr),
        "protocol_emulator: illegal instruction 0xF000 at pc 0x04\n"
    );
}

#[test]
fn wrong_argument_count_prints_usage() {
    let cases: [&[&str]; 2] = [&[], &["a", "b", "c", "d", "e"]];
    for args in cases {
        let out = run(args);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(text(&out.stderr).starts_with("protocol_emulator: usage: "));
    }
}

#[test]
fn unreadable_program_is_reported() {
    let out = run(&["does/not/exist.hex", "3"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("cannot read does/not/exist.hex"));
}

#[test]
fn bad_cycle_count_and_pins_are_reported() {
    let out = run(&[&example("toggle"), "ten"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("bad cycle count \"ten\""));

    let out = run(&[&example("toggle"), "3", "1FF"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("bad pins-in value \"1FF\""));
}

#[test]
fn comments_blank_lines_and_prefixes_are_accepted() {
    let plain = run(&[&example("toggle"), "30"]);
    let path = write_program(
        "comments.hex",
        "# header\n\n0xC201  # LDI R1,1\n9200\n   D003\n0xC200\n0x9200\nD003\n8000\n",
    );
    let out = run(&[&path, "30"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out.stdout), text(&plain.stdout));
}

#[test]
fn bad_word_reports_its_line_number() {
    let path = write_program("bad_word.hex", "C201\nzz\n");
    let out = run(&[&path, "3"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains(&format!("{path}:2: bad word \"zz\"")));
}

#[test]
fn oversized_program_is_rejected() {
    let path = write_program("too_long.hex", &"0000\n".repeat(65));
    let out = run(&[&path, "3"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("65 words, instruction memory holds 64"));
}

/// Runs the tool with standard output on `/dev/full`, where every write fails with ENOSPC.
fn run_with_full_stdout(args: &[&str]) -> Output {
    let full = fs::File::options()
        .write(true)
        .open("/dev/full")
        .expect("open /dev/full");
    Command::new(env!("CARGO_BIN_EXE_protocol_emulator"))
        .args(args)
        .stdout(full)
        .output()
        .expect("run protocol_emulator")
}

#[test]
fn full_stdout_is_reported_when_the_final_flush_fails() {
    // Three trace lines stay in the buffer, so the write error comes from the final flush.
    let out = run_with_full_stdout(&[&example("toggle"), "3"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("No space left on device"));
}

#[test]
fn full_stdout_is_reported_when_a_full_buffer_is_written() {
    // Enough lines fill the buffer, so the write error comes from `writeln!` before the
    // final flush.
    let out = run_with_full_stdout(&[&example("toggle"), "10000"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("No space left on device"));
}
