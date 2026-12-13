// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Compiles one USB full-speed packet into a timed program for the 8-bit CPU.

use thiserror::Error;

use crate::isa::{Cond, EncodeError, IMEM_WORDS, Instr};

use super::{
    DataPid, FULL_SPEED_CLOCKS_PER_BIT, HandshakePid, LineState, PacketKind, TokenPid, UsbPacket,
};

/// Reports why a USB packet cannot be compiled into a CPU program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum FirmwareError {
    /// The packet uses a PID available only at High-Speed.
    #[error("packet PID is not supported at USB Full-Speed")]
    UnsupportedPacket,
    /// A generated delay does not fit the instruction encoding.
    #[error("Full-Speed line run of {slots} slots exceeds the CPU delay range")]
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
/// The program drives D+ on output bit 0 and D− on bit 1, uses eight CPU cycles per bit slot, and
/// leaves the bus at idle J after EOP. It emits the complete packet as an unrolled waveform; the
/// program is limited by the CPU's 64-word instruction memory. The returned words are not padded,
/// so a hardware loader must initialize unused instruction words as NOP.
///
/// Supported packets are OUT, IN and SETUP tokens, SOF, DATA0/DATA1 packets, and ACK/NAK/STALL
/// handshakes. High-Speed-only PIDs are rejected.
///
/// # Errors
/// Returns [`FirmwareError::UnsupportedPacket`] for High-Speed-only PIDs,
/// [`FirmwareError::DelayOutOfRange`] when a line-state run cannot be timed by one DLY, or
/// [`FirmwareError::ProgramTooLong`] when the program does not fit instruction memory.
pub fn compile_full_speed_packet(packet: &UsbPacket) -> Result<Vec<u16>, FirmwareError> {
    if !is_full_speed_packet(packet) {
        return Err(FirmwareError::UnsupportedPacket);
    }

    let mut words = vec![
        instruction(Instr::Ldi { reg: 1, imm: 1 })?,
        instruction(Instr::Ldi { reg: 2, imm: 2 })?,
        instruction(Instr::Ldi { reg: 3, imm: 0 })?,
    ];
    for (state, slots) in line_runs(&packet.full_speed_line_states()) {
        let cycles = slots
            .checked_mul(FULL_SPEED_CLOCKS_PER_BIT)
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

/// Returns whether every field in `packet` is valid for a Full-Speed transmitter.
const fn is_full_speed_packet(packet: &UsbPacket) -> bool {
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
