// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Register-staged, one-shot Full-Speed pin capture on the 32-bit Brick.

use crate::asm::{AsmError, assemble};
use crate::usb::{PacketError, UsbPacket};

use super::{FirmwareReceiveError, decode_full_speed_capture};

/// Assembly source for the real 32-bit CPU capture program.
pub const FULL_SPEED_RX_ASSEMBLY: &str = include_str!("../../../../../examples/usb_fs_capture.asm");
/// Number of CPU SRAM words written with sampled pins.
pub const FULL_SPEED_RX_WORDS: usize = 6;
/// Number of two-pin samples in each CPU SRAM word.
pub const FULL_SPEED_RX_SLOTS_PER_WORD: usize = 15;
/// Capture capacity in bit slots, including SYNC and EOP but excluding preceding idle.
pub const FULL_SPEED_RX_CAPTURE_SLOTS: usize = FULL_SPEED_RX_WORDS * FULL_SPEED_RX_SLOTS_PER_WORD;
/// CPU SRAM word written last to announce that the six capture words are available.
pub const FULL_SPEED_RX_STATUS_ADDRESS: u8 = 6;
/// Value of the status word after all capture words have been stored.
pub const FULL_SPEED_RX_COMPLETE: u32 = 3;
/// Output pin announcing that startup is complete; this is not a USB signal.
pub const FULL_SPEED_RX_ARMED_PIN: u8 = 7;

/// Assembles the one-shot Full-Speed pin sampler for the 32-bit [`crate::brick::Brick`].
///
/// Reserve CPU SRAM words 0..=6, initialize word 6 to zero, and do not let other SRAM clients
/// overwrite them. Provide idle J on inputs 0/1, wait for output 7 to rise, and hold idle J for
/// at least eight more CPU clocks before the first K of SYNC. The CPU then samples both pins at
/// the first slot's center and every eight clocks thereafter, for exactly 90 slots. Other input
/// pins are ignored. The program is one-shot and waits indefinitely if K never arrives.
///
/// After sampling, it writes six packed words to SRAM and finally writes
/// [`FULL_SPEED_RX_COMPLETE`] to word 6. A 32-bit Brick store writes the low half first; because
/// status was initially zero and every sample store completed before that write, observing this
/// value is sufficient to read all six words. SRAM stalls can delay publication but cannot alter
/// any sample. Reset the CPU/Brick and reload for another capture; do not reuse or modify the
/// mailbox while running. Reloading IMEM alone does not reset the Brick CPU's program counter.
///
/// Output 7 is a local armed indication, not a USB output-enable control; output bits 0/1 remain
/// low. External hardware must disable the D+/D− driver and provide bus ownership. At a 96 MHz
/// CPU clock the eight-clock grid is nominally 12 Mb/s; this is not physical timing closure or
/// clock recovery. The CPU captures raw pin levels only. It does not find EOP, detect overflow,
/// check PID/CRC/stuffing, transmit a response, or implement USB device/host transactions. Those
/// checks can instead be performed on the completed words with [`decode_full_speed_rx_capture`].
///
/// # Errors
/// Returns the assembler diagnostic if the embedded source cannot be assembled.
pub fn compile_full_speed_receiver() -> Result<Vec<u16>, AsmError> {
    assemble(FULL_SPEED_RX_ASSEMBLY)
        .map(|listing| listing.into_iter().map(|item| item.word).collect())
}

/// Unpacks the six SRAM capture words into chronological two-bit D+/D− samples.
///
/// In each word the earliest slot is in bits 30:29 and the latest is in bits 2:1. Bit 0 of each
/// sample is D+, bit 1 is D−. The two unused bits in each word are ignored. The returned array is
/// the full fixed window, so it also contains whatever followed a short packet's EOP.
#[must_use]
pub fn unpack_full_speed_rx_capture(
    words: &[u32; FULL_SPEED_RX_WORDS],
) -> [u8; FULL_SPEED_RX_CAPTURE_SLOTS] {
    let mut samples = [0; FULL_SPEED_RX_CAPTURE_SLOTS];
    for (chunk, &word) in samples
        .chunks_exact_mut(FULL_SPEED_RX_SLOTS_PER_WORD)
        .zip(words)
    {
        for (index, sample) in chunk.iter_mut().enumerate() {
            let shift = 1 + 2 * (FULL_SPEED_RX_SLOTS_PER_WORD - 1 - index);
            *sample = ((word >> shift) & 3) as u8;
        }
    }
    samples
}

/// Validates and decodes the first packet in a completed 90-slot CPU capture, on the host.
///
/// The first SE0 must begin SE0/SE0/J; later samples are ignored. This accepts handshakes, tokens,
/// SOF, and DATA packets whose complete stuffed waveform fits the window. Every payload of up to
/// five bytes fits; some six-byte payloads fit depending on stuffing. It cannot reconstruct a
/// longer packet, detect multiple packets, or distinguish an overlong packet from a missing EOP.
///
/// # Errors
/// Returns [`FirmwareReceiveError::CaptureWindowExceeded`] if the window ends without a complete
/// EOP, [`FirmwareReceiveError::InvalidLineState`] for SE1 before or within EOP, or a packet
/// framing, SYNC, PID, stuffing, length or CRC error. A malformed EOP that is fully observable is
/// a framing error rather than overflow.
pub fn decode_full_speed_rx_capture(
    words: &[u32; FULL_SPEED_RX_WORDS],
) -> Result<UsbPacket, FirmwareReceiveError> {
    let samples = unpack_full_speed_rx_capture(words);
    let overflow = FirmwareReceiveError::CaptureWindowExceeded {
        capacity: FULL_SPEED_RX_CAPTURE_SLOTS,
    };
    for (index, &pins) in samples.iter().enumerate() {
        match pins {
            3 => return Err(FirmwareReceiveError::InvalidLineState { index, pins }),
            0 => {
                let &second = samples.get(index + 1).ok_or(overflow)?;
                if second == 3 {
                    return Err(FirmwareReceiveError::InvalidLineState {
                        index: index + 1,
                        pins: second,
                    });
                }
                if second != 0 {
                    return Err(PacketError::InvalidFraming.into());
                }
                let &last = samples.get(index + 2).ok_or(overflow)?;
                if last == 3 {
                    return Err(FirmwareReceiveError::InvalidLineState {
                        index: index + 2,
                        pins: last,
                    });
                }
                return decode_full_speed_capture(&samples[..index + 3]);
            }
            _ => {}
        }
    }
    Err(overflow)
}
