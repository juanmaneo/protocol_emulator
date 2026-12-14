// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Gen 1x1 packet and link-command framing ordered sets, not a stream synchronizer.
//!
//! USB 3.2 Revision 1.1, Table 6-2 and Sections 7.2.1, 7.2.2.1, 7.3.4.1 and 7.3.5
//! define these layouts. Recognition accepts exactly four symbol periods and tolerates
//! one substituted symbol as required by Tables 7-9 and 7-10. Packet contents, framing
//! placement, SKP scheduling and recovery policy remain caller-owned.

use super::{CodeWord10, ControlSymbol, Encoder, Gen1Context, Gen1Scrambler, Symbol};

/// A four-symbol Gen 1 framing ordered set, before scrambling and 8b/10b coding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1Framing {
    /// HPSTART: three SHP (K27.7) symbols followed by EPF (K23.7).
    HeaderPacketStart,
    /// DPPSTART: three SDP (K28.2) symbols followed by EPF.
    DataPacketStart,
    /// DPPEND: three END (K29.7) symbols followed by EPF.
    DataPacketEnd,
    /// DPPABORT: three EDB (K28.3) symbols followed by EPF.
    DataPacketAbort,
    /// LCSTART: three SLC (K30.7) symbols followed by EPF.
    LinkCommandStart,
}

impl Gen1Framing {
    /// Returns the canonical layout in transmission order.
    #[must_use]
    pub const fn symbols(self) -> [Symbol; 4] {
        let start = Symbol::Control(match self {
            Self::HeaderPacketStart => ControlSymbol::K27_7,
            Self::DataPacketStart => ControlSymbol::K28_2,
            Self::DataPacketEnd => ControlSymbol::K29_7,
            Self::DataPacketAbort => ControlSymbol::K28_3,
            Self::LinkCommandStart => ControlSymbol::K30_7,
        });
        [start, start, start, Symbol::Control(ControlSymbol::K23_7)]
    }

    /// Encodes the canonical layout using continuing transmitter coding state.
    ///
    /// These K-symbols bypass data XOR but each advances the LFSR by eight shifts;
    /// none resets the LFSR or running disparity. No SKP symbols are inserted.
    #[must_use]
    pub fn encode(self, encoder: &mut Encoder, scrambler: &mut Gen1Scrambler) -> [CodeWord10; 4] {
        self.symbols()
            .map(|symbol| encoder.encode(scrambler.process(symbol, Gen1Context::Normal)))
    }

    /// Recognizes one aligned, decoded/descrambled framing ordered set.
    ///
    /// Exactly one arbitrary substitution, including another framing K-symbol, is
    /// tolerated. The five canonical layouts differ at three positions, so a match
    /// within one substitution is unique. This does not scan for a frame boundary.
    ///
    /// # Errors
    /// Returns [`Gen1FramingError::InvalidLength`] unless there are exactly four symbols,
    /// or [`Gen1FramingError::InvalidSymbols`] if no layout matches at least three positions.
    pub fn decode(symbols: &[Symbol]) -> Result<Self, Gen1FramingError> {
        let [first, second, third, last] = symbols else {
            return Err(Gen1FramingError::InvalidLength(symbols.len()));
        };
        let received = [*first, *second, *third, *last];
        [
            Self::HeaderPacketStart,
            Self::DataPacketStart,
            Self::DataPacketEnd,
            Self::DataPacketAbort,
            Self::LinkCommandStart,
        ]
        .into_iter()
        .find(|candidate| {
            candidate
                .symbols()
                .iter()
                .zip(received.iter())
                .filter(|(expected, actual)| expected != actual)
                .count()
                <= 1
        })
        .ok_or(Gen1FramingError::InvalidSymbols(received))
    }
}

/// An invalid bounded Gen 1 framing input, without any implied recovery action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Gen1FramingError {
    /// Framing must occupy exactly four consecutive symbol periods.
    #[error("Gen 1 framing requires four symbols, received {0}")]
    InvalidLength(usize),
    /// No supported framing layout matches at least three of the four positions.
    #[error("unrecognized Gen 1 framing symbols: {0:?}")]
    InvalidSymbols([Symbol; 4]),
}
