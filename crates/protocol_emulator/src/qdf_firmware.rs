// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded, externally fed QDF/1 bitbang firmware for the existing 32-bit Brick.
//!
//! This is a wire serializer, not a QDF message codec. The host supplies complete packets,
//! including CRC. It validates the envelope before making mailbox chunks, but does not validate
//! message semantics. CRC and size bounds come from the shared QDF codec; publishers should
//! additionally validate with [`crate::qdf::Packet::decode`] before submitting any chunks.

use crate::asm::{AsmError, assemble};
use crate::qdf::{MAX_PACKET_LEN, MIN_PACKET_LEN, crc16_ccitt_false};

/// Assembly source, also usable with the existing public assembler.
pub const QDF_TX_ASSEMBLY: &str = include_str!("../../../examples/qdf_stream.asm");
/// Input-only request/acknowledgement pin; never driven by the firmware.
pub const QDF_TX_REQUEST_PIN: u8 = 7;
/// CPU SRAM word holding BUSY, READY or ACCEPTED.
pub const QDF_TX_STATUS_ADDRESS: u8 = 4;
/// CPU SRAM word indicating whether this chunk ends the packet (0 or 1).
pub const QDF_TX_LAST_ADDRESS: u8 = 3;
/// Maximum bytes per mailbox submission (three sentinel-terminated 24-bit streams).
pub const QDF_TX_CHUNK_BYTES: usize = 9;
/// The mailbox belongs to the CPU; do not modify words 0..=3.
pub const QDF_TX_BUSY: u32 = 0;
/// Request is low and the producer may fill words 0..=3 before raising request.
pub const QDF_TX_READY: u32 = 1;
/// This chunk has been consumed; lower request and wait for READY before refilling.
pub const QDF_TX_ACCEPTED: u32 = 2;
/// Minimum deliberate delay in CPU clocks, including setup, hold and interpacket idle.
pub const QDF_TX_MIN_CLOCKS: u64 = 50;

/// An invalid packet envelope, rejected before any part of the packet is submitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum QdfTxError {
    /// QDF/1 packets occupy 18 through 512 bytes, inclusive.
    #[error("QDF packet has {length} bytes, expected {MIN_PACKET_LEN}..={MAX_PACKET_LEN}")]
    InvalidLength { length: usize },
    /// The little-endian PacketLen differs from the supplied byte count.
    #[error("QDF PacketLen is {declared}, but the buffer has {actual} bytes")]
    LengthMismatch { declared: u16, actual: usize },
    /// The final two bytes do not match CRC-16/CCITT-FALSE over the preceding bytes.
    #[error("QDF CRC is {actual:04x}, expected {expected:04x}")]
    CrcMismatch { expected: u16, actual: u16 },
}

/// A borrowed packet with checked size, PacketLen and CRC (not message semantics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QdfTxPacket<'a> {
    bytes: &'a [u8],
}

impl<'a> QdfTxPacket<'a> {
    /// Checks the envelope without modifying or encoding the caller's bytes.
    ///
    /// Deliberately accepts malformed message bodies with valid size, PacketLen and CRC, so
    /// low-level serializer tests can transmit arbitrary envelopes. This is not publisher
    /// validation; use [`crate::qdf::Packet::decode`] to check complete QDF packets first.
    ///
    /// # Errors
    /// Returns [`QdfTxError`] for an out-of-range size, inconsistent PacketLen or invalid CRC.
    pub fn new(bytes: &'a [u8]) -> Result<Self, QdfTxError> {
        if !(MIN_PACKET_LEN..=MAX_PACKET_LEN).contains(&bytes.len()) {
            return Err(QdfTxError::InvalidLength {
                length: bytes.len(),
            });
        }
        let declared = u16::from_le_bytes([bytes[0], bytes[1]]);
        if usize::from(declared) != bytes.len() {
            return Err(QdfTxError::LengthMismatch {
                declared,
                actual: bytes.len(),
            });
        }
        let crc_offset = bytes.len() - 2;
        let actual = u16::from_le_bytes([bytes[crc_offset], bytes[crc_offset + 1]]);
        let expected = crc16_ccitt_false(&bytes[..crc_offset]);
        if expected != actual {
            return Err(QdfTxError::CrcMismatch { expected, actual });
        }
        Ok(Self { bytes })
    }

    /// Produces ordered mailbox submissions without allocating a second packet buffer.
    ///
    /// Copy each chunk's four words to SRAM addresses 0..=3 while READY and request is low.
    /// Raise input 7 and hold the words unchanged until ACCEPTED. Lower request and wait for
    /// READY before the next chunk. Do not skip/reorder chunks or interleave packets. Stopping
    /// midpacket leaves CS low, SCK low; reset is required to abandon the incomplete packet.
    pub fn chunks(&self) -> impl ExactSizeIterator<Item = QdfTxChunk> + '_ {
        let count = self.bytes.len().div_ceil(QDF_TX_CHUNK_BYTES);
        self.bytes
            .chunks(QDF_TX_CHUNK_BYTES)
            .enumerate()
            .map(move |(index, bytes)| {
                let mut words = [0; 4];
                for (word, group) in words[..3].iter_mut().zip(bytes.chunks(3)) {
                    *word = 1 << (group.len() * 8);
                    for (offset, byte) in group.iter().enumerate() {
                        *word |= u32::from(byte.reverse_bits()) << (offset * 8);
                    }
                }
                words[usize::from(QDF_TX_LAST_ADDRESS)] = u32::from(index + 1 == count);
                QdfTxChunk { words }
            })
    }
}

/// An immutable mailbox submission; only the final submission of a packet releases CS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QdfTxChunk {
    words: [u32; 4],
}

impl QdfTxChunk {
    /// Words to copy to CPU SRAM addresses 0..=3 (eight physical 16-bit SRAM cells).
    #[must_use]
    pub const fn words(&self) -> &[u32; 4] {
        &self.words
    }

    /// Encodes the eight physical halfword writes for the existing TT serial SRAM host.
    /// Each u32 contains exactly 23 command bits `{write=1, address[5:0], data[15:0]}`;
    /// shift bits 22 down to 0, MSB first, with SELECT asserted. Physical cells 0..=7
    /// are written in order, low half before high half of each CPU word.
    ///
    /// This is not a new memory interface or packet buffer. Enable the TT host first,
    /// poll CPU word 4 (physical cells 8 and 9) for READY with request input 7 low,
    /// then send all eight commands. For each command, wait for DONE with STEP low,
    /// sample the 16-bit echo before each response STEP, and deselect for a clock
    /// before the next command. Only then raise request and wait for ACCEPTED.
    /// Neither a CPU word nor this batch is atomic without the mailbox handshake.
    pub fn host_write_commands(&self) -> impl ExactSizeIterator<Item = u32> + '_ {
        (0_u8..8).map(|address| {
            let bytes = self.words[usize::from(address / 2)].to_le_bytes();
            let offset = usize::from(address % 2) * 2;
            let halfword = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
            (1 << 22) | (u32::from(address) << 16) | u32::from(halfword)
        })
    }
}

/// Assembles the reusable 43-instruction transmitter through the public assembler.
///
/// Runs only on the 32-bit CPU: narrower registers lose the sentinel and payload. It uses
/// CPU SRAM words 0..=4, all within the real 32-word map, with fixed-address LD/ST only.
/// CRC and chunk preparation run on the host. The CPU drives DATA=0, SCK=1, CS=2 and keeps
/// outputs 3..=7 zero; request input 7 is a local producer handshake, not a QDF wire signal.
/// Initialize status word 4 to BUSY (0) before starting and hold request low until READY.
/// The firmware initializes idle before accepting data. Brick's reset SRAM is already zero.
///
/// Every SCK high/low phase, CS setup/hold and CS-high gap is at least 50 clocks: >=520 ns
/// at 10.4 ns/clock (>=520.83 ns at 96 MHz). The feeder and shared-SRAM arbitration may
/// extend low phases arbitrarily. This is not a constant-rate 1 MHz clock or a hardware
/// timing-closure claim. Holding request high never replays a submission. ACCEPTED on a
/// final chunk follows CS release and the idle delay; on a continuation CS remains low.
///
/// # Errors
/// Returns the assembler's diagnostic if the embedded source cannot be assembled.
pub fn compile_qdf_transmitter() -> Result<Vec<u16>, AsmError> {
    assemble(QDF_TX_ASSEMBLY).map(|listing| listing.into_iter().map(|line| line.word).collect())
}
