// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Compiles USB Low-Speed and Full-Speed packets into timed CPU programs.
//!
//! The unrolled packet compilers and bounded handshake receiver target the 8-bit CPU. For the
//! 32-bit Brick with stalling shared SRAM, [`compile_full_speed_receiver`] captures raw input pins
//! and [`compile_full_speed_transmitter`] sends a host-prepared [`FullSpeedTxBuffer`].
//! [`compile_full_speed_stream_transmitter`] adds live refill on the uncached Rust Brick under
//! an exact SRAM service-time contract; it is not a contention-tolerant replacement.
//! [`compile_usb_cpu_transmitter`] instead feeds an optional external deterministic serializer
//! using [`UsbCpuTxPacket`] records. That path tolerates variable memory latency by reporting
//! underrun rather than altering USB timing; it is not CPU pin bitbanging.

mod capture;
mod peripheral_tx;
mod staged_tx;
mod stream_tx;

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

pub use stream_tx::{
    FULL_SPEED_STREAM_TX_ASSEMBLY, FULL_SPEED_STREAM_TX_COMPLETE,
    FULL_SPEED_STREAM_TX_FIRST_ADDRESS, FULL_SPEED_STREAM_TX_MAX_PAYLOAD,
    FULL_SPEED_STREAM_TX_REFILL_ADDRESS, FULL_SPEED_STREAM_TX_SLOTS_PER_CHUNK,
    FULL_SPEED_STREAM_TX_START_PIN, FULL_SPEED_STREAM_TX_STATUS_ADDRESS, FullSpeedTxStream,
    FullSpeedTxStreamError, compile_full_speed_stream_transmitter,
};

pub use peripheral_tx::{
    InvalidUsbCpuTxStatus, USB_CPU_TX_ASSEMBLY, USB_CPU_TX_DATA_ADDRESSES,
    USB_CPU_TX_OUTCOME_ADDRESS, USB_CPU_TX_REQUEST_PIN, USB_CPU_TX_SEQUENCE_ADDRESS,
    UsbCpuTxOutcome, UsbCpuTxPacket, compile_usb_cpu_transmitter,
};

use thiserror::Error;

use crate::isa::{
    Cond, EncodeError, Encoding, Field, FieldValues, IMEM_WORDS, Instr, THREE_BIT_VALUES,
};

use super::{
    DataPid, FULL_SPEED_CLOCKS_PER_BIT, HandshakePid, LOW_SPEED_CLOCKS_PER_BIT, LineState,
    PacketError, PacketKind, TokenPid, UsbPacket,
};

/// Number of bit-slot samples captured by the bounded Full-Speed handshake receiver.
pub const FULL_SPEED_HANDSHAKE_CAPTURE_SLOTS: usize = 19;
/// Data-memory word containing the handshake receiver's completion flag (zero then one).
pub const FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS: u8 = 19;

const HANDSHAKE_ADDRESSES: [Field<7>; FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS as usize + 1] =
    FieldValues::<7, { FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS as usize + 1 }>::VALUES;
const JUMP_ADDRESSES: [Field<6>; IMEM_WORDS] = FieldValues::<6, IMEM_WORDS>::VALUES;

// Bit stuffing bounds equal-state runs to eight slots including the SYNC boundary.
// Fixed-size chunks retain timing even if a future producer yields a longer run.
const FULL_SPEED_DELAYS: [Field<12>; 8] = PacketDelays::<FULL_SPEED_CLOCKS_PER_BIT>::VALUES;
const LOW_SPEED_DELAYS: [Field<12>; 8] = PacketDelays::<LOW_SPEED_CLOCKS_PER_BIT>::VALUES;

struct PacketDelays<const CLOCKS_PER_BIT: usize>;

impl<const CLOCKS_PER_BIT: usize> PacketDelays<CLOCKS_PER_BIT> {
    const VALUES: [Field<12>; 8] = {
        // Constant evaluation proves every duration is in 0..=510, before any program runs.
        assert!(CLOCKS_PER_BIT >= 2 && CLOCKS_PER_BIT <= 64);
        let fields = FieldValues::<12, 512>::VALUES;
        let mut delays = [fields[0]; 8];
        let mut index = 0;
        while index < delays.len() {
            delays[index] = fields[(index + 1) * CLOCKS_PER_BIT - 2];
            index += 1;
        }
        delays
    };
}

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
    let reg = THREE_BIT_VALUES[0];
    let complete_address = HANDSHAKE_ADDRESSES[FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS as usize];
    let mut words = vec![
        Encoding::Ldi { reg, imm: 0 }.encode(),
        Encoding::Store {
            reg,
            addr: complete_address,
        }
        .encode(),
        Encoding::Wait {
            high: true,
            pin: THREE_BIT_VALUES[0],
        }
        .encode(),
        Encoding::Wait {
            high: true,
            pin: THREE_BIT_VALUES[1],
        }
        .encode(),
        Encoding::Dly {
            cycles: Field::from_byte(2),
        }
        .encode(),
    ];
    for (index, &address) in HANDSHAKE_ADDRESSES[..FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS as usize]
        .iter()
        .enumerate()
    {
        words.push(Encoding::In { reg }.encode());
        words.push(Encoding::Store { reg, addr: address }.encode());
        if index + 1 < FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS as usize {
            words.push(
                Encoding::Dly {
                    cycles: Field::from_byte(5),
                }
                .encode(),
            );
        }
    }
    words.push(Encoding::Ldi { reg, imm: 1 }.encode());
    words.push(
        Encoding::Store {
            reg,
            addr: complete_address,
        }
        .encode(),
    );
    words.push(
        Encoding::Jmp {
            cond: Cond::Always,
            pin: THREE_BIT_VALUES[0],
            addr: JUMP_ADDRESSES[63],
        }
        .encode(),
    );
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
    compile_packet(packet, &FULL_SPEED_DELAYS, 0b01, 0b10)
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
    compile_packet(packet, &LOW_SPEED_DELAYS, 0b10, 0b01)
}

fn compile_packet(
    packet: &UsbPacket,
    delays: &[Field<12>; 8],
    j_pins: u8,
    k_pins: u8,
) -> Result<Vec<u16>, FirmwareError> {
    if !is_supported_packet(packet) {
        return Err(FirmwareError::UnsupportedPacket);
    }

    let mut words = vec![
        Encoding::Ldi {
            reg: THREE_BIT_VALUES[1],
            imm: j_pins,
        }
        .encode(),
        Encoding::Ldi {
            reg: THREE_BIT_VALUES[2],
            imm: k_pins,
        }
        .encode(),
        Encoding::Ldi {
            reg: THREE_BIT_VALUES[3],
            imm: 0,
        }
        .encode(),
    ];
    for run in packet
        .full_speed_line_states()
        .chunk_by(|left, right| left == right)
    {
        for chunk in run.chunks(delays.len()) {
            words.push(
                Encoding::Out {
                    reg: line_register(chunk[0]),
                }
                .encode(),
            );
            words.push(
                Encoding::Dly {
                    cycles: delays[chunk.len() - 1],
                }
                .encode(),
            );
        }
    }

    // A six-bit terminal address also proves the entire program fits in IMEM.
    let hold_address = Field::new(words.len()).ok_or(FirmwareError::ProgramTooLong {
        words: words.len() + 1,
        capacity: IMEM_WORDS,
    })?;
    words.push(
        Encoding::Jmp {
            cond: Cond::Always,
            pin: THREE_BIT_VALUES[0],
            addr: hold_address,
        }
        .encode(),
    );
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
const fn line_register(state: LineState) -> Field<3> {
    match state {
        LineState::J => THREE_BIT_VALUES[1],
        LineState::K => THREE_BIT_VALUES[2],
        LineState::Se0 => THREE_BIT_VALUES[3],
    }
}

/// Keeps the raw-instruction boundary for the staged transmitter; typed emitters need no adapter.
fn instruction(instruction: Instr) -> Result<u16, FirmwareError> {
    instruction.encode().map_err(FirmwareError::from)
}
