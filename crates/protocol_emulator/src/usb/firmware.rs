// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Compiles USB Low-Speed and Full-Speed packets into timed CPU programs.
//!
//! The unrolled packet compilers and bounded handshake receiver target the 8-bit CPU. For the
//! 32-bit Brick with stalling shared SRAM, [`compile_full_speed_receiver`] captures raw input pins
//! and [`compile_full_speed_transmitter`] sends a host-prepared [`FullSpeedTxBuffer`].

mod capture;
mod staged_tx;

pub use capture::{
    FULL_SPEED_RX_ARMED_PIN, FULL_SPEED_RX_ASSEMBLY, FULL_SPEED_RX_CAPTURE_SLOTS,
    FULL_SPEED_RX_COMPLETE, FULL_SPEED_RX_SLOTS_PER_WORD, FULL_SPEED_RX_STATUS_ADDRESS,
    FULL_SPEED_RX_WORDS, compile_full_speed_receiver, decode_full_speed_rx_capture,
    unpack_full_speed_rx_capture,
};
pub use staged_tx::{
    FULL_SPEED_TX_BUSY, FULL_SPEED_TX_COMPLETE, FULL_SPEED_TX_MAX_BIT_SLOTS, FULL_SPEED_TX_READY,
    FULL_SPEED_TX_REQUEST_PIN, FULL_SPEED_TX_STATUS_ADDRESS, FULL_SPEED_TX_WORDS,
    FullSpeedTxBuffer, FullSpeedTxError, compile_full_speed_transmitter,
};

use thiserror::Error;

use crate::isa::{Cond, EncodeError, IMEM_WORDS, Instr};

use super::{
    DataPid, FULL_SPEED_CLOCKS_PER_BIT, HandshakePid, LOW_SPEED_CLOCKS_PER_BIT, LineState,
    PacketError, PacketKind, TokenPid, UsbPacket,
};

/// Number of bit-slot samples captured by the bounded Full-Speed handshake receiver.
pub const FULL_SPEED_HANDSHAKE_CAPTURE_SLOTS: usize = 19;
/// Data-memory word containing the handshake receiver's completion flag (zero then one).
pub const FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS: u8 = 19;

/// Reports why captured Full-Speed input pins cannot be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum FirmwareReceiveError {
    /// D+ and D− were both high (SE1), which is not a valid packet state.
    #[error("invalid USB differential pins {pins:#04x} at capture slot {index}")]
    InvalidLineState { index: usize, pins: u8 },
    /// The bounded capture ended before a complete SE0/SE0/J EOP was available.
    #[error("no complete USB EOP within the {capacity}-slot capture window")]
    CaptureWindowExceeded { capacity: usize },
    /// The captured packet failed framing, PID, stuffing, length or CRC validation.
    #[error(transparent)]
    Packet(#[from] PacketError),
}

/// Compiles a one-shot Full-Speed handshake capture into exactly 64 instruction words.
///
/// The program waits for idle D+ high, then K (D− high), and samples input bits 0/1
/// at the centers of 19 eight-clock bit slots: SYNC, PID and EOP. Raw pin bytes are stored in
/// data-memory words 0..19. Word 19 is cleared on startup and set to one when capture completes;
/// the CPU then parks without rearming. Decode the first 19 words with [`decode_full_speed_capture`].
/// ACK, NAK and STALL are selected at runtime by the incoming waveform, not by compilation.
/// The input must start after the receiver is armed. Data-memory stores must complete in one
/// cycle (as in `Cpu` with `IdealMemory`); memory wait states invalidate the sample timing.
/// In particular, the uncached [`crate::brick::Brick`] takes at least five EX cycles per store,
/// making this program's samples twelve clocks apart even without SRAM contention, not eight.
/// No OUT instruction is emitted: external hardware must disable the bus output driver.
/// This is bounded handshake capture, not general token/DATA reception, timeout handling,
/// clock recovery, or an autonomous USB device.
///
/// # Errors
/// Returns [`FirmwareError::InstructionEncoding`] if an instruction cannot be encoded.
pub fn compile_full_speed_handshake_receiver() -> Result<Vec<u16>, FirmwareError> {
    let mut words = vec![
        instruction(Instr::Ldi { reg: 0, imm: 0 })?,
        instruction(Instr::Store {
            reg: 0,
            addr: FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS,
        })?,
        instruction(Instr::Wait { high: true, pin: 0 })?,
        instruction(Instr::Wait { high: true, pin: 1 })?,
        instruction(Instr::Dly { cycles: 2 })?,
    ];
    for address in 0..FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS {
        words.push(instruction(Instr::In { reg: 0 })?);
        words.push(instruction(Instr::Store {
            reg: 0,
            addr: address,
        })?);
        if address + 1 < FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS {
            words.push(instruction(Instr::Dly { cycles: 5 })?);
        }
    }
    words.push(instruction(Instr::Ldi { reg: 0, imm: 1 })?);
    words.push(instruction(Instr::Store {
        reg: 0,
        addr: FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS,
    })?);
    words.push(instruction(Instr::Jmp {
        cond: Cond::Always,
        pin: 0,
        addr: 63,
    })?);
    Ok(words)
}

/// Decodes captured Full-Speed D+/D− pin bytes, one byte per bit slot, excluding idle before SYNC.
///
/// Bit 0 is D+ and bit 1 is D−; unrelated input bits are ignored. The final samples must contain
/// two SE0 slots followed by J. This can decode the bounded CPU handshake capture or a larger
/// externally acquired token/DATA capture. DATA payloads are limited to 1023 bytes by the shared
/// Full-Speed decoder. It performs packet validation in software, not on CPU.
///
/// # Errors
/// Returns [`FirmwareReceiveError::InvalidLineState`] for SE1, or a packet framing, PID, stuffing,
/// length or CRC error.
pub fn decode_full_speed_capture(samples: &[u8]) -> Result<UsbPacket, FirmwareReceiveError> {
    let mut states = Vec::with_capacity(samples.len() + 1);
    states.push(LineState::J);
    for (index, &pins) in samples.iter().enumerate() {
        states.push(match pins & 0b11 {
            0b00 => LineState::Se0,
            0b01 => LineState::J,
            0b10 => LineState::K,
            _ => return Err(FirmwareReceiveError::InvalidLineState { index, pins }),
        });
    }
    Ok(UsbPacket::decode_full_speed_line_states(&states)?)
}

/// Reports why a USB packet cannot be compiled into a CPU program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum FirmwareError {
    /// The packet type or PID is unavailable to the selected line-rate compiler.
    #[error("packet type or PID is not supported by the selected USB line rate")]
    UnsupportedPacket,
    /// A generated delay does not fit the instruction encoding.
    #[error("USB line run of {slots} slots exceeds the CPU delay range")]
    DelayOutOfRange { slots: usize },
    /// The generated program exceeds the CPU instruction memory.
    #[error("packet needs {words} instruction words; the CPU holds {capacity}")]
    ProgramTooLong { words: usize, capacity: usize },
    /// An instruction field did not fit its encoding.
    #[error(transparent)]
    InstructionEncoding(#[from] EncodeError),
}

/// Compiles a USB 1.x/2.0 Full-Speed packet into an 8-bit CPU program.
///
/// The program drives D+ on output bit 0 and D− on output bit 1, uses eight CPU cycles per bit slot,
/// and leaves the bus at idle J after EOP. It emits the complete packet as an unrolled waveform; the
/// program is limited by the CPU's 64-word instruction memory. The returned words are not padded,
/// so a hardware loader must initialize unused instruction words as NOP.
///
/// Supported packets are OUT, IN and SETUP tokens, SOF, DATA0/DATA1 packets, and ACK/NAK/STALL
/// handshakes. High-Speed-only PIDs are rejected.
///
/// # Errors
/// Returns [`FirmwareError::UnsupportedPacket`] for High-Speed-only PIDs,
/// [`FirmwareError::DelayOutOfRange`] when a line-state run cannot be timed by one DLY,
/// [`FirmwareError::ProgramTooLong`] when the program does not fit instruction memory, or
/// [`FirmwareError::InstructionEncoding`] if an instruction field is invalid.
pub fn compile_full_speed_packet(packet: &UsbPacket) -> Result<Vec<u16>, FirmwareError> {
    compile_packet(packet, FULL_SPEED_CLOCKS_PER_BIT, 0b01, 0b10)
}

/// Compiles a USB 1.x Low-Speed packet into an 8-bit CPU program.
///
/// The program drives D− on output bit 1 for J and D+ on output bit 0 for K, uses 64 CPU cycles per
/// bit slot, and leaves the bus at idle J after EOP. It emits the complete packet as an unrolled
/// waveform and is limited by the CPU's 64-word instruction memory. The returned words are not
/// padded, so a hardware loader must initialize unused instruction words as NOP. Supported packets
/// are OUT, IN and SETUP tokens, DATA0/DATA1 packets, and ACK/NAK/STALL handshakes; SOF and
/// High-Speed-only PIDs are rejected.
///
/// # Errors
/// Returns [`FirmwareError::UnsupportedPacket`] for SOF or High-Speed-only PIDs,
/// [`FirmwareError::DelayOutOfRange`] when a line-state run cannot be timed by one DLY,
/// [`FirmwareError::ProgramTooLong`] when the program does not fit instruction memory, or
/// [`FirmwareError::InstructionEncoding`] if an instruction field is invalid.
pub fn compile_low_speed_packet(packet: &UsbPacket) -> Result<Vec<u16>, FirmwareError> {
    if matches!(packet.kind, PacketKind::Sof(_)) {
        return Err(FirmwareError::UnsupportedPacket);
    }
    compile_packet(packet, LOW_SPEED_CLOCKS_PER_BIT, 0b10, 0b01)
}

fn compile_packet(
    packet: &UsbPacket,
    clocks_per_bit: usize,
    j_pins: u8,
    k_pins: u8,
) -> Result<Vec<u16>, FirmwareError> {
    if !is_supported_packet(packet) {
        return Err(FirmwareError::UnsupportedPacket);
    }

    let mut words = vec![
        instruction(Instr::Ldi {
            reg: 1,
            imm: j_pins,
        })?,
        instruction(Instr::Ldi {
            reg: 2,
            imm: k_pins,
        })?,
        instruction(Instr::Ldi { reg: 3, imm: 0 })?,
    ];
    for (state, slots) in line_runs(&packet.full_speed_line_states()) {
        let cycles = slots
            .checked_mul(clocks_per_bit)
            .and_then(|cycles| cycles.checked_sub(2))
            .filter(|cycles| *cycles <= 0x0fff)
            .ok_or(FirmwareError::DelayOutOfRange { slots })?;
        words.push(instruction(Instr::Out {
            reg: line_register(state),
        })?);
        words.push(instruction(Instr::Dly {
            cycles: u16::try_from(cycles).map_err(|_| FirmwareError::DelayOutOfRange { slots })?,
        })?);
    }

    let hold_address = words.len();
    let word_count = hold_address + 1;
    if word_count > IMEM_WORDS {
        return Err(FirmwareError::ProgramTooLong {
            words: word_count,
            capacity: IMEM_WORDS,
        });
    }
    let hold_address = u8::try_from(hold_address).map_err(|_| FirmwareError::ProgramTooLong {
        words: word_count,
        capacity: IMEM_WORDS,
    })?;
    words.push(instruction(Instr::Jmp {
        cond: Cond::Always,
        pin: 0,
        addr: hold_address,
    })?);
    Ok(words)
}

/// Returns whether every field in `packet` is supported by both line-rate packet compilers.
const fn is_supported_packet(packet: &UsbPacket) -> bool {
    match packet.kind {
        PacketKind::Token { pid, .. } => {
            matches!(pid, TokenPid::Out | TokenPid::In | TokenPid::Setup)
        }
        PacketKind::Sof(_) => true,
        PacketKind::Data { pid, .. } => matches!(pid, DataPid::Data0 | DataPid::Data1),
        PacketKind::Handshake(pid) => matches!(
            pid,
            HandshakePid::Ack | HandshakePid::Nak | HandshakePid::Stall
        ),
    }
}

/// Returns the output register for a differential line state.
const fn line_register(state: LineState) -> u8 {
    match state {
        LineState::J => 1,
        LineState::K => 2,
        LineState::Se0 => 3,
    }
}

/// Encodes one instruction and propagates an invalid field rather than assuming it fits.
const fn instruction(instruction: Instr) -> Result<u16, FirmwareError> {
    match instruction.encode() {
        Ok(word) => Ok(word),
        Err(error) => Err(FirmwareError::InstructionEncoding(error)),
    }
}

/// Groups adjacent equal line states so a single OUT/DLY pair can hold each run.
fn line_runs(states: &[LineState]) -> Vec<(LineState, usize)> {
    let mut runs = Vec::new();
    for &state in states {
        if let Some((last_state, slots)) = runs.last_mut()
            && *last_state == state
        {
            *slots += 1;
        } else {
            runs.push((state, 1));
        }
    }
    runs
}
