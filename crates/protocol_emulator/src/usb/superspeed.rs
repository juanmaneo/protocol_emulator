// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! USB 3.2 Gen 1 8b/10b symbol coding. This module models symbols and running disparity; it does not
//! model USB link training, ordered-set sequencing, scrambling, SKP insertion or the electrical PHY.

#[path = "superspeed_tables.rs"]
mod tables;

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
pub struct Decoder {
    disparity: RunningDisparity,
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
