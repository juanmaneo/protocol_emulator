// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Explicit external SRAM feeder; stdout is the existing cycle/PC/pins trace format.
//! Strictly validates every complete QDF packet before emitting any trace or driving pins.

use std::env;
use std::fs;
use std::io::{self, BufWriter, Write};

use anyhow::{Context, Result, bail, ensure};
use protocol_emulator::brick::Brick;
use protocol_emulator::qdf::Packet;
use protocol_emulator::qdf_firmware::{
    QDF_TX_ACCEPTED, QDF_TX_READY, QDF_TX_REQUEST_PIN, QDF_TX_STATUS_ADDRESS, QdfTxPacket,
    compile_qdf_transmitter,
};

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let program = compile_qdf_transmitter()?;
    let mut out = BufWriter::new(io::stdout().lock());
    if args == ["--assemble"] {
        for word in program {
            writeln!(out, "{word:04X}")?;
        }
        out.flush()?;
        return Ok(());
    }
    ensure!(
        !args.is_empty(),
        "usage: qdf_runner --assemble | packet.mem [packet.mem ...]"
    );
    // Validate all inputs before putting even the first packet onto the wire.
    let packets = args
        .iter()
        .map(|path| load_packet(path))
        .collect::<Result<Vec<_>>>()?;
    let mut brick = Brick::new();
    brick.load(&program)?;
    let mut submissions = 0;
    for bytes in &packets {
        for chunk in QdfTxPacket::new(bytes)?.chunks() {
            brick.set_pins_in(0);
            wait_status(&mut brick, QDF_TX_READY, &mut out)?;
            for (address, word) in (0..QDF_TX_STATUS_ADDRESS).zip(chunk.words()) {
                brick.set_word(address, *word);
            }
            brick.set_pins_in(1 << QDF_TX_REQUEST_PIN);
            wait_status(&mut brick, QDF_TX_ACCEPTED, &mut out)?;
            submissions += 1;
        }
    }
    brick.set_pins_in(0);
    wait_status(&mut brick, QDF_TX_READY, &mut out)?;
    out.flush()?;
    eprintln!(
        "QDF: {} packets, {submissions} externally fed chunks, {} Brick clocks, {} instructions",
        packets.len(),
        brick.cycles(),
        program.len()
    );
    Ok(())
}

fn load_packet(path: &str) -> Result<Vec<u8>> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let mut bytes = Vec::new();
    for (line, raw) in text.lines().enumerate() {
        let code = raw.split_once('#').map_or(raw, |(value, _)| value).trim();
        if code.is_empty() {
            continue;
        }
        let word = u32::from_str_radix(code, 16)
            .with_context(|| format!("{path}:{}: expected a hexadecimal u32", line + 1))?;
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    ensure!(bytes.len() >= 2, "{path}: missing PacketLen");
    let length = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    ensure!(
        length <= bytes.len() && bytes.len() == length.div_ceil(4) * 4,
        "{path}: .mem size does not match padded PacketLen"
    );
    ensure!(
        bytes[length..].iter().all(|byte| *byte == 0),
        "{path}: nonzero final-word padding"
    );
    bytes.truncate(length);
    Packet::decode(&bytes).with_context(|| format!("{path}: invalid QDF packet"))?;
    Ok(bytes)
}

fn wait_status(brick: &mut Brick, status: u32, out: &mut impl Write) -> Result<()> {
    // Nine bytes require <10,000 clocks, with generous room for the real SRAM port.
    for _ in 0..20_000 {
        brick.step()?;
        writeln!(
            out,
            "{} {:02X} {:02X}",
            brick.cycles(),
            brick.pc(),
            brick.pins_out()
        )?;
        if brick.word(QDF_TX_STATUS_ADDRESS) == status {
            return Ok(());
        }
    }
    bail!("QDF feeder timed out waiting for status {status}")
}
