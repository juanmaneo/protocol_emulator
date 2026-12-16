// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! USB 3.2 Gen 1 coding, training, packet CRCs and integrated U0 link operation.
//! [`port::Gen1Port`] takes a completed downstream [`polling`] handshake, schedules
//! contiguous DPH/DPP transfers, services header credits and the 10us/5ms link timers,
//! and preserves buffers/sequences across externally completed physical Recovery.
//! [`endpoint`] provides non-stream bulk sender/receiver bursts with endpoint ACK/retry
//! retention independent of link sequence numbers. [`power`] and the port implement
//! downstream U1/U2/U3 handshakes, presence and exit/supervision deadlines. PHY adapters
//! must report actual command/header/transfer, LFPS and Recovery completions in order.
//! Gen 2 and USB4 Gen 4 coding primitives are provided in submodules, not integrated ports.
//! Idle/SKP batches share the port's continuing coding state; their cadence/insertion
//! policy and physical transmission remain external. Rx.Detect/Polling acquisition,
//! electrical LFPS, Recovery/Hot Reset/Loopback training, upstream-port policy,
//! enumeration/LMP negotiation, control/interrupt/isochronous endpoints, bulk streams,
//! endpoint transaction timers and halt/reset policy also remain external.
//! Wire rules follow [USB 3.2 Revision 1.1](https://www.usb.org/document-library/usb-32-revision-11-june-2022).

#[path = "superspeed_tables.rs"]
mod tables;

/// Gen 1x1 bidirectional Polling.Configuration handshake accounting, without LTSSM policy.
pub mod configuration;
/// Non-stream bulk endpoint sequencing, retained retries and bounded burst processing.
pub mod endpoint;
/// Gen 1x1 packet and link-command framing ordered sets.
pub mod framing;
/// USB 3.2 Gen 2 128b/132b data-block and scrambler primitives.
pub mod gen2;
/// USB4 Gen 4 binary/ternary symbol and RS-FEC primitives.
pub mod gen4;
/// Gen1 header buffering, cyclic credits, acknowledgements and Recovery replay.
pub mod header_link;
/// Gen 1x1 Polling.Idle handshake accounting with explicit coding and framing inputs.
pub mod idle;
/// Gen 1x1 link-command layouts, CRC-5 validation and bounded receive coding.
pub mod link_commands;
/// Gen 1 ordered-set layouts and single-lane receive-side training handshake detection.
pub mod ordered_sets;
/// Gen1 header and data-payload framing and CRC validation at the decoded-symbol boundary.
pub mod packet;
/// Bounded downstream SuperSpeed Gen 1x1 Polling transitions, handshakes and timeouts.
pub mod polling;
/// Integrated Gen1 U0 scheduler, timed header credits and explicit PHY completion callbacks.
pub mod port;
/// Downstream Gen1 power entry, LFPS exit deadlines and low-power supervision policy.
pub mod power;
/// Contiguous DPH/DPP association for Gen1 link transfers.
pub mod transfer;

/// Names the running disparity before the next 8b/10b symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunningDisparity {
    /// The running disparity is negative.
    Negative,
    /// The running disparity is positive.
    Positive,
}

impl RunningDisparity {
    const fn table_index(self) -> usize {
        match self {
            Self::Negative => 0,
            Self::Positive => 1,
        }
    }

    const fn opposite(self) -> Self {
        match self {
            Self::Negative => Self::Positive,
            Self::Positive => Self::Negative,
        }
    }
}

/// Names one of the control characters defined by USB 3.2 Gen 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlSymbol {
    /// K28.0.
    K28_0,
    /// K28.1.
    K28_1,
    /// K28.2.
    K28_2,
    /// K28.3.
    K28_3,
    /// K28.4.
    K28_4,
    /// K28.5, the COM comma.
    K28_5,
    /// K28.6.
    K28_6,
    /// K28.7.
    K28_7,
    /// K23.7.
    K23_7,
    /// K27.7.
    K27_7,
    /// K29.7.
    K29_7,
    /// K30.7.
    K30_7,
}

impl ControlSymbol {
    const fn table_index(self) -> usize {
        match self {
            Self::K28_0 => 0,
            Self::K28_1 => 1,
            Self::K28_2 => 2,
            Self::K28_3 => 3,
            Self::K28_4 => 4,
            Self::K28_5 => 5,
            Self::K28_6 => 6,
            Self::K28_7 => 7,
            Self::K23_7 => 8,
            Self::K27_7 => 9,
            Self::K29_7 => 10,
            Self::K30_7 => 11,
        }
    }
}

/// Names an 8-bit data character or a defined control character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    /// An 8-bit data character.
    Data(u8),
    /// A control character.
    Control(ControlSymbol),
}

/// Holds one 10-bit code group in transmission order, with the first transmitted bit at bit 9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeWord10(u16);

impl CodeWord10 {
    /// Creates a code group from its ten transmission-order bits.
    ///
    /// # Errors
    /// Returns [`CodecError::CodeWordOutOfRange`] when `value` has bits outside the low ten.
    pub const fn new(value: u16) -> Result<Self, CodecError> {
        if value <= 0x03ff {
            Ok(Self(value))
        } else {
            Err(CodecError::CodeWordOutOfRange(value))
        }
    }

    /// Returns the ten-bit code group, where bit 9 is transmitted first.
    pub const fn get(self) -> u16 {
        self.0
    }

    /// Returns the code group as ten bits in transmission order.
    pub fn bits(self) -> [bool; 10] {
        std::array::from_fn(|index| self.0 & (1 << (9 - index)) != 0)
    }
}

/// Reports invalid 8b/10b code groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    /// The raw code group contains more than ten bits.
    #[error("8b/10b codeword 0x{0:04X} exceeds ten bits")]
    CodeWordOutOfRange(u16),
    /// The code group is not a defined data or control symbol.
    #[error("0x{0:03X} is not a defined 8b/10b codeword")]
    InvalidCodeWord(u16),
    /// The code group is valid only for the opposite running disparity.
    #[error("8b/10b codeword 0x{codeword:03X} is invalid for running disparity {expected:?}")]
    RunningDisparityMismatch {
        codeword: u16,
        expected: RunningDisparity,
    },
}

/// Encodes 8-bit data and defined control symbols while maintaining running disparity.
#[derive(Debug)]
pub struct Encoder {
    disparity: RunningDisparity,
}

impl Encoder {
    /// Creates an encoder with the transmitter's initial running disparity.
    pub const fn new(disparity: RunningDisparity) -> Self {
        Self { disparity }
    }

    /// Encodes one symbol and advances running disparity.
    pub fn encode(&mut self, symbol: Symbol) -> CodeWord10 {
        let column = self.disparity.table_index();
        let codeword = match symbol {
            Symbol::Data(byte) => tables::DATA_CODEWORDS[usize::from(byte)][column],
            Symbol::Control(control) => tables::CONTROL_CODEWORDS[control.table_index()][column],
        };
        self.disparity = next_disparity(codeword, self.disparity);
        CodeWord10(codeword)
    }

    /// Returns the running disparity for the next symbol.
    pub const fn running_disparity(&self) -> RunningDisparity {
        self.disparity
    }
}

/// Decodes 10-bit code groups while maintaining the receiver's running disparity.
#[derive(Debug)]
pub struct Decoder {
    disparity: RunningDisparity,
}

/// Selects whether Gen 1 data bytes are in ordinary traffic or a training sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gen1Context {
    /// Scramble data bytes.
    Normal,
    /// Leave data bytes unchanged while advancing the LFSR.
    Training,
}

/// Maintains the USB 3.2 Gen 1 16-bit data scrambler.
#[derive(Debug)]
pub struct Gen1Scrambler {
    lfsr: u16,
}

impl Gen1Scrambler {
    /// Creates a scrambler with the specified Gen 1 seed `0xFFFF`.
    pub const fn new() -> Self {
        Self { lfsr: 0xffff }
    }

    /// Scrambles or descrambles one data/control symbol and advances or resets the LFSR per Gen 1 rules.
    ///
    /// COM (`K28.5`) resets the LFSR and passes unchanged. SKP (`K28.1`) passes unchanged without
    /// advancing. Other control symbols and training data pass unchanged while advancing.
    pub fn process(&mut self, symbol: Symbol, context: Gen1Context) -> Symbol {
        match symbol {
            Symbol::Control(ControlSymbol::K28_5) => {
                self.lfsr = 0xffff;
                symbol
            }
            Symbol::Control(ControlSymbol::K28_1) => symbol,
            Symbol::Control(_) => {
                self.lfsr = advance_gen1_lfsr(self.lfsr);
                symbol
            }
            Symbol::Data(byte) => {
                let output = match context {
                    Gen1Context::Normal => scramble_gen1_byte(byte, self.lfsr),
                    Gen1Context::Training => byte,
                };
                self.lfsr = advance_gen1_lfsr(self.lfsr);
                Symbol::Data(output)
            }
        }
    }
}

impl Default for Gen1Scrambler {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Creates a decoder with the disparity established during symbol lock.
    pub const fn new(disparity: RunningDisparity) -> Self {
        Self { disparity }
    }

    /// Decodes one symbol and advances running disparity.
    ///
    /// # Errors
    /// Returns [`CodecError::InvalidCodeWord`] for an undefined code group or
    /// [`CodecError::RunningDisparityMismatch`] if it is valid only under the opposite disparity.
    pub fn decode(&mut self, codeword: CodeWord10) -> Result<Symbol, CodecError> {
        let current_column = self.disparity.table_index();
        let opposite_column = self.disparity.opposite().table_index();
        if let Some(byte) = find_data_byte(codeword.0, current_column) {
            self.disparity = next_disparity(codeword.0, self.disparity);
            return Ok(Symbol::Data(byte));
        }
        if let Some(control) = find_control(codeword.0, current_column) {
            self.disparity = next_disparity(codeword.0, self.disparity);
            return Ok(Symbol::Control(control));
        }
        if find_data_byte(codeword.0, opposite_column).is_some()
            || find_control(codeword.0, opposite_column).is_some()
        {
            return Err(CodecError::RunningDisparityMismatch {
                codeword: codeword.0,
                expected: self.disparity,
            });
        }
        Err(CodecError::InvalidCodeWord(codeword.0))
    }

    /// Returns the running disparity for the next code group.
    pub const fn running_disparity(&self) -> RunningDisparity {
        self.disparity
    }
}

fn scramble_gen1_byte(byte: u8, lfsr: u16) -> u8 {
    (0..8).fold(0, |output, index| {
        let data_bit = byte & (1 << index) != 0;
        let lfsr_bit = lfsr & (1 << (15 - index)) != 0;
        output | (u8::from(data_bit ^ lfsr_bit) << index)
    })
}

fn advance_gen1_lfsr(lfsr: u16) -> u16 {
    let bit = |index: u32| lfsr & (1_u16 << index) != 0;
    let output_bits = [
        bit(8),
        bit(9),
        bit(10),
        bit(11) ^ bit(8),
        bit(12) ^ bit(9) ^ bit(8),
        bit(13) ^ bit(10) ^ bit(9) ^ bit(8),
        bit(14) ^ bit(11) ^ bit(10) ^ bit(9),
        bit(15) ^ bit(12) ^ bit(11) ^ bit(10),
        bit(0) ^ bit(13) ^ bit(12) ^ bit(11),
        bit(1) ^ bit(14) ^ bit(13) ^ bit(12),
        bit(2) ^ bit(15) ^ bit(14) ^ bit(13),
        bit(3) ^ bit(15) ^ bit(14),
        bit(4) ^ bit(15),
        bit(5),
        bit(6),
        bit(7),
    ];
    output_bits
        .into_iter()
        .enumerate()
        .fold(0_u16, |value, (index, set)| {
            value | (u16::from(set) << index)
        })
}

fn find_data_byte(codeword: u16, column: usize) -> Option<u8> {
    tables::DATA_CODEWORDS
        .iter()
        .position(|codes| codes[column] == codeword)
        .map(|index| index as u8)
}

fn find_control(codeword: u16, column: usize) -> Option<ControlSymbol> {
    tables::CONTROL_CODEWORDS
        .iter()
        .position(|codes| codes[column] == codeword)
        .map(|index| match index {
            0 => ControlSymbol::K28_0,
            1 => ControlSymbol::K28_1,
            2 => ControlSymbol::K28_2,
            3 => ControlSymbol::K28_3,
            4 => ControlSymbol::K28_4,
            5 => ControlSymbol::K28_5,
            6 => ControlSymbol::K28_6,
            7 => ControlSymbol::K28_7,
            8 => ControlSymbol::K23_7,
            9 => ControlSymbol::K27_7,
            10 => ControlSymbol::K29_7,
            _ => ControlSymbol::K30_7,
        })
}

fn next_disparity(codeword: u16, current: RunningDisparity) -> RunningDisparity {
    match codeword.count_ones().cmp(&5) {
        std::cmp::Ordering::Less => RunningDisparity::Negative,
        std::cmp::Ordering::Equal => current,
        std::cmp::Ordering::Greater => RunningDisparity::Positive,
    }
}
