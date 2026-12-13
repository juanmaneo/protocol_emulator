// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Generates a complete instruction-memory image for a Full-Speed DATA packet.

use std::io::{self, Write};

use anyhow::{Context, bail};
use protocol_emulator::isa::{IMEM_WORDS, NOP_WORD};
use protocol_emulator::usb::firmware::compile_full_speed_packet;
use protocol_emulator::usb::{DataPid, UsbPacket};

/// Compiles the CLI arguments and writes the complete hex image to standard output.
pub fn run(arguments: &[String]) -> anyhow::Result<()> {
    let Some((pid_argument, payload_arguments)) = arguments.split_first() else {
        bail!("usage: cargo xtask usb-fs-data <data0|data1> [hex-byte...]");
    };
    let pid = match pid_argument.to_ascii_lowercase().as_str() {
        "data0" => DataPid::Data0,
        "data1" => DataPid::Data1,
        other => bail!("unsupported Full-Speed DATA PID {other:?}; use data0 or data1"),
    };
    let payload = payload_arguments
        .iter()
        .map(|argument| parse_byte(argument))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packet = UsbPacket::data(pid, payload);
    let mut words = compile_full_speed_packet(&packet)
        .context("cannot compile packet into the CPU instruction memory")?;
    words.resize(IMEM_WORDS, NOP_WORD);

    let stdout = io::stdout();
    let mut output = stdout.lock();
    for word in words {
        writeln!(output, "{word:04X}").context("write CPU image to standard output")?;
    }
    Ok(())
}

/// Parses one byte written as one or two hexadecimal digits, optionally prefixed by `0x`.
fn parse_byte(argument: &str) -> anyhow::Result<u8> {
    let digits = argument
        .strip_prefix("0x")
        .or_else(|| argument.strip_prefix("0X"))
        .unwrap_or(argument);
    if digits.is_empty() || digits.len() > 2 {
        bail!("invalid USB data byte {argument:?}; expected one or two hex digits");
    }
    u8::from_str_radix(digits, 16)
        .with_context(|| format!("invalid USB data byte {argument:?}; expected hexadecimal"))
}
