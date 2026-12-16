// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Staged CPU feeder for the opt-in `usb_cpu_tx` deterministic serializer peripheral.

use crate::asm::{AsmError, assemble};
use crate::usb::UsbPacket;

use super::{FullSpeedTxStream, FullSpeedTxStreamError};

/// CPU feeder source; USB line timing belongs to the external peripheral, not this program.
pub const USB_CPU_TX_ASSEMBLY: &str = include_str!("../../../../../examples/usb_cpu_tx.asm");
/// CPU words loaded into registers before acknowledging the external producer.
pub const USB_CPU_TX_DATA_ADDRESSES: [u8; 2] = [0, 1];
/// CPU word publishing an increasing accepted-chunk sequence, starting at one.
pub const USB_CPU_TX_SEQUENCE_ADDRESS: u8 = 2;
/// CPU word publishing the final [`UsbCpuTxOutcome`], initially zero.
pub const USB_CPU_TX_OUTCOME_ADDRESS: u8 = 3;
/// External producer request input; held high until the chunk's sequence is observed.
pub const USB_CPU_TX_REQUEST_PIN: u8 = 6;

/// Host-side staging records for a CPU driving the optional `usb_cpu_tx` peripheral.
///
/// The peripheral is not part of the canonical TT top: connect its GPIO handshake externally.
/// Each record occupies two 32-bit CPU SRAM words, holding at most eight seven-bit tokens.
/// A token carries up to six NRZI J/K slots plus a high sentinel; a word holds up to four tokens
/// plus its own high sentinel. A final `[1, 1]` record instructs firmware to send END. The
/// peripheral, not the CPU, generates EOP and maintains the eight-clock FS bit grid.
///
/// The target reserves 16 of the existing 128 SRAM bytes plus the peripheral's separate
/// 16-by-7-bit register FIFO and control registers. A bounded producer service rate is still
/// necessary: late input produces a reported, intentionally malformed abort, never stale replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbCpuTxPacket {
    chunks: Vec<[u32; 2]>,
}

impl UsbCpuTxPacket {
    /// Prepares a Full-Speed packet for the staged CPU/peripheral path.
    ///
    /// CRC, stuffing and NRZI are prepared on the host. Endpoint-specific packet-size limits
    /// remain the caller's responsibility; 1023-byte DATA is only suitable for FS isochronous use.
    ///
    /// # Errors
    /// Rejects HS-only PIDs and DATA larger than 1023 bytes using [`FullSpeedTxStreamError`].
    pub fn new(packet: &UsbPacket) -> Result<Self, FullSpeedTxStreamError> {
        let stream = FullSpeedTxStream::new(packet)?;
        let data_slots = stream.packet_slots() - 3;
        let tokens: Vec<u32> = (0..data_slots)
            .step_by(6)
            .map(|first| {
                let count = (data_slots - first).min(6);
                let mut token = 1 << count;
                for offset in 0..count {
                    let slot = first + offset;
                    let pins = (stream.chunks()[slot / 8] >> (2 * (slot % 8))) & 3;
                    token |= u32::from(pins == 1) << offset;
                }
                token
            })
            .collect();
        let words: Vec<u32> = tokens
            .chunks(4)
            .map(|group| {
                group
                    .iter()
                    .enumerate()
                    .fold(1 << (7 * group.len()), |word, (index, token)| {
                        word | (token << (7 * index))
                    })
            })
            .collect();
        let mut chunks: Vec<[u32; 2]> = words
            .chunks(2)
            .map(|pair| [pair[0], pair.get(1).copied().unwrap_or(1)])
            .collect();
        chunks.push([1, 1]);
        Ok(Self { chunks })
    }

    /// Returns ordered two-word records, including the final `[1, 1]` end record.
    ///
    /// Initialize the sequence and outcome words to zero. Install one record while request is
    /// low, raise request, wait until sequence advances, then lower request. Once accepted the
    /// record is register-staged, so the producer may replace SRAM immediately. A held request
    /// cannot replay a record. Feed every record, including the terminal record, to let firmware
    /// publish the peripheral outcome even following underflow or an external abort.
    #[must_use]
    pub fn chunks(&self) -> &[[u32; 2]] {
        &self.chunks
    }
}

/// Terminal peripheral result published in CPU SRAM; no result implies the feeder still waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UsbCpuTxOutcome {
    /// Every queued NRZI slot and generated EOP reached the pins; this is not a USB peer ACK.
    Complete,
    /// The producer missed a FIFO deadline; an invalid-stuffing abort was transmitted.
    Underflow,
    /// The external abort input cancelled the packet, or cancelled before bus drive began.
    Aborted,
    /// Both FIFO starvation and an external abort were reported.
    UnderflowAndAbort,
}

/// A value is not a terminal `usb_cpu_tx` status (including zero while firmware is still waiting).
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid terminal USB CPU serializer status {0:#010x}")]
pub struct InvalidUsbCpuTxStatus(pub u32);

impl TryFrom<u32> for UsbCpuTxOutcome {
    type Error = InvalidUsbCpuTxStatus;

    /// Decodes a complete status word without ignoring reserved or still-busy bits.
    fn try_from(word: u32) -> Result<Self, Self::Error> {
        match word {
            2 => Ok(Self::Complete),
            6 => Ok(Self::Underflow),
            10 => Ok(Self::Aborted),
            14 => Ok(Self::UnderflowAndAbort),
            _ => Err(InvalidUsbCpuTxStatus(word)),
        }
    }
}

/// Assembles the 32-bit CPU feeder for the opt-in deterministic `usb_cpu_tx` peripheral.
///
/// All memory operations are outside USB timing: the peripheral either preserves its bit grid
/// or reports underflow. No cache latency is assumed. GPIO output 7 is valid and outputs 6:0
/// carry the token; input 7 is acknowledge. Input 6 is the independent external producer request,
/// and inputs 3:0 are peripheral status. Outputs are **not** D+/D−; an external peripheral and
/// its USB output-enable connection are required. The program is one-shot and fits 64-word IMEM.
///
/// # Errors
/// Returns the assembler diagnostic if the embedded source cannot be assembled.
pub fn compile_usb_cpu_transmitter() -> Result<Vec<u16>, AsmError> {
    assemble(USB_CPU_TX_ASSEMBLY).map(|listing| listing.into_iter().map(|item| item.word).collect())
}
