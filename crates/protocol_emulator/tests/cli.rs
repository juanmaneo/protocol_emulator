// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs the `protocol_emulator` command-line tool and checks its stdout, stderr and exit status.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

/// Returns the path of `examples/<name>.hex`, which the tests pass to the tool as a program.
fn example(name: &str) -> String {
    testkit::example_path(name, "hex")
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
        "protocol_emulator: illegal instruction 0x8E00 at pc 0x04\n"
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

#[test]
fn slices_eight_runs_the_thirty_two_bit_cpu() {
    // carry.asm adds 0x01FF + 1. On the default 8-bit CPU the carry out of bit 7 is C, so the
    // second OUT shows 0x02. On the 32-bit CPU the same carry lands in bit 8, and C is the carry
    // out of bit 31, which is clear, so the second OUT shows 0x01.
    let carry = example("carry");
    let default = run(&[carry.as_str(), "12"]);
    let explicit = run(&["--slices", "2", carry.as_str(), "12"]);
    let wide = run(&["--slices", "8", carry.as_str(), "12"]);
    assert_eq!(explicit.status.code(), Some(0));
    assert_eq!(text(&explicit.stdout), text(&default.stdout));
    assert_eq!(wide.status.code(), Some(0));
    assert!(wide.stderr.is_empty());

    let narrow = text(&default.stdout);
    let wide = text(&wide.stdout);
    let narrow_lines: Vec<&str> = narrow.lines().collect();
    let wide_lines: Vec<&str> = wide.lines().collect();
    assert_eq!(narrow_lines[..10], wide_lines[..10]);
    assert_eq!(narrow_lines[10..], ["11 00 02", "12 01 02"]);
    assert_eq!(wide_lines[10..], ["11 00 01", "12 01 01"]);
}

#[test]
fn slices_option_is_accepted_before_or_after_the_arguments() {
    let toggle = example("toggle");
    let t = toggle.as_str();
    let orders: [&[&str]; 5] = [
        &[t, "3", "--slices", "8"],
        &[t, "3", "--slices=8"],
        &["--slices", "8", t, "3"],
        &["--slices=8", t, "3"],
        &[t, "--slices", "8", "3"],
    ];
    for args in orders {
        let out = run(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(text(&out.stdout), "1 01 00\n2 02 00\n3 03 00\n", "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn slice_count_outside_one_to_eight_is_rejected() {
    let toggle = example("toggle");
    for count in ["0", "9", "x", "-1"] {
        let out = run(&["--slices", count, toggle.as_str(), "3"]);
        assert_eq!(out.status.code(), Some(1), "count {count}");
        assert!(out.stdout.is_empty(), "count {count}");
        let expected = format!("bad slice count \"{count}\", expected 1 to 8");
        assert!(text(&out.stderr).contains(&expected), "count {count}");
    }
}

#[test]
fn slices_without_a_value_prints_usage() {
    let toggle = example("toggle");
    let cases: [&[&str]; 2] = [&["--slices"], &[toggle.as_str(), "3", "--slices"]];
    for args in cases {
        let out = run(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(
            text(&out.stderr).starts_with("protocol_emulator: --slices needs a value\nusage: "),
            "{args:?}"
        );
    }
}

#[test]
fn slices_option_does_not_count_as_an_argument() {
    let toggle = example("toggle");
    let out = run(&["--slices", "8", toggle.as_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(text(&out.stderr).starts_with("protocol_emulator: usage: "));
}

#[test]
fn every_slice_count_runs_a_width_independent_program() {
    // toggle.asm loads only 0 and 1, so its trace is the same at every width.
    let toggle = example("toggle");
    let default = run(&[toggle.as_str(), "20"]);
    for slices in 1..=8 {
        let count = slices.to_string();
        let out = run(&["--slices", count.as_str(), toggle.as_str(), "20"]);
        assert_eq!(out.status.code(), Some(0), "slices {slices}");
        assert_eq!(text(&out.stdout), text(&default.stdout), "slices {slices}");
        assert!(out.stderr.is_empty(), "slices {slices}");
    }
}

#[test]
fn slices_eight_traps_at_the_same_place() {
    let trap = example("trap");
    let narrow = run(&[trap.as_str(), "10"]);
    let wide = run(&["--slices", "8", trap.as_str(), "10"]);
    assert_eq!(wide.status.code(), Some(1));
    assert_eq!(text(&wide.stdout), text(&narrow.stdout));
    assert_eq!(text(&wide.stderr), text(&narrow.stderr));
    assert!(text(&wide.stderr).contains("illegal instruction 0x8E00 at pc 0x04"));
}

#[test]
fn full_stdout_is_reported_in_events_mode() {
    // The loop stores, loads and outputs a word on every pass, so the events fill the buffer.
    let path = write_program("events_loop.hex", "C201\nF900\nF100\n9200\n8001\n");
    let out = run_with_full_stdout(&["--events", path.as_str(), "10000"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("No space left on device"));
}

#[test]
fn events_list_memory_accesses_and_pin_writes_in_program_order() {
    // This bare-CPU test uses ideal memory, so both addresses are readable. The brick-specific
    // test verifies that address 0x45 is out of range. A pin write is reported in MEM, one cycle
    // after its OUT is in EX.
    let mem = example("mem_rw");
    let expected =
        "st 03 0000005A\nst 45 000000C3\nld 03 0000005A\nout 5A\nld 45 000000C3\nout C3\n";
    for args in [
        ["--events", mem.as_str(), "20"],
        [mem.as_str(), "20", "--events"],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(text(&out.stdout), expected, "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn events_are_the_same_at_every_slice_count_from_two() {
    let mem = example("mem_rw");
    let default = run(&["--events", mem.as_str(), "20"]);
    for slices in 2..=8 {
        let count = slices.to_string();
        let out = run(&["--slices", count.as_str(), "--events", mem.as_str(), "20"]);
        assert_eq!(out.status.code(), Some(0), "slices {slices}");
        assert_eq!(text(&out.stdout), text(&default.stdout), "slices {slices}");
    }
}

#[test]
fn events_end_with_the_trap_line() {
    let out = run(&["--events", &example("trap"), "10"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "out 05\ntrap 04 8E00\n");
    assert_eq!(
        text(&out.stderr),
        "protocol_emulator: illegal instruction 0x8E00 at pc 0x04\n"
    );
}
