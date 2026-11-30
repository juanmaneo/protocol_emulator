// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs a program and prints one trace line per cycle: `cycle pc pins_out`.
//!
//! Usage: `protocol_emulator <program.hex> <cycles> [pins-in hex]`

use std::env;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use protocol_emulator::cpu::Cpu;

/// Sets the slice count to two, which makes 8-bit registers, the width the other models use.
const SLICES: usize = 2;
const USAGE: &str = "usage: protocol_emulator <program.hex> <cycles> [pins-in hex]";

/// Runs the CLI and turns a failure into the exit status, so the error is printed in one place.
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("protocol_emulator: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Parses the arguments, runs the program and prints its trace. Errors return here, so `main`
/// prints each one.
fn run() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let (program, cycles_text, pins_text) = match args.as_slice() {
        [_, program, cycles] => (program, cycles, None),
        [_, program, cycles, pins] => (program, cycles, Some(pins)),
        _ => bail!(USAGE),
    };
    let words = load_hex(program)?;
    let mut cpu = Cpu::<SLICES>::new();
    cpu.load(&words).with_context(|| program.to_string())?;

    let cycles: u64 = cycles_text
        .parse()
        .with_context(|| format!("bad cycle count {cycles_text:?}"))?;
    let pins_in = match pins_text {
        Some(text) => parse_byte(text)?,
        None => 0,
    };
    cpu.set_pins_in(pins_in);

    // The trace is buffered, so the benchmark measures the model and not one write per cycle.
    // On a trap, dropping `out` flushes the trace before `main` prints the diagnostic on stderr.
    let mut out = BufWriter::new(io::stdout().lock());
    for _ in 0..cycles {
        cpu.step()?;
        writeln!(
            out,
            "{} {:02X} {:02X}",
            cpu.cycles(),
            cpu.pc(),
            cpu.pins_out()
        )?;
    }
    out.flush()?;
    Ok(())
}

/// Reads the listing at `path`, which holds one hex word per line. `#` starts a comment, and an
/// optional `0x` prefix is accepted.
fn load_hex(path: &str) -> Result<Vec<u16>> {
    let text = fs::read_to_string(path).with_context(|| format!("cannot read {path}"))?;
    let mut words = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let code = line.split_once('#').map_or(line, |(code, _)| code).trim();
        if code.is_empty() {
            continue;
        }
        let digits = code.strip_prefix("0x").unwrap_or(code);
        let word = u16::from_str_radix(digits, 16)
            .with_context(|| format!("{path}:{}: bad word {code:?}", index + 1))?;
        words.push(word);
    }
    Ok(words)
}

/// Parses a pins-in value in hex, with an optional `0x` prefix, as the listing words are.
fn parse_byte(text: &str) -> Result<u8> {
    u8::from_str_radix(text.strip_prefix("0x").unwrap_or(text), 16)
        .with_context(|| format!("bad pins-in value {text:?}"))
}
