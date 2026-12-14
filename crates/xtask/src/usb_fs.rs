// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Generates a complete instruction-memory image for a Full-Speed DATA packet.

use std::io::{self, Write};
use std::num::ParseIntError;

use protocol_emulator::isa::{IMEM_WORDS, NOP_WORD};
use protocol_emulator::usb::firmware::{FirmwareError, compile_full_speed_packet};
use protocol_emulator::usb::{DataPid, UsbPacket};
use thiserror::Error;

/// Reports an invalid request, an unrepresentable image, or a failed output write.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum UsbFsDataError {
    /// No DATA PID argument was supplied.
    #[error("usage: cargo xtask usb-fs-data <data0|data1> [hex-byte...]")]
    MissingPid,
    /// The DATA PID argument is not DATA0 or DATA1.
    #[error("unsupported Full-Speed DATA PID {pid:?}; use data0 or data1")]
    UnsupportedPid { pid: String },
    /// A payload byte has more than two hexadecimal digits or no digits.
    #[error("invalid USB data byte {argument:?}; expected one or two hex digits")]
    InvalidByteLength { argument: String },
    /// A payload byte contains a non-hexadecimal digit.
    #[error("invalid USB data byte {argument:?}; expected hexadecimal")]
    InvalidByteHex {
        argument: String,
        #[source]
        source: ParseIntError,
    },
    /// The compiled packet does not fit the CPU instruction memory.
    #[error("cannot compile packet into the CPU instruction memory")]
    Compile {
        #[source]
        source: FirmwareError,
    },
    /// Writing the image to standard output failed.
    #[error("write CPU image to standard output")]
    WriteOutput {
        #[source]
        source: io::Error,
    },
}

/// Compiles the CLI arguments and writes the complete hex image to standard output.
///
/// # Errors
///
/// Returns an error for invalid arguments, a packet too large for the CPU image, or an output failure.
pub fn run(arguments: &[String]) -> Result<(), UsbFsDataError> {
    let Some((pid_argument, payload_arguments)) = arguments.split_first() else {
        return Err(UsbFsDataError::MissingPid);
    };
    let pid = match pid_argument.to_ascii_lowercase().as_str() {
        "data0" => DataPid::Data0,
        "data1" => DataPid::Data1,
        other => {
            return Err(UsbFsDataError::UnsupportedPid {
                pid: other.to_owned(),
            });
        }
    };
    let payload = payload_arguments
        .iter()
        .map(|argument| parse_byte(argument))
        .collect::<Result<Vec<_>, _>>()?;
    let packet = UsbPacket::data(pid, payload);
    let mut words =
        compile_full_speed_packet(&packet).map_err(|source| UsbFsDataError::Compile { source })?;
    words.resize(IMEM_WORDS, NOP_WORD);

    let stdout = io::stdout();
    let mut output = stdout.lock();
    for word in words {
        writeln!(output, "{word:04X}").map_err(|source| UsbFsDataError::WriteOutput { source })?;
    }
    Ok(())
}

/// Parses one byte written as one or two hexadecimal digits, optionally prefixed by `0x`.
fn parse_byte(argument: &str) -> Result<u8, UsbFsDataError> {
    let digits = argument
        .strip_prefix("0x")
        .or_else(|| argument.strip_prefix("0X"))
        .unwrap_or(argument);
    if digits.is_empty() || digits.len() > 2 {
        return Err(UsbFsDataError::InvalidByteLength {
            argument: argument.to_owned(),
        });
    }
    u8::from_str_radix(digits, 16).map_err(|source| UsbFsDataError::InvalidByteHex {
        argument: argument.to_owned(),
        source,
    })
}
