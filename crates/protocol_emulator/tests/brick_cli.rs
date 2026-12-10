// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs the `--brick` path of `protocol_emulator` and checks it against `--slices 8`, which runs
//! the same 32-bit CPU alone. A program without LD or ST gives the same trace. A program with them
//! gives the same events in the same order, because the brick takes more clocks for each access.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use protocol_emulator::asm::assemble;
use protocol_emulator::isa::{Instr, decode};

/// Holds the cycles of a trace comparison, long enough for each example to run its loop.
const TRACE_CYCLES: &str = "300";
/// Holds the cycles of an events comparison, long enough for the brick to reach the events that
/// the CPU reaches in the same program.
const EVENT_CYCLES: &str = "2000";
/// Holds the pins-in value that every comparison drives, so pin-dependent examples take a path.
const PINS: &str = "A5";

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

/// Returns whether `word` is a data memory access, which takes longer on the brick.
const fn accesses_memory(word: u16) -> bool {
    matches!(decode(word), Ok(Instr::Load { .. } | Instr::Store { .. }))
}

#[test]
fn brick_events_list_bridge_accesses_in_program_order() {
    // mem_rw stores and loads through bridges 0 and 2. On the brick each access takes several
    // clocks, so 100 cycles are enough for all six events.
    let mem = example("mem_rw");
    let expected =
        "st 03 0000005A\nst 45 000000C3\nld 03 0000005A\nout 5A\nld 45 000000C3\nout C3\n";
    for args in [
        ["--brick", "--events", mem.as_str(), "100"],
        [mem.as_str(), "100", "--brick", "--events"],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(text(&out.stdout), expected, "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn brick_prints_the_cycle_trace_of_the_thirty_two_bit_cpu() {
    let toggle = example("toggle");
    let out = run(&["--brick", toggle.as_str(), "3"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out.stdout), "1 01 00\n2 02 00\n3 03 00\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn brick_trace_matches_the_thirty_two_bit_cpu_for_every_example_without_memory_access() {
    let mut compared = 0;
    for name in common::example_names("hex") {
        if common::hex_words(&name)
            .iter()
            .copied()
            .any(accesses_memory)
        {
            continue;
        }
        compared += 1;
        let path = example(&name);
        let cpu = run(&["--slices", "8", &path, TRACE_CYCLES, PINS]);
        let brick = run(&["--brick", &path, TRACE_CYCLES, PINS]);
        assert_eq!(brick.status.code(), cpu.status.code(), "{name}");
        assert_eq!(text(&brick.stdout), text(&cpu.stdout), "{name}");
        assert_eq!(text(&brick.stderr), text(&cpu.stderr), "{name}");
    }
    assert!(compared > 0, "no example without memory access");
}

#[test]
fn brick_events_follow_the_thirty_two_bit_cpu_for_examples_with_memory_access() {
    // The events of the brick are a prefix of the CPU's events, because the same instructions run
    // in the same order and the brick only reaches each one later.
    let mut compared = 0;
    for name in common::example_names("hex") {
        if !common::hex_words(&name)
            .iter()
            .copied()
            .any(accesses_memory)
        {
            continue;
        }
        compared += 1;
        let path = example(&name);
        let cpu = run(&["--slices", "8", "--events", &path, EVENT_CYCLES, PINS]);
        let brick = run(&["--brick", "--events", &path, EVENT_CYCLES, PINS]);
        let cpu_events = text(&cpu.stdout);
        let brick_events = text(&brick.stdout);
        assert!(!brick_events.is_empty(), "{name}: the brick made no event");
        assert!(
            cpu_events.starts_with(&brick_events),
            "{name}: the brick's events are not the CPU's events"
        );
    }
    assert!(compared > 0, "no example with memory access");
}

#[test]
fn brick_events_match_the_cpu_for_accesses_through_all_four_bridges() {
    // Each store writes a 32-bit word, so both halves cross the bridge. The program ends in a loop,
    // so the brick's event list is complete and must equal the CPU's.
    let source = "
        ldi r2, 0x01
        sub zb, ram, r0, r2      ; R2 <- 0 - 1, all 32 bits set
        st r2, 3                 ; bridge 0, words 6 and 7
        st r2, 35                ; bridge 1, words 6 and 7
        ldi r1, 0x5A
        st r1, 69                ; bridge 2, word 10
        st r1, 98                ; bridge 3, word 4
        ld r3, 3
        out r3
        ld r4, 35
        out r4
        ld r5, 98
        out r5
        ld r6, 69
        out r6
done:   jmp done";
    let listing: String = assemble(source)
        .expect("program assembles")
        .iter()
        .map(|item| format!("{:04X}\n", item.word))
        .collect();
    let path = write_program("brick_all_bridges.hex", &listing);
    let expected = "st 03 FFFFFFFF\nst 23 FFFFFFFF\nst 45 0000005A\nst 62 0000005A\n\
        ld 03 FFFFFFFF\nout FF\nld 23 FFFFFFFF\nout FF\nld 62 0000005A\nout 5A\n\
        ld 45 0000005A\nout 5A\n";
    let cpu = run(&["--slices", "8", "--events", path.as_str(), EVENT_CYCLES]);
    let brick = run(&["--brick", "--events", path.as_str(), EVENT_CYCLES]);
    assert_eq!(text(&cpu.stdout), expected);
    assert_eq!(text(&brick.stdout), expected);
    assert_eq!(brick.status.code(), Some(0));
    assert!(brick.stderr.is_empty());
}

#[test]
fn brick_slices_must_be_eight_when_given() {
    let toggle = example("toggle");
    for count in ["1", "2", "7"] {
        let out = run(&["--brick", "--slices", count, toggle.as_str(), "3"]);
        assert_eq!(out.status.code(), Some(1), "count {count}");
        assert!(out.stdout.is_empty(), "count {count}");
        assert!(
            text(&out.stderr).starts_with(
                "protocol_emulator: --brick is the 32-bit brick, so --slices must be 8 or \
                 omitted\nusage: "
            ),
            "count {count}"
        );
    }
    let orders: [&[&str]; 3] = [
        &["--brick", "--slices", "8", toggle.as_str(), "3"],
        &["--slices", "8", "--brick", toggle.as_str(), "3"],
        &["--brick", "--slices=8", toggle.as_str(), "3"],
    ];
    for args in orders {
        let out = run(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(text(&out.stdout), "1 01 00\n2 02 00\n3 03 00\n", "{args:?}");
    }
}

#[test]
fn brick_reports_bad_arguments_and_programs() {
    let toggle = example("toggle");
    let out = run(&["--brick", toggle.as_str(), "ten"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(text(&out.stderr).contains("bad cycle count \"ten\""));

    let out = run(&["--brick", toggle.as_str(), "3", "1FF"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(text(&out.stderr).contains("bad pins-in value \"1FF\""));

    let out = run(&["--brick", "does/not/exist.hex", "3"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("cannot read does/not/exist.hex"));

    let path = write_program("brick_too_long.hex", &"0000\n".repeat(65));
    let out = run(&["--brick", path.as_str(), "3"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("65 words, instruction memory holds 64"));
}

#[test]
fn brick_traps_where_the_thirty_two_bit_cpu_traps() {
    let trap = example("trap");
    for extra in [&[][..], &["--events"][..]] {
        let mut brick_args = vec!["--brick"];
        brick_args.extend_from_slice(extra);
        brick_args.extend([trap.as_str(), "10"]);
        let mut cpu_args = vec!["--slices", "8"];
        cpu_args.extend_from_slice(extra);
        cpu_args.extend([trap.as_str(), "10"]);
        let brick = run(&brick_args);
        let cpu = run(&cpu_args);
        assert_eq!(brick.status.code(), Some(1), "{extra:?}");
        assert_eq!(text(&brick.stdout), text(&cpu.stdout), "{extra:?}");
        assert_eq!(text(&brick.stderr), text(&cpu.stderr), "{extra:?}");
    }
    let brick = run(&["--brick", "--events", trap.as_str(), "10"]);
    assert_eq!(text(&brick.stdout), "out 05\ntrap 04 8E00\n");
    assert_eq!(
        text(&brick.stderr),
        "protocol_emulator: illegal instruction 0x8E00 at pc 0x04\n"
    );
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
fn brick_full_stdout_is_reported_when_the_final_flush_fails() {
    // Three trace lines stay in the buffer, so the write error comes from the final flush.
    let toggle = example("toggle");
    let out = run_with_full_stdout(&["--brick", toggle.as_str(), "3"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("No space left on device"));
}

#[test]
fn brick_full_stdout_is_reported_when_a_full_buffer_is_written() {
    // Enough trace lines fill the buffer, so the write error comes from `writeln!`.
    let toggle = example("toggle");
    let out = run_with_full_stdout(&["--brick", toggle.as_str(), "10000"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("No space left on device"));
}

#[test]
fn brick_full_stdout_is_reported_in_events_mode() {
    // The loop stores, loads and outputs a word on every pass, so the events fill the buffer.
    let path = write_program("brick_events_loop.hex", "C201\nF900\nF100\n9200\n8001\n");
    let out = run_with_full_stdout(&["--brick", "--events", path.as_str(), "10000"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("No space left on device"));
}
