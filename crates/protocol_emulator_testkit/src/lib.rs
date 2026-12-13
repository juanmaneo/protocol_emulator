// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Helpers shared by the integration tests of `protocol_emulator`: loading examples, running the CPU
//! in closed loop, decoding UART frames, checking pin traces and modelling the I2C and I3C bus.

// Helpers fail a test by panicking. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

pub mod bus;

use std::fs;
use std::path::PathBuf;

use protocol_emulator::asm::assemble;
use protocol_emulator::cpu::Cpu;

/// Holds the cycles per bit in the UART and RS-232 examples, so a test checks the bit period.
pub const BIT: usize = 16;
/// Holds the cycles in one 8N1 frame: a start bit, eight data bits and a stop bit.
pub const FRAME: usize = 10 * BIT;

/// Returns the repository root. The crate sits two directories below it, in `crates/`.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

/// Returns the path of `examples/<name>.<extension>`, so every test finds an example the same way.
pub fn example_path(name: &str, extension: &str) -> PathBuf {
    repo_root()
        .join("examples")
        .join(format!("{name}.{extension}"))
}

/// Returns the names of the `examples/*.<extension>` files, sorted, so a test that loops over them
/// runs in a fixed order.
pub fn example_names(extension: &str) -> Vec<String> {
    let dir = repo_root().join("examples");
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read examples")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension))
        .map(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .expect("UTF-8 example name")
                .to_string()
        })
        .collect();
    names.sort();
    names
}

/// Returns the words that `examples/<name>.asm` assembles to, so a test runs the source and not a
/// stale listing.
pub fn program(name: &str) -> Vec<u16> {
    let path = example_path(name, "asm");
    let source = fs::read_to_string(&path).expect("read example source");
    assemble(&source)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .iter()
        .map(|item| item.word)
        .collect()
}

/// Returns the words in `examples/<name>.hex`, so a test can compare a listing with its source.
pub fn hex_words(name: &str) -> Vec<u16> {
    let path = example_path(name, "hex");
    let text = fs::read_to_string(&path).expect("read example listing");
    text.lines()
        .filter_map(|line| {
            let code = line.split('#').next().unwrap_or("").trim();
            (!code.is_empty()).then(|| u16::from_str_radix(code, 16).expect("hex word"))
        })
        .collect()
}

/// Decodes the 8N1 frame whose start bit begins on cycle `start` (1-based), with `bit`
/// cycles per bit. Every slot must hold one level for all of its cycles, so an edge off
/// the slot grid makes decoding fail.
pub fn decode_8n1(trace: &[u8], start: usize, bit: usize) -> Result<u8, String> {
    let level_at = |cycle: usize| trace[cycle - 1];
    let mut slots = [0u8; 10];
    for (j, slot) in slots.iter_mut().enumerate() {
        let first = start + j * bit;
        let level = level_at(first);
        if let Some(c) = (first..first + bit).find(|&c| level_at(c) != level) {
            return Err(format!("slot {j}: line changes at cycle {c}"));
        }
        *slot = level;
    }
    if slots[0] != 0 || slots[9] != 1 {
        return Err(format!("bad start or stop bit: {slots:?}"));
    }
    Ok((0..8).fold(0, |byte, i| byte | slots[i + 1] << i))
}

/// Checks that the frame starting on cycle `start` (1-based) decodes to `byte` at `BIT`
/// cycles per bit, and fails at `BIT - 1` and `BIT + 1`, so the bit period is exact.
pub fn assert_bit_period_is_exact(trace: &[u8], start: usize, byte: u8, frame: usize) {
    let decoded = decode_8n1(trace, start, BIT).expect("valid 8N1 frame at B");
    assert_eq!(decoded, byte, "frame {frame}");
    assert!(
        decode_8n1(trace, start, BIT - 1).is_err(),
        "frame {frame} decodes at B-1"
    );
    assert!(
        decode_8n1(trace, start, BIT + 1).is_err(),
        "frame {frame} decodes at B+1"
    );
}

/// Checks that the pins never leave `mask`.
pub fn assert_only_driven(trace: &[u8], mask: u8) {
    for (index, &pins) in trace.iter().enumerate() {
        assert_eq!(
            pins & !mask,
            0,
            "pins outside {mask:#04X} driven at cycle {}",
            index + 1
        );
    }
}

/// Checks that the trace repeats every `period` cycles, from cycle `first` (1-based) on.
pub fn assert_repeats(trace: &[u8], first: usize, period: usize) {
    for index in first - 1..trace.len() - period {
        assert_eq!(
            trace[index],
            trace[index + period],
            "cycle {} does not repeat {period} cycles later",
            index + 1
        );
    }
}

/// Returns a CPU with `words` loaded, set up the way the examples run their programs.
pub fn loaded_cpu(words: &[u16]) -> Cpu<2> {
    let mut cpu = Cpu::<2>::new();
    cpu.load(words).expect("program fits instruction memory");
    cpu
}

/// Runs `words` for `cycles` cycles with a peer attached to the pins.
///
/// After each cycle `n`, `peer(n, pins_out)` returns the input pins for cycle `n + 1`.
/// `peer(0, 0)` gives the input pins for cycle 1. Returns the output pins after each
/// cycle, so the result has `cycles` entries.
pub fn run_closed_loop(
    words: &[u16],
    cycles: usize,
    mut peer: impl FnMut(usize, u8) -> u8,
) -> Vec<u8> {
    let mut cpu = loaded_cpu(words);
    cpu.set_pins_in(peer(0, 0));
    let mut trace = Vec::with_capacity(cycles);
    for cycle in 1..=cycles {
        cpu.step().expect("no trap expected");
        let pins_out = cpu.pins_out();
        trace.push(pins_out);
        cpu.set_pins_in(peer(cycle, pins_out));
    }
    trace
}
