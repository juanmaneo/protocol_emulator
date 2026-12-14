// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Stages a bounded runtime waveform from shared SRAM before starting Full-Speed transmission.

use crate::isa::{AluOp, Cond, Dst, Instr, Src};

use super::{FirmwareError, instruction, is_supported_packet};
use crate::usb::{LineState, UsbPacket};

/// CPU data-word address of the transmitter's status; words below it hold the staged waveform.
///
/// Status fits the low SRAM half. A value is observable as soon as that half is written, although
/// the CPU can still be finishing the high-half write; this never accesses the waveform words.
pub const FULL_SPEED_TX_STATUS_ADDRESS: u8 = 5;
/// Number of 32-bit CPU data words in a [`FullSpeedTxBuffer`].
pub const FULL_SPEED_TX_WORDS: usize = FULL_SPEED_TX_STATUS_ADDRESS as usize;
/// Input pin used for the transmitter's level-held request/acknowledgement handshake.
pub const FULL_SPEED_TX_REQUEST_PIN: u8 = 7;
/// Status value while loading or transmitting; also the reset value of Brick SRAM.
pub const FULL_SPEED_TX_BUSY: u8 = 0;
/// Status value permitting the producer to replace the waveform and assert the request pin.
pub const FULL_SPEED_TX_READY: u8 = 1;
/// Status value after EOP and at least eight clocks of idle J; held until request goes low.
pub const FULL_SPEED_TX_COMPLETE: u8 = 2;

const SLOTS_PER_WORD: usize = 31;
/// Maximum NRZI bit slots, including SYNC, PID, stuffing and CRC, but excluding the three EOP slots.
pub const FULL_SPEED_TX_MAX_BIT_SLOTS: usize = FULL_SPEED_TX_WORDS * SLOTS_PER_WORD;

/// Reports why a packet cannot be staged for the bounded Full-Speed transmitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FullSpeedTxError {
    /// A High-Speed-only PID cannot be sent by this Full-Speed transmitter.
    #[error("packet type or PID is not supported by the staged Full-Speed transmitter")]
    UnsupportedPacket,
    /// The stuffed waveform does not fit the five registers reserved for staging.
    #[error(
        "packet needs {bit_slots} NRZI bit slots; staged Full-Speed transmission holds {capacity}"
    )]
    TooManyBitSlots { bit_slots: usize, capacity: usize },
}

/// A host-encoded packet for [`compile_full_speed_transmitter`], independent of its instruction image.
///
/// Each word contains up to 31 chronological NRZI samples, least-significant bit first (J = 1,
/// K = 0), followed by a high sentinel bit. Unused words are zero. The CPU stages all five words
/// into its 32-bit registers before SYNC, consumes the samples, then generates SE0/SE0/J itself.
/// Changing these words changes the packet's contents and length without recompiling firmware.
/// CRC and stuffing are prepared here in host software, not calculated by the target CPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullSpeedTxBuffer {
    words: [u32; FULL_SPEED_TX_WORDS],
    bit_slots: usize,
}

impl FullSpeedTxBuffer {
    /// Encodes a supported packet for the shared-SRAM transmitter.
    ///
    /// Supports OUT/IN/SETUP tokens, SOF, ACK/NAK/STALL, and bounded DATA0/DATA1 packets. Capacity
    /// depends on stuffing, not just payload length; in particular, ordinary eight-byte control
    /// DATA packets fit, but arbitrary Full-Speed maximum-packet sizes do not.
    ///
    /// # Errors
    /// Returns [`FullSpeedTxError::UnsupportedPacket`] for High-Speed-only PIDs, or
    /// [`FullSpeedTxError::TooManyBitSlots`] when the stuffed waveform exceeds 155 NRZI slots.
    pub fn new(packet: &UsbPacket) -> Result<Self, FullSpeedTxError> {
        if !is_supported_packet(packet) {
            return Err(FullSpeedTxError::UnsupportedPacket);
        }
        let states = packet.full_speed_line_states();
        let bit_slots = states
            .iter()
            .skip(1)
            .take_while(|state| **state != LineState::Se0)
            .count();
        if bit_slots > FULL_SPEED_TX_MAX_BIT_SLOTS {
            return Err(FullSpeedTxError::TooManyBitSlots {
                bit_slots,
                capacity: FULL_SPEED_TX_MAX_BIT_SLOTS,
            });
        }

        let mut words = [0; FULL_SPEED_TX_WORDS];
        for (index, state) in states.iter().skip(1).take(bit_slots).enumerate() {
            if *state == LineState::J {
                words[index / SLOTS_PER_WORD] |= 1 << (index % SLOTS_PER_WORD);
            }
        }
        for (index, word) in words.iter_mut().enumerate() {
            let count = bit_slots
                .saturating_sub(index * SLOTS_PER_WORD)
                .min(SLOTS_PER_WORD);
            if count != 0 {
                *word |= 1 << count;
            }
        }
        Ok(Self { words, bit_slots })
    }

    /// Returns words to copy to CPU data addresses 0 through 4, including zeroed unused words.
    ///
    /// On [`crate::brick::Brick`], these are five 32-bit words (ten physical 16-bit SRAM words).
    /// Copy all five while status is READY and request is low. Keep them unchanged from request
    /// assertion until COMPLETE; partial writes or raw words without the sentinel are not valid.
    #[must_use]
    pub const fn words(&self) -> &[u32; FULL_SPEED_TX_WORDS] {
        &self.words
    }

    /// Returns the number of eight-clock NRZI slots before the generated SE0/SE0/J EOP.
    #[must_use]
    pub const fn bit_slots(&self) -> usize {
        self.bit_slots
    }
}

const ONE: u8 = 5;
const TWO: u8 = 6;
const TEMP: u8 = 7;
const REQUEST_LOW_ADDRESS: u8 = 3;
const FIRST_LOOP_ADDRESS: u8 = 14;
const LOOP_WORDS: u8 = 8;
const EOP_ADDRESS: u8 = FIRST_LOOP_ADDRESS + (FULL_SPEED_TX_STATUS_ADDRESS - 1) * LOOP_WORDS + 7;

/// Compiles a reusable, 59-word Full-Speed transmitter for the **32-bit** CPU in [`crate::brick::Brick`].
///
/// Start with input pin 7 low and status word 5 zero. The firmware drives idle J and publishes
/// READY (1). While READY and request is low, copy a [`FullSpeedTxBuffer`] to words 0..5, then raise
/// pin 7 and hold it high. The CPU publishes BUSY (0), loads all five words through the real
/// stalling memory port, transmits, and publishes COMPLETE (2). Lower request to acknowledge;
/// wait for READY before writing/requesting another packet. It never retransmits a held request.
/// The buffer and status occupy CPU words 0..6 (physical SRAM words 0..12, upper bounds exclusive);
/// other SRAM clients must not overwrite that region during this protocol.
///
/// Timing: each NRZI slot is exactly eight CPU clocks, including every 31-slot register boundary.
/// EOP is exactly 16 clocks of SE0 followed by J, held for at least eight clocks before COMPLETE.
/// At a **96 MHz CPU clock** this is nominal 12 Mb/s Full Speed. This is a digital cycle contract,
/// not evidence that physical hardware closes timing at 96 MHz. A narrower CPU loses staged bits
/// and is not supported. All LD/ST operations are outside SYNC-through-EOP; arbitration can delay
/// READY, start, or completion but cannot stretch packet bit cells. There is no fixed request-to-
/// SYNC latency and no USB response-turnaround guarantee.
///
/// Outputs 0/1 drive D+/D− and outputs 2..7 stay low. External hardware must control output enable
/// and bus ownership; the firmware drives J even when idle. It does not receive packets, compute
/// CRC on target, implement endpoint transactions, or support unbounded/streaming payloads.
///
/// # Errors
/// Returns [`FirmwareError::InstructionEncoding`] if an instruction field cannot be encoded.
/// The fixed image fits the 64-word instruction memory and does not require padding by the caller
/// when loaded with [`crate::brick::Brick::load`].
pub fn compile_full_speed_transmitter() -> Result<Vec<u16>, FirmwareError> {
    let mut program = vec![
        Instr::Ldi {
            reg: ONE,
            imm: FULL_SPEED_TX_READY,
        },
        Instr::Ldi {
            reg: TWO,
            imm: FULL_SPEED_TX_COMPLETE,
        },
        Instr::Out { reg: ONE },
        Instr::Wait {
            high: false,
            pin: FULL_SPEED_TX_REQUEST_PIN,
        },
        Instr::Store {
            reg: ONE,
            addr: FULL_SPEED_TX_STATUS_ADDRESS,
        },
        Instr::Wait {
            high: true,
            pin: FULL_SPEED_TX_REQUEST_PIN,
        },
        Instr::Ldi {
            reg: TEMP,
            imm: FULL_SPEED_TX_BUSY,
        },
        Instr::Store {
            reg: TEMP,
            addr: FULL_SPEED_TX_STATUS_ADDRESS,
        },
    ];
    for reg in 0..FULL_SPEED_TX_STATUS_ADDRESS {
        program.push(Instr::Load { reg, addr: reg });
    }
    program.push(load_q(0));

    for reg in 0..FULL_SPEED_TX_STATUS_ADDRESS {
        program.extend([
            Instr::Alu {
                op: AluOp::And,
                src: Src::Aq,
                dst: Dst::Ram,
                a: ONE,
                b: TEMP,
            },
            Instr::Alu {
                op: AluOp::Sub,
                src: Src::Ab,
                dst: Dst::Ram,
                a: TWO,
                b: TEMP,
            },
            Instr::Out { reg: TEMP },
            // A RAM shift also shifts Q, so the sample stream needs no separate register move.
            Instr::Alu {
                op: AluOp::Or,
                src: Src::Zq,
                dst: Dst::RamShr,
                a: 0,
                b: TEMP,
            },
            Instr::Alu {
                op: AluOp::Sub,
                src: Src::Aq,
                dst: Dst::Ram,
                a: ONE,
                b: TEMP,
            },
            Instr::Jmp {
                cond: Cond::NotZero,
                pin: 0,
                addr: FIRST_LOOP_ADDRESS + reg * LOOP_WORDS,
            },
        ]);
        if reg + 1 < FULL_SPEED_TX_STATUS_ADDRESS {
            // Not-taken JMP + Q load + not-taken JMP costs the same three clocks as a taken JMP.
            // At the last sentinel TEMP is zero, ready for the EOP branch's OUT.
            program.extend([
                load_q(reg + 1),
                Instr::Jmp {
                    cond: Cond::Zero,
                    pin: 0,
                    addr: EOP_ADDRESS,
                },
            ]);
        } else {
            // Four fall-through clocks place EOP at the same edge as the earlier taken branches.
            program.push(Instr::Dly { cycles: 3 });
        }
    }
    program.extend([
        Instr::Out { reg: TEMP },
        Instr::Dly { cycles: 14 },
        Instr::Out { reg: ONE },
        // Stores commit in EX, one stage before OUT, so reserve all eight J clocks explicitly.
        Instr::Dly { cycles: 7 },
        Instr::Store {
            reg: TWO,
            addr: FULL_SPEED_TX_STATUS_ADDRESS,
        },
        Instr::Jmp {
            cond: Cond::Always,
            pin: 0,
            addr: REQUEST_LOW_ADDRESS,
        },
    ]);
    program.into_iter().map(instruction).collect()
}

const fn load_q(reg: u8) -> Instr {
    Instr::Alu {
        op: AluOp::Or,
        src: Src::Za,
        dst: Dst::Q,
        a: reg,
        b: 0,
    }
}
