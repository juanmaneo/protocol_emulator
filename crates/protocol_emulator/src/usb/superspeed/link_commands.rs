// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded Gen 1x1 (SuperSpeed, not SuperSpeedPlus) link-command coding.
//!
//! USB 3.2 Revision 1.1, Sections 7.2.2 and 7.3.5, Tables 7-3 through 7-5 and 7-10:
//! LCSTART precedes two identical little-endian 16-bit words. Each word contains
//! eleven information bits and the Section 7.2.1.1.3 CRC-5. Both copies must pass;
//! the SuperSpeedPlus rule allowing one valid copy does not apply here.
//!
//! Reserved fields are transmitted as zero and ignored on reception (Section 1.8.2.6),
//! but participate in both CRC checks and raw-word equality. Reserved command values
//! and SuperSpeedPlus-only credit series are rejected. This is a codec, not flow-control
//! or power-management policy: sequence progression, credits, port roles, timers,
//! command placement (Section 7.2.2.3), SKP scheduling and LTSSM transitions are external.

use super::framing::{Gen1Framing, Gen1FramingError};
use super::{
    CodeWord10, CodecError, Decoder, Encoder, Gen1Context, Gen1Scrambler, RunningDisparity, Symbol,
};

const INFORMATION_MASK: u16 = 0x07ff;

/// A validated three-bit SuperSpeed header sequence number, not a sequence counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gen1HeaderSequenceNumber(u8);

impl Gen1HeaderSequenceNumber {
    /// Validates a sequence number without truncation or modulo reduction.
    ///
    /// # Errors
    /// Returns [`Gen1LinkError::SequenceOutOfRange`] for values greater than seven.
    pub const fn new(value: u8) -> Result<Self, Gen1LinkError> {
        if value <= 7 {
            Ok(Self(value))
        } else {
            Err(Gen1LinkError::SequenceOutOfRange(value))
        }
    }

    pub(super) const fn from_link_counter(value: u8) -> Self {
        Self(value & 7)
    }

    /// Returns the three-bit sequence number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// The four Rx Header Buffer Credit indexes available in SuperSpeed operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gen1HeaderCredit {
    /// LCRD_A, encoded as zero.
    A,
    /// LCRD_B, encoded as one.
    B,
    /// LCRD_C, encoded as two.
    C,
    /// LCRD_D, encoded as three.
    D,
}

/// A defined SuperSpeed link command with no reserved or out-of-range transmit fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1LinkCommand {
    /// LGOOD_n: acknowledge a header or advertise a header sequence number.
    Lgood(Gen1HeaderSequenceNumber),
    /// LCRD_x: advertise one available Rx Header Buffer Credit.
    Lcrd(Gen1HeaderCredit),
    /// LRTY: precede the first retransmitted header.
    Lrty,
    /// LBAD: report an invalid header packet.
    Lbad,
    /// LGO_U1: request U1 entry.
    LgoU1,
    /// LGO_U2: request U2 entry.
    LgoU2,
    /// LGO_U3: request U3 entry; role restrictions are caller-owned.
    LgoU3,
    /// LAU: accept a low-power entry request.
    Lau,
    /// LXU: reject a U1 or U2 entry request.
    Lxu,
    /// LPMA: acknowledge the power-management acceptance handshake.
    Lpma,
    /// LUP: upstream port presence in U0.
    Lup,
    /// LDN: downstream port presence in U0.
    Ldn,
}

impl Gen1LinkCommand {
    /// Returns a canonical command word including CRC-5, with reserved fields zero.
    ///
    /// Information bits are processed from bit 0 to bit 10 with polynomial `0b00101`,
    /// seed `0b11111` and a complemented remainder whose MSb maps to bit 11.
    /// Byte zero (the low byte) is transmitted first.
    #[must_use]
    pub fn word(self) -> u16 {
        with_crc5(self.information())
    }

    /// Returns LCSTART and both identical command words in transmission order.
    #[must_use]
    pub fn symbols(self) -> [Symbol; 8] {
        let [start0, start1, start2, end] = Gen1Framing::LinkCommandStart.symbols();
        let [low, high] = self.word().to_le_bytes();
        [
            start0,
            start1,
            start2,
            end,
            Symbol::Data(low),
            Symbol::Data(high),
            Symbol::Data(low),
            Symbol::Data(high),
        ]
    }

    /// Encodes one command using the caller's continuing transmitter coding state.
    ///
    /// Normal scrambling includes all four command data bytes: the identical decoded
    /// copies need not have identical wire code groups. K-symbols bypass XOR but advance
    /// the LFSR. Disabled scrambling bypasses XOR only; neither mode reseeds state.
    /// Encoding does not report transport completion or schedule this command or SKPs.
    #[must_use]
    pub fn encode(
        self,
        encoder: &mut Encoder,
        scrambler: &mut Gen1Scrambler,
        scrambling: Gen1LinkScrambling,
    ) -> [CodeWord10; 8] {
        self.symbols()
            .map(|symbol| encoder.encode(scrambler.process(symbol, scrambling.context())))
    }

    /// Parses exactly one aligned, decoded/descrambled eight-symbol command.
    ///
    /// LCSTART tolerates one substituted symbol. All four command-word symbols must
    /// be data, both CRCs must pass, and the raw words must be identical, including
    /// reserved bits. Reserved fields are then ignored; re-encoding clears them.
    ///
    /// # Errors
    /// Returns [`Gen1LinkError::InvalidLength`], [`Gen1LinkError::Framing`],
    /// [`Gen1LinkError::UnexpectedFraming`], [`Gen1LinkError::ExpectedData`],
    /// [`Gen1LinkError::Crc5Mismatch`], [`Gen1LinkError::MismatchedWords`] or
    /// [`Gen1LinkError::ReservedCommand`] for the corresponding wire violation.
    /// An invalid command must not be acted upon; link recovery policy is external.
    pub fn decode(symbols: &[Symbol]) -> Result<Self, Gen1LinkError> {
        let [
            start0,
            start1,
            start2,
            end,
            low,
            high,
            repeat_low,
            repeat_high,
        ] = symbols
        else {
            return Err(Gen1LinkError::InvalidLength {
                received: symbols.len(),
                expected: 8,
            });
        };
        let framing = Gen1Framing::decode(&[*start0, *start1, *start2, *end])?;
        if framing != Gen1Framing::LinkCommandStart {
            return Err(Gen1LinkError::UnexpectedFraming(framing));
        }
        let first = u16::from_le_bytes([data_byte(*low, 4)?, data_byte(*high, 5)?]);
        let second = u16::from_le_bytes([data_byte(*repeat_low, 6)?, data_byte(*repeat_high, 7)?]);
        validate_crc5(first)?;
        validate_crc5(second)?;
        if first != second {
            return Err(Gen1LinkError::MismatchedWords { first, second });
        }
        Self::from_information(first & INFORMATION_MASK)
    }

    const fn information(self) -> u16 {
        match self {
            Self::Lgood(sequence) => u16::from_le_bytes([sequence.get(), 0]),
            Self::Lcrd(credit) => {
                0x0080
                    | match credit {
                        Gen1HeaderCredit::A => 0,
                        Gen1HeaderCredit::B => 1,
                        Gen1HeaderCredit::C => 2,
                        Gen1HeaderCredit::D => 3,
                    }
            }
            Self::Lrty => 0x0100,
            Self::Lbad => 0x0180,
            Self::LgoU1 => 0x0201,
            Self::LgoU2 => 0x0202,
            Self::LgoU3 => 0x0203,
            Self::Lau => 0x0280,
            Self::Lxu => 0x0300,
            Self::Lpma => 0x0380,
            Self::Lup => 0x0400,
            Self::Ldn => 0x0580,
        }
    }

    const fn from_information(information: u16) -> Result<Self, Gen1LinkError> {
        let subtype = information.to_le_bytes()[0] & 0x0f;
        // Only class/type and defined subtype bits select a command; b6:4 is reserved.
        match information & 0x0780 {
            0x0000 => Ok(Self::Lgood(Gen1HeaderSequenceNumber(subtype & 7))),
            0x0080 if subtype & 4 == 0 => Ok(Self::Lcrd(match subtype & 3 {
                0 => Gen1HeaderCredit::A,
                1 => Gen1HeaderCredit::B,
                2 => Gen1HeaderCredit::C,
                _ => Gen1HeaderCredit::D,
            })),
            0x0100 => Ok(Self::Lrty),
            0x0180 => Ok(Self::Lbad),
            0x0200 if subtype == 1 => Ok(Self::LgoU1),
            0x0200 if subtype == 2 => Ok(Self::LgoU2),
            0x0200 if subtype == 3 => Ok(Self::LgoU3),
            0x0280 => Ok(Self::Lau),
            0x0300 => Ok(Self::Lxu),
            0x0380 => Ok(Self::Lpma),
            0x0400 => Ok(Self::Lup),
            0x0580 => Ok(Self::Ldn),
            _ => Err(Gen1LinkError::ReservedCommand(information)),
        }
    }
}

/// Caller-selected ordinary-traffic scrambling policy; this does not apply TS2 controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1LinkScrambling {
    /// XOR data with the continuing LFSR, as required for normal operation.
    Enabled,
    /// Bypass data XOR for directed debug operation, while still advancing the LFSR.
    Disabled,
}

impl Gen1LinkScrambling {
    const fn context(self) -> Gen1Context {
        match self {
            Self::Enabled => Gen1Context::Normal,
            Self::Disabled => Gen1Context::Training,
        }
    }
}

/// A bounded link-command/framing violation or a loss of receive coding state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Gen1LinkError {
    /// A transmit sequence number does not fit the three-bit SuperSpeed field.
    #[error("Gen 1 header sequence number {0} exceeds seven")]
    SequenceOutOfRange(u8),
    /// The input is not exactly one requested command or framing ordered set.
    #[error("Gen 1 link input requires {expected} symbols, received {received}")]
    InvalidLength {
        /// Number of supplied symbols or code groups.
        received: usize,
        /// Exact number required by the requested bounded operation.
        expected: usize,
    },
    /// The four framing symbols do not identify a supported ordered set.
    #[error("Gen 1 link framing failed: {0}")]
    Framing(#[from] Gen1FramingError),
    /// A command input begins with a different valid framing ordered set.
    #[error("expected LCSTART, received {0:?}")]
    UnexpectedFraming(Gen1Framing),
    /// A command-word position contains a K-symbol rather than data.
    #[error("expected command data at symbol {index}, received {symbol:?}")]
    ExpectedData {
        /// Zero-based position in the eight-symbol command.
        index: usize,
        /// The offending decoded/descrambled symbol.
        symbol: Symbol,
    },
    /// A received word's CRC-5 differs from the CRC of its eleven information bits.
    #[error("invalid command CRC-5 in 0x{word:04X}, expected word 0x{expected:04X}")]
    Crc5Mismatch {
        /// Received word including CRC-5.
        word: u16,
        /// Word with the received information and the correct CRC-5.
        expected: u16,
    },
    /// The independently CRC-checked raw command words are not identical.
    #[error("Gen 1 command copies differ: 0x{first:04X} and 0x{second:04X}")]
    MismatchedWords {
        /// First command word, including reserved bits and CRC-5.
        first: u16,
        /// Repeated command word, including reserved bits and CRC-5.
        second: u16,
    },
    /// The class/type/subtype is reserved or unavailable in SuperSpeed operation.
    #[error("undefined Gen 1 command information 0x{0:03X}")]
    ReservedCommand(u16),
    /// The first failed 8b/10b code group; coding state cannot safely continue.
    #[error("Gen 1 link 8b/10b decoding failed: {0}")]
    Codec(#[from] CodecError),
    /// A prior coding failure requires externally re-established receive state.
    #[error("Gen 1 link coding state requires reset after: {0}")]
    CodingStateLost(#[source] CodecError),
}

/// Decodes caller-aligned commands and framing while owning continuing RX coding state.
///
/// Transfer the existing decoder and descrambler (for example from Polling.Idle) rather
/// than assuming a new disparity or LFSR seed. This does not find boundaries, consume
/// packet bodies, or distinguish unframed Idle from framed data. Hand coding state back
/// to the caller for other traffic; every wire symbol must be processed exactly once.
#[derive(Debug)]
pub struct Gen1LinkDecoder {
    decoder: Decoder,
    descrambler: Gen1Scrambler,
    scrambling: Gen1LinkScrambling,
    coding_error: Option<CodecError>,
}

impl Gen1LinkDecoder {
    /// Takes established receive state and an explicit scrambling policy without reseeding.
    #[must_use]
    pub const fn new(
        decoder: Decoder,
        descrambler: Gen1Scrambler,
        scrambling: Gen1LinkScrambling,
    ) -> Self {
        Self {
            decoder,
            descrambler,
            scrambling,
            coding_error: None,
        }
    }

    /// Decodes/descrambles exactly eight code groups and validates the complete command.
    ///
    /// A link-level validation error consumes all eight groups, retaining their actual
    /// disparity and LFSR effects. A coding error consumes only the preceding valid groups,
    /// freezes state and prevents further decoding or handoff until [`Self::reset`].
    ///
    /// # Errors
    /// Returns the errors documented by [`Gen1LinkCommand::decode`], or
    /// [`Gen1LinkError::Codec`] / [`Gen1LinkError::CodingStateLost`] for coding failures.
    /// A wrong length consumes nothing. No invalid command is returned to the caller.
    pub fn decode_command(
        &mut self,
        codewords: &[CodeWord10],
    ) -> Result<Gen1LinkCommand, Gen1LinkError> {
        Gen1LinkCommand::decode(&self.decode_symbols::<8>(codewords)?)
    }

    /// Decodes/descrambles exactly four code groups and recognizes one framing ordered set.
    ///
    /// Even a tolerated substituted symbol applies its actual COM-reset, SKP-pause or
    /// ordinary advancement semantics, not the semantics of the canonical replacement.
    /// All four groups are consumed on a framing-validation error.
    ///
    /// # Errors
    /// Returns [`Gen1LinkError::InvalidLength`] without consuming input for a wrong length,
    /// [`Gen1LinkError::Framing`] for unrecognized framing, or [`Gen1LinkError::Codec`] /
    /// [`Gen1LinkError::CodingStateLost`] with the same state rules as [`Self::decode_command`].
    pub fn decode_framing(
        &mut self,
        codewords: &[CodeWord10],
    ) -> Result<Gen1Framing, Gen1LinkError> {
        Ok(Gen1Framing::decode(&self.decode_symbols::<4>(codewords)?)?)
    }

    /// Returns disparity after the last successfully decoded code group.
    ///
    /// After a coding failure this is diagnostic only, not re-established wire state.
    #[must_use]
    pub const fn running_disparity(&self) -> RunningDisparity {
        self.decoder.running_disparity()
    }

    /// Transfers receive state without resetting it, including after link-validation errors.
    ///
    /// Continue with the same scrambling policy unless explicitly changed by link policy.
    ///
    /// # Errors
    /// Returns [`Gen1LinkError::CodingStateLost`] after any 8b/10b failure.
    pub const fn into_coding_state(self) -> Result<(Decoder, Gen1Scrambler), Gen1LinkError> {
        match self.coding_error {
            Some(error) => Err(Gen1LinkError::CodingStateLost(error)),
            None => Ok((self.decoder, self.descrambler)),
        }
    }

    /// Replaces state/policy after external reacquisition, clearing any latched coding error.
    ///
    /// The caller must establish the correct disparity and LFSR state from wire evidence;
    /// a coding failure cannot be repaired merely by assuming a fresh seed.
    pub const fn reset(
        &mut self,
        decoder: Decoder,
        descrambler: Gen1Scrambler,
        scrambling: Gen1LinkScrambling,
    ) {
        *self = Self::new(decoder, descrambler, scrambling);
    }

    fn decode_symbols<const COUNT: usize>(
        &mut self,
        codewords: &[CodeWord10],
    ) -> Result<[Symbol; COUNT], Gen1LinkError> {
        if let Some(error) = self.coding_error {
            return Err(Gen1LinkError::CodingStateLost(error));
        }
        if codewords.len() != COUNT {
            return Err(Gen1LinkError::InvalidLength {
                received: codewords.len(),
                expected: COUNT,
            });
        }
        let mut symbols = [Symbol::Data(0); COUNT];
        for (output, codeword) in symbols.iter_mut().zip(codewords.iter().copied()) {
            let decoded = match self.decoder.decode(codeword) {
                Ok(symbol) => symbol,
                Err(error) => {
                    self.coding_error = Some(error);
                    return Err(Gen1LinkError::Codec(error));
                }
            };
            *output = self.descrambler.process(decoded, self.scrambling.context());
        }
        Ok(symbols)
    }
}

const fn data_byte(symbol: Symbol, index: usize) -> Result<u8, Gen1LinkError> {
    match symbol {
        Symbol::Data(byte) => Ok(byte),
        Symbol::Control(_) => Err(Gen1LinkError::ExpectedData { index, symbol }),
    }
}

pub(super) fn with_crc5(information: u16) -> u16 {
    let mut remainder = 0x1f_u16;
    for offset in 0..11 {
        let feedback = (remainder >> 4) ^ (information >> offset);
        remainder = (remainder << 1) & 0x1f;
        if feedback & 1 != 0 {
            remainder ^= 0x05;
        }
    }
    // Reversal maps the complemented remainder's MSb to word bit 11, per 7.2.1.1.3.
    information | ((!remainder & 0x1f).reverse_bits())
}

pub(super) fn validate_crc5(word: u16) -> Result<(), Gen1LinkError> {
    let expected = with_crc5(word & INFORMATION_MASK);
    if word == expected {
        Ok(())
    } else {
        Err(Gen1LinkError::Crc5Mismatch { word, expected })
    }
}
