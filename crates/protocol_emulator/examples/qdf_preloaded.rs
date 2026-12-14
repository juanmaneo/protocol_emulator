// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! One-shot QDF replay on the real Rust Brick, with all SRAM loaded before clock 1.
//!
//! Run from the repository root:
//! cargo run -p protocol_emulator --example qdf_preloaded -- qdf_1001
//! cargo run -p protocol_emulator --example qdf_preloaded -- examples/qdf_1002.hex
//! cargo run -p protocol_emulator --example qdf_preloaded -- program.asm packet.mem
//! --assemble program.asm emits instruction hex; --preload accepts the same run
//! arguments and emits the converted u32 SRAM image. Normal stdout is the public
//! cycle/PC/pins trace; the packet/duration summary goes to stderr.
//!
//! The .mem sidecars contain raw packet bytes, not serializer SRAM words. This
//! binary validates and converts them before starting. Brick::set_word is a model
//! preload, NOT a hardware loader: the existing TT loader cannot preload SRAM.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use protocol_emulator::asm::assemble;
use protocol_emulator::brick::Brick;
use protocol_emulator::isa::{Cond, IMEM_WORDS, Instr, NOP_WORD, decode};
use protocol_emulator::qdf::{Packet, WireCapture, WireSample};

const CPU_SRAM_WORDS: usize = 32;
const MAX_CLOCKS: u64 = 100_000;
const IDLE_CLOCKS: u64 = 96;
const USAGE: &str = "qdf_preloaded <stem|program.asm|program.hex> [packet.mem]\n\
    qdf_preloaded --assemble program.asm\n\
    qdf_preloaded --preload <stem|program.asm|program.hex> [packet.mem]";

struct RunPaths {
    program: PathBuf,
    packet: PathBuf,
}

impl RunPaths {
    fn parse(arguments: &[OsString]) -> Result<Self> {
        match arguments {
            [input] => {
                let supplied = Path::new(input);
                let stem = if supplied.components().count() == 1 && supplied.extension().is_none() {
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../examples")
                        .join(supplied)
                } else {
                    supplied.to_owned()
                };
                let program = if stem.extension().is_none() {
                    stem.with_extension("asm")
                } else {
                    stem.clone()
                };
                Ok(Self {
                    program,
                    packet: stem.with_extension("mem"),
                })
            }
            [program, packet] => Ok(Self {
                program: PathBuf::from(program),
                packet: PathBuf::from(packet),
            }),
            _ => bail!("{USAGE}"),
        }
    }
}

// File contents become validated instruction/packet/preload types at the CLI boundary.
struct ProgramImage(Vec<u16>);

impl ProgramImage {
    fn load(path: &Path) -> Result<Self> {
        let source = fs::read_to_string(path)
            .with_context(|| format!("reading program {}", path.display()))?;
        let words = match path.extension().and_then(|extension| extension.to_str()) {
            Some("asm") => assemble(&source)
                .with_context(|| format!("assembling {}", path.display()))?
                .into_iter()
                .map(|statement| statement.word)
                .collect::<Vec<_>>(),
            Some("hex") => source
                .lines()
                .enumerate()
                .filter_map(|(index, line)| {
                    let code = line.split([';', '#']).next().unwrap_or("").trim();
                    (!code.is_empty()).then_some((index, code))
                })
                .map(|(index, code)| {
                    u16::from_str_radix(code, 16).with_context(|| {
                        format!("{}:{}: expected hexadecimal u16", path.display(), index + 1)
                    })
                })
                .collect::<Result<Vec<_>>>()?,
            _ => bail!("{}: expected .asm or .hex program", path.display()),
        };
        ensure!(
            !words.is_empty() && words.len() <= IMEM_WORDS,
            "{}: program must hold 1..={IMEM_WORDS} instructions",
            path.display()
        );
        for (address, word) in words.iter().enumerate() {
            decode(*word).with_context(|| format!("{}: instruction {address}", path.display()))?;
        }
        Ok(Self(words))
    }

    fn validate_preload(&self, preload: &PreloadImage) -> Result<()> {
        let mut loads = 0;
        for word in &self.0 {
            match decode(*word)? {
                Instr::Load { addr, .. } => {
                    ensure!(
                        usize::from(addr) < preload.0.len(),
                        "LD address {addr} is outside the initialized preload"
                    );
                    loads += 1;
                }
                Instr::Store { .. } | Instr::In { .. } | Instr::Wait { .. } => {
                    bail!("preloaded examples must not store to SRAM or read/wait on inputs")
                }
                Instr::Jmp {
                    cond: Cond::PinHigh | Cond::PinLow,
                    ..
                } => bail!("preloaded examples must not depend on input pins"),
                _ => {}
            }
        }
        ensure!(loads != 0, "preloaded examples must load real SRAM");
        Ok(())
    }
}

struct PacketImage(Vec<u8>);

impl PacketImage {
    fn load(path: &Path) -> Result<Self> {
        let source = fs::read_to_string(path)
            .with_context(|| format!("reading packet {}", path.display()))?;
        let mut bytes = Vec::new();
        for (index, line) in source.lines().enumerate() {
            let code = line.split([';', '#']).next().unwrap_or("").trim();
            if code.is_empty() {
                continue;
            }
            let word = u32::from_str_radix(code, 16).with_context(|| {
                format!("{}:{}: expected hexadecimal u32", path.display(), index + 1)
            })?;
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        ensure!(bytes.len() >= 2, "{}: missing PacketLen", path.display());
        let length = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        ensure!(
            (18..=512).contains(&length)
                && length <= bytes.len()
                && bytes.len() == length.div_ceil(4) * 4,
            "{}: .mem size does not match padded PacketLen",
            path.display()
        );
        ensure!(
            bytes[length..].iter().all(|byte| *byte == 0),
            "{}: nonzero final-word padding",
            path.display()
        );
        bytes.truncate(length);
        Packet::decode(&bytes)
            .with_context(|| format!("{}: invalid QDF packet", path.display()))?;
        Ok(Self(bytes))
    }
}

struct PreloadImage(Vec<u32>);

impl PreloadImage {
    fn new(packet: &PacketImage) -> Result<Self> {
        let mut words = packet
            .0
            .chunks(3)
            .map(|chunk| {
                let sentinel = 1_u32 << (8 * chunk.len());
                chunk
                    .iter()
                    .enumerate()
                    .fold(sentinel, |word, (slot, byte)| {
                        word | (u32::from(byte.reverse_bits()) << (8 * slot))
                    })
            })
            .collect::<Vec<_>>();
        words.resize(words.len().div_ceil(4) * 4, 0);
        ensure!(
            words.len() <= CPU_SRAM_WORDS,
            "{} packet bytes need {} SRAM words; the real Brick has only {CPU_SRAM_WORDS}",
            packet.0.len(),
            words.len()
        );
        Ok(Self(words))
    }
}

fn main() -> Result<()> {
    let arguments = env::args_os().skip(1).collect::<Vec<_>>();
    let mut out = BufWriter::new(io::stdout().lock());
    if let [flag, path] = arguments.as_slice() {
        if flag == "--assemble" {
            ensure!(
                Path::new(path).extension().is_some_and(|ext| ext == "asm"),
                "--assemble requires .asm"
            );
            for word in ProgramImage::load(Path::new(path))?.0 {
                writeln!(out, "{word:04X}")?;
            }
            out.flush()?;
            return Ok(());
        }
    }
    if arguments == [OsString::from("--help")] {
        writeln!(out, "{USAGE}")?;
        out.flush()?;
        return Ok(());
    }
    let preload_only = arguments.first().is_some_and(|flag| flag == "--preload");
    let paths = RunPaths::parse(if preload_only {
        &arguments[1..]
    } else {
        &arguments
    })?;
    let program = ProgramImage::load(&paths.program)?;
    let packet = PacketImage::load(&paths.packet)?;
    let preload = PreloadImage::new(&packet)?;
    program.validate_preload(&preload)?;
    if preload_only {
        for word in preload.0 {
            writeln!(out, "{word:08X}")?;
        }
        out.flush()?;
        return Ok(());
    }
    let duration = replay(&program, &packet, &preload, &mut out)?;
    out.flush()?;
    let duration_us = f64::from(u32::try_from(duration)?) / 96.0;
    let exact_hex = packet
        .0
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    eprintln!(
        "QDF preloaded: {} instructions, {} SRAM bytes, {} exact bytes; CS-low {duration} clocks ({duration_us:.6} us @ assumed 96 MHz); no runtime feeder\n{exact_hex}",
        program.0.len(),
        preload.0.len() * 4,
        packet.0.len()
    );
    Ok(())
}

fn replay(
    program: &ProgramImage,
    packet: &PacketImage,
    preload: &PreloadImage,
    out: &mut impl Write,
) -> Result<u64> {
    let mut brick = Brick::new();
    let mut imem = program.0.clone();
    imem.resize(IMEM_WORDS, NOP_WORD);
    brick.load(&imem)?;
    for (address, word) in (0_u8..32).zip(&preload.0) {
        brick.set_word(address, *word);
    }
    let before = (0_u8..32)
        .map(|address| brick.word(address))
        .collect::<Vec<_>>();
    // There are deliberately no more set_word/set_sram calls after the first step.
    let mut capture = WireCapture::new();
    let mut idle_seen = false;
    let mut previous = 0;
    let mut start = None;
    let mut finish = None;
    for _ in 0..MAX_CLOCKS {
        brick.step()?;
        let cycle = brick.cycles();
        let pins = brick.pins_out();
        writeln!(out, "{cycle} {:02X} {pins:02X}", brick.pc())?;
        ensure!(pins & !7 == 0, "unexpected output at clock {cycle}");
        // Reset pins are 0, not QDF idle. Arm only after the firmware drives CS high.
        idle_seen |= pins == 4;
        if idle_seen {
            if previous & 4 != 0 && pins & 4 == 0 {
                ensure!(start.is_none(), "firmware replayed a second packet");
                start = Some(cycle);
            }
            if let Some(bytes) = capture.sample(WireSample {
                cs: pins & 4 != 0,
                sck: pins & 2 != 0,
                data: pins & 1 != 0,
            })? {
                ensure!(
                    bytes == packet.0,
                    "wire bytes differ from the validated .mem packet"
                );
                ensure!(finish.is_none(), "firmware emitted more than one packet");
                finish = Some(cycle);
            }
        }
        previous = pins;
        if let Some(end) = finish {
            ensure!(
                pins == 4,
                "firmware must hold DATA/SCK low and CS high after the packet"
            );
            if cycle - end >= IDLE_CLOCKS {
                let after = (0_u8..32)
                    .map(|address| brick.word(address))
                    .collect::<Vec<_>>();
                ensure!(before == after, "firmware modified SRAM");
                return Ok(end - start.context("packet completed without CS assertion")?);
            }
        }
    }
    bail!("preloaded firmware did not complete within {MAX_CLOCKS} clocks")
}
