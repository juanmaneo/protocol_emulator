// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs a program and prints one trace line per cycle: `cycle pc pins_out`.
//!
//! Usage: `protocol_emulator [--slices N] [--events] [--brick] <program.hex> <cycles>
//! [pins-in hex]`
//!
//! `--slices N` sets the datapath to N 4-bit slices, 1 to 8. The default is 2, the 8-bit tiny CPU.
//! `--slices 8` is the 32-bit CPU. The trace format does not depend on the width: the pins
//! are 8 bits, and `OUT` drives them from bits 7:0.
//!
//! `--events` prints the events instead of the cycle trace: `out`, `ld`, `st` and `trap` lines,
//! as docs/isa.md section 6 describes. Use it for programs that access data memory.
//!
//! `--brick` runs the program on one whole brick instead of a bare CPU: the 32-bit CPU with its
//! bridge SRAM, eTPUs and eFPGAs, as `systemverilog/rtl/br_brick.sv` wires them. The brick's CPU is 32 bits wide,
//! so `--slices` must be 8 or omitted. The output format is the same.

use std::env;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use protocol_emulator::brick::Brick;
use protocol_emulator::cpu::{Access, Cpu, DataMemory, Trap};
use protocol_emulator::slice::MAX_SLICES;

/// Sets the default slice count to two, which makes 8-bit registers, the width the other models
/// use.
const DEFAULT_SLICES: usize = 2;
/// Sets the slice count of the brick's CPU, which is the 32-bit CPU.
const BRICK_SLICES: usize = 8;
const USAGE: &str = "usage: protocol_emulator [--slices N] [--events] [--brick] \
    <program.hex> <cycles> [pins-in hex]";

/// Holds the command line after option parsing.
struct Args {
    slices: usize,
    events: bool,
    brick: bool,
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

/// Splits the command line into the options and the positional arguments, which keep their
/// original meaning. `--slices` may stand anywhere, as `--slices N` or `--slices=N`.
fn parse_args(args: &[String]) -> Result<Args> {
    let mut slices_text: Option<&str> = None;
    let mut events = false;
    let mut brick = false;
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
        } else if arg == "--events" {
            events = true;
        } else if arg == "--brick" {
            brick = true;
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
    if brick && slices_text.is_some() && slices != BRICK_SLICES {
        bail!(
            "--brick is the 32-bit brick, so --slices must be {BRICK_SLICES} or omitted\n{USAGE}"
        );
    }
    match positional.as_slice() {
        [program, cycles] => Ok(Args {
            slices,
            events,
            brick,
            program: (*program).clone(),
            cycles: (*cycles).clone(),
            pins: None,
        }),
        [program, cycles, pins] => Ok(Args {
            slices,
            events,
            brick,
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
    if args.brick {
        return trace_brick(&args, &words);
    }
    // The slice count is a const generic of the model, so each supported width gets its own
    // instance of the run. `parse_args` has limited the count to 1..=MAX_SLICES, which is 8, so
    // the catch-all arm is the 8-slice CPU: an arm for any other count could never run.
    match args.slices {
        1 => trace::<1>(&args, &words),
        2 => trace::<2>(&args, &words),
        3 => trace::<3>(&args, &words),
        4 => trace::<4>(&args, &words),
        5 => trace::<5>(&args, &words),
        6 => trace::<6>(&args, &words),
        7 => trace::<7>(&args, &words),
        _ => trace::<8>(&args, &words),
    }
}

/// Runs `words` on a CPU of `SLICES` slices and prints the trace, one line per cycle, or the
/// events when `--events` is set.
fn trace<const SLICES: usize>(args: &Args, words: &[u16]) -> Result<()> {
    let mut cpu = Cpu::<SLICES>::new();
    cpu.load(words).with_context(|| args.program.clone())?;
    let (cycles, pins_in) = parse_run(args)?;
    cpu.set_pins_in(pins_in);

    // The trace is buffered, so the benchmark measures the model and not one write per cycle.
    // On a trap, dropping `out` flushes the trace before `main` prints the diagnostic on stderr.
    let mut out = BufWriter::new(io::stdout().lock());
    for _ in 0..cycles {
        let stepped = cpu.step();
        if args.events {
            write_events(&mut out, &cpu, stepped.err())?;
        } else if stepped.is_ok() {
            writeln!(
                out,
                "{} {:02X} {:02X}",
                cpu.cycles(),
                cpu.pc(),
                cpu.pins_out()
            )?;
        }
        stepped?;
    }
    out.flush()?;
    Ok(())
}

/// Reads the cycle count and the pins-in value, which `trace` and `trace_brick` both need.
fn parse_run(args: &Args) -> Result<(u64, u8)> {
    let cycles: u64 = args
        .cycles
        .parse()
        .with_context(|| format!("bad cycle count {:?}", args.cycles))?;
    let pins_in = match &args.pins {
        Some(text) => parse_byte(text)?,
        None => 0,
    };
    Ok((cycles, pins_in))
}

/// Runs `words` on one brick and prints its trace, or its events when `--events` is set. The brick
/// runs the 32-bit CPU, so a program without LD or ST prints the same trace as `--slices 8`.
fn trace_brick(args: &Args, words: &[u16]) -> Result<()> {
    let mut brick = Brick::new();
    brick.load(words).with_context(|| args.program.clone())?;
    let (cycles, pins_in) = parse_run(args)?;
    brick.set_pins_in(pins_in);

    // The trace is buffered, as in `trace`. On a trap, dropping `out` flushes it before `main`
    // prints the diagnostic on stderr.
    let mut out = BufWriter::new(io::stdout().lock());
    for _ in 0..cycles {
        let stepped = brick.step();
        if args.events {
            write_events(&mut out, brick.cpu(), stepped.err())?;
        } else if stepped.is_ok() {
            writeln!(
                out,
                "{} {:02X} {:02X}",
                brick.cycles(),
                brick.pc(),
                brick.pins_out()
            )?;
        }
        stepped?;
    }
    out.flush()?;
    Ok(())
}

/// Prints the events of the cycle that just ran, in the order the cycle performs them: the pin
/// write, the memory access, then the trap that halted the machine, if any.
fn write_events<const SLICES: usize, M: DataMemory>(
    out: &mut impl Write,
    cpu: &Cpu<SLICES, M>,
    trap: Option<Trap>,
) -> io::Result<()> {
    let pin = cpu.last_out().map(|pins| format!("out {pins:02X}"));
    let access = cpu.last_access().map(|access| match access {
        Access::Load { addr, value } => format!("ld {addr:02X} {value:08X}"),
        Access::Store { addr, value } => format!("st {addr:02X} {value:08X}"),
    });
    let halt = trap.map(|trap| format!("trap {:02X} {:04X}", trap.pc, trap.word));
    for event in [pin, access, halt].into_iter().flatten() {
        writeln!(out, "{event}")?;
    }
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
