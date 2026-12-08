// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs a program and prints one trace line per cycle: `cycle pc pins_out`.
//!
//! Usage: `protocol_emulator [--slices N] <program.hex> <cycles> [pins-in hex]`
//!
//! `--slices N` sets the datapath to N 4-bit slices, 1 to 8. The default is 2, the 8-bit tiny CPU.
//! `--slices 8` is the 32-bit CPU. The trace format does not depend on the width: the pins
//! are 8 bits, and `OUT` drives them from bits 7:0.

use std::env;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use protocol_emulator::cpu::Cpu;
use protocol_emulator::slice::MAX_SLICES;

/// Sets the default slice count to two, which makes 8-bit registers, the width the other models
/// use.
const DEFAULT_SLICES: usize = 2;
const USAGE: &str = "usage: protocol_emulator [--slices N] <program.hex> <cycles> [pins-in hex]";

/// Holds the command line after option parsing.
struct Args {
    slices: usize,
    program: String,
    cycles: String,
    pins: Option<String>,
}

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

/// Splits the command line into the `--slices` option and the positional arguments, which keep
/// their original meaning. The option may stand anywhere, as `--slices N` or `--slices=N`.
fn parse_args(args: &[String]) -> Result<Args> {
    let mut slices_text: Option<&str> = None;
    let mut positional: Vec<&String> = Vec::new();
    let mut rest = args.iter().skip(1);
    while let Some(arg) = rest.next() {
        if arg == "--slices" {
            let Some(value) = rest.next() else {
                bail!("--slices needs a value\n{USAGE}");
            };
            slices_text = Some(value);
        } else if let Some(value) = arg.strip_prefix("--slices=") {
            slices_text = Some(value);
        } else {
            positional.push(arg);
        }
    }
    let slices = match slices_text {
        Some(text) => text
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=MAX_SLICES).contains(n))
            .with_context(|| format!("bad slice count {text:?}, expected 1 to {MAX_SLICES}"))?,
        None => DEFAULT_SLICES,
    };
    match positional.as_slice() {
        [program, cycles] => Ok(Args {
            slices,
            program: (*program).clone(),
            cycles: (*cycles).clone(),
            pins: None,
        }),
        [program, cycles, pins] => Ok(Args {
            slices,
            program: (*program).clone(),
            cycles: (*cycles).clone(),
            pins: Some((*pins).clone()),
        }),
        _ => bail!(USAGE),
    }
}

/// Parses the arguments, runs the program and prints its trace. Errors return here, so `main`
/// prints each one.
fn run() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let args = parse_args(&args)?;
    let words = load_hex(&args.program)?;
    // The slice count is a const generic of the model, so each supported width gets its own
    // instance of the run. `parse_args` has limited the count to 1..=MAX_SLICES, which is 8.
    match args.slices {
        1 => trace::<1>(&args, &words),
        2 => trace::<2>(&args, &words),
        3 => trace::<3>(&args, &words),
        4 => trace::<4>(&args, &words),
        5 => trace::<5>(&args, &words),
        6 => trace::<6>(&args, &words),
        7 => trace::<7>(&args, &words),
        8 => trace::<8>(&args, &words),
        _ => unreachable!("parse_args limits the slice count to 1..=MAX_SLICES"),
    }
}

/// Runs `words` on a CPU of `SLICES` slices and prints the trace, one line per cycle.
fn trace<const SLICES: usize>(args: &Args, words: &[u16]) -> Result<()> {
    let mut cpu = Cpu::<SLICES>::new();
    cpu.load(words).with_context(|| args.program.clone())?;

    let cycles: u64 = args
        .cycles
        .parse()
        .with_context(|| format!("bad cycle count {:?}", args.cycles))?;
    let pins_in = match &args.pins {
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
