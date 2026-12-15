// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Gen 1 ordered sets and a single-lane, receive-side Active training handshake detector.
//!
//! Layouts follow USB 3.2 Revision 1.1, Sections 6.4.1.1 and 6.4.3.1, Tables 6-3 through
//! 6-6 and 6-12. The consecutive-set predicate follows Sections 7.5.4.8.2 and 7.5.10.3.2.
//! This is not an LTSSM: PHY lock, polarity correction, timers, TSEQ transmission counts,
//! SKP scheduling, Idle handshakes and multi-lane coordination remain external. The sibling
//! [`crate::usb::superspeed::configuration`] module accounts for the bidirectional
//! Configuration handshake.

use super::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler,
    RunningDisparity, Symbol,
};

const COM: Symbol = Symbol::Control(ControlSymbol::K28_5);
const SKP: Symbol = Symbol::Control(ControlSymbol::K28_1);
const TSEQ_DATA: [u8; 15] = [
    0xff, 0x17, 0xc0, 0x14, 0xb2, 0xe7, 0x02, 0x82, 0x72, 0x6e, 0x28, 0xa6, 0xbe, 0x6d, 0xbf,
];
/// Consecutive receive sets required by the Active and Configuration exit handshakes.
pub(super) const TRAINING_HANDSHAKE_SETS: u8 = 8;
// Table 6-6 reserves bits 1, 6 and 7; reserved fields are ignored on reception.
const LINK_CONFIGURATION_DEFINED_BITS: u8 = 0x3d;

/// Preserves the raw TS1/TS2 link configuration byte, including reserved bits.
///
/// This permits malformed wire traffic to be inspected or generated for fault injection.
/// Normal transmitters must clear reserved bits 1, 6 and 7 and must not assert Reset and
/// Loopback together. Use [`Self::effective_bits`] before acting on received control bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkConfiguration(u8);

impl LinkConfiguration {
    /// Preserves a wire byte without rejecting reserved or conflicting control bits.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Returns the original byte for wire encoding and received-field inspection.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns defined control bits, or zero if Reset and Loopback are both asserted.
    ///
    /// Section 6.4.1.1.2 requires ignoring *all* training control bits for that conflict;
    /// reserved bits are never exposed as effective controls.
    #[must_use]
    pub const fn effective_bits(self) -> u8 {
        if self.0 & 0x05 == 0x05 {
            0
        } else {
            self.0 & LINK_CONFIGURATION_DEFINED_BITS
        }
    }
}

/// A complete supported Gen 1 ordered set, before scrambling and 8b/10b encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1OrderedSet {
    /// The 32-symbol receiver-equalization training sequence.
    Tseq,
    /// Four COM symbols, a reserved data byte, link configuration and ten D10.2 symbols.
    Ts1(LinkConfiguration),
    /// Four COM symbols, a reserved data byte, link configuration and ten D5.2 symbols.
    Ts2(LinkConfiguration),
    /// Two K28.1 symbols used for clock compensation.
    Skp,
}

impl Gen1OrderedSet {
    /// Returns the number of symbols in this ordered set.
    #[must_use]
    pub const fn symbol_count(self) -> usize {
        match self {
            Self::Tseq => 32,
            Self::Ts1(_) | Self::Ts2(_) => 16,
            Self::Skp => 2,
        }
    }

    /// Returns the transmit layout in transmission order, preserving raw control bits.
    ///
    /// TS1/TS2 symbol 4 is always transmitted as zero, even for sets parsed from nonzero bytes.
    #[must_use]
    pub fn symbols(self) -> Vec<Symbol> {
        (0..self.symbol_count())
            .map(|index| self.symbol_at(index))
            .collect()
    }

    /// Advances the supplied Gen 1 scrambler and encoder through a complete ordered set.
    ///
    /// Training data bypasses scrambling, COM resets its seed and SKP does not advance it.
    /// The caller retains both coding states for subsequent ordered sets or ordinary traffic.
    /// This does not schedule SKP insertion or enforce the TSEQ repetition count.
    #[must_use]
    pub fn encode(self, encoder: &mut Encoder, scrambler: &mut Gen1Scrambler) -> Vec<CodeWord10> {
        (0..self.symbol_count())
            .map(|index| {
                let symbol = scrambler.process(self.symbol_at(index), Gen1Context::Training);
                encoder.encode(symbol)
            })
            .collect()
    }

    /// Parses one complete, unscrambled ordered set without accepting trailing symbols.
    ///
    /// TS1/TS2 symbol 4 accepts any data byte and is discarded as a reserved field. Link
    /// configuration is preserved even when reserved or conflicting bits are set.
    ///
    /// # Errors
    /// Returns [`OrderedSetError::InvalidLength`] for a non-exact length, or
    /// [`OrderedSetError::InvalidSymbol`] for a symbol that breaks every supported layout.
    pub fn decode(symbols: &[Symbol]) -> Result<Self, OrderedSetError> {
        if !matches!(symbols.len(), 2 | 16 | 32) {
            return Err(OrderedSetError::InvalidLength(symbols.len()));
        }
        match recognize_prefix(symbols)? {
            Prefix::Complete(ordered_set) => Ok(ordered_set),
            Prefix::Incomplete { .. } => Err(OrderedSetError::InvalidLength(symbols.len())),
        }
    }

    const fn symbol_at(self, index: usize) -> Symbol {
        match self {
            Self::Skp => SKP,
            Self::Tseq => match index {
                0 => COM,
                1..=15 => Symbol::Data(TSEQ_DATA[index - 1]),
                _ => Symbol::Data(0x4a),
            },
            Self::Ts1(configuration) | Self::Ts2(configuration) => match index {
                0..=3 => COM,
                4 => Symbol::Data(0),
                5 => Symbol::Data(configuration.bits()),
                _ => Symbol::Data(match self {
                    Self::Ts1(_) => 0x4a,
                    _ => 0x45,
                }),
            },
        }
    }
}

/// A malformed ordered set or an underlying 8b/10b decoding error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum OrderedSetError {
    /// The input does not contain exactly one supported ordered set.
    #[error("Gen 1 ordered set has invalid length {0}")]
    InvalidLength(usize),
    /// No supported layout accepts this symbol at this offset.
    #[error("invalid Gen 1 ordered-set symbol {symbol:?} at offset {index}")]
    InvalidSymbol {
        /// Zero-based symbol offset within the candidate ordered set.
        index: usize,
        /// The received data or control symbol.
        symbol: Symbol,
    },
    /// The stream ended partway through an ordered set.
    #[error("truncated Gen 1 ordered set: received {received} symbols, expected {expected}")]
    Truncated {
        /// Number of buffered symbols.
        received: usize,
        /// Shortest still-possible complete layout length.
        expected: usize,
    },
    /// The coding primitive rejected a code group; its disparity is not advanced.
    #[error("Gen 1 training 8b/10b decoding failed: {0}")]
    Codec(#[from] CodecError),
}

/// Result of accepting one 8b/10b code group during training.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1TrainingEvent {
    /// A valid ordered-set prefix is buffered; no set has completed yet.
    Pending,
    /// One entire ordered set has been validated.
    OrderedSet(Gen1OrderedSet),
    /// A symbol outside the supported ordered sets; this interrupts consecutive training.
    Other(Symbol),
}

/// Incrementally decodes Gen 1 training traffic with bounded buffering and run detection.
///
/// This receiver starts after symbol lock, using the caller-established disparity. It checks
/// every symbol of each ordered set, including repeated identifiers and the data-symbol type
/// of reserved symbol 4. Its byte value and reserved link-configuration bits are ignored for
/// consecutive-set comparisons. Defined configuration bits are compared even when they conflict.
/// Complete SKP sets preserve a run; any other traffic or error breaks it. Counts saturate at eight.
///
/// No normal-traffic descrambling is performed. A successful receive handshake alone does not
/// establish a usable link or authorize transition to U0.
#[derive(Debug)]
pub struct Gen1TrainingReceiver {
    decoder: Decoder,
    buffer: [Symbol; 32],
    buffered: usize,
    expected: usize,
    last_training: Option<Gen1OrderedSet>,
    consecutive: u8,
}

impl Gen1TrainingReceiver {
    /// Starts a training receiver with the disparity established by symbol lock.
    #[must_use]
    pub const fn new(disparity: RunningDisparity) -> Self {
        Self {
            decoder: Decoder::new(disparity),
            buffer: [Symbol::Data(0); 32],
            buffered: 0,
            expected: 0,
            last_training: None,
            consecutive: 0,
        }
    }

    /// Accepts a code group, preserving partial sets across arbitrary caller chunk boundaries.
    ///
    /// On a malformed layout, the run is cleared. A trailing run of up to four COM symbols,
    /// or a final SKP symbol, is retained as a possible new prefix for resynchronization.
    /// An 8b/10b error clears the prefix/run but leaves coding disparity unchanged; callers
    /// that lose symbol lock must explicitly [`Self::reset`] after reacquiring it.
    ///
    /// # Errors
    /// Returns [`OrderedSetError::Codec`] or [`OrderedSetError::InvalidSymbol`].
    pub fn receive(&mut self, codeword: CodeWord10) -> Result<Gen1TrainingEvent, OrderedSetError> {
        let symbol = match self.decoder.decode(codeword) {
            Ok(decoded) => decoded,
            Err(error) => {
                self.clear_progress();
                return Err(error.into());
            }
        };
        if self.buffered == 0 && symbol != COM && symbol != SKP {
            self.clear_progress();
            return Ok(Gen1TrainingEvent::Other(symbol));
        }

        self.buffer[self.buffered] = symbol;
        self.buffered += 1;
        match recognize_prefix(&self.buffer[..self.buffered]) {
            Ok(Prefix::Incomplete { expected }) => {
                self.expected = expected;
                Ok(Gen1TrainingEvent::Pending)
            }
            Ok(Prefix::Complete(ordered_set)) => {
                self.buffered = 0;
                self.expected = 0;
                self.record(ordered_set);
                Ok(Gen1TrainingEvent::OrderedSet(ordered_set))
            }
            Err(error) => {
                // Keeping the longest comma suffix avoids losing a TS start when an interrupted
                // comma prefix is immediately followed by the next set's four commas.
                let commas = self.buffer[..self.buffered]
                    .iter()
                    .rev()
                    .take_while(|&&buffered_symbol| buffered_symbol == COM)
                    .count()
                    .min(4);
                self.clear_progress();
                if commas != 0 {
                    self.buffer[..commas].fill(COM);
                    self.buffered = commas;
                    self.expected = 16;
                } else if symbol == SKP {
                    self.buffer[0] = SKP;
                    self.buffered = 1;
                    self.expected = 2;
                }
                Err(error)
            }
        }
    }

    /// Checks end-of-stream, rejecting and discarding an unfinished prefix and training run.
    ///
    /// Successful completion preserves the completed handshake for inspection. Do not call this
    /// between ordinary input chunks; partial ordered sets are allowed across such boundaries.
    ///
    /// # Errors
    /// Returns [`OrderedSetError::Truncated`] when an ordered set is incomplete.
    pub const fn finish(&mut self) -> Result<(), OrderedSetError> {
        if self.buffered == 0 {
            return Ok(());
        }
        let error = OrderedSetError::Truncated {
            received: self.buffered,
            expected: self.expected,
        };
        self.clear_progress();
        Err(error)
    }

    /// Discards buffered symbols and handshake history after electrical idle or new symbol lock.
    pub const fn reset(&mut self, disparity: RunningDisparity) {
        self.decoder = Decoder::new(disparity);
        self.clear_progress();
    }

    /// Returns the next expected 8b/10b running disparity.
    #[must_use]
    pub const fn running_disparity(&self) -> RunningDisparity {
        self.decoder.running_disparity()
    }

    /// Returns the current identical TS1/TS2 run length, saturated at eight.
    #[must_use]
    pub const fn consecutive_training_sets(&self) -> u8 {
        self.consecutive
    }

    /// Reports the receive-only Active exit condition: eight identical consecutive TS1 or TS2 sets.
    ///
    /// This is a current-run predicate, not a latched LTSSM transition. An interruption clears it.
    #[must_use]
    pub const fn active_handshake_complete(&self) -> bool {
        self.consecutive == TRAINING_HANDSHAKE_SETS
    }

    const fn clear_progress(&mut self) {
        self.buffered = 0;
        self.expected = 0;
        self.last_training = None;
        self.consecutive = 0;
    }

    fn record(&mut self, ordered_set: Gen1OrderedSet) {
        // Preserve raw configuration in receive events, but not in the comparison key.
        let matching_set = match ordered_set {
            Gen1OrderedSet::Ts1(configuration) => {
                Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(
                    configuration.bits() & LINK_CONFIGURATION_DEFINED_BITS,
                ))
            }
            Gen1OrderedSet::Ts2(configuration) => {
                Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(
                    configuration.bits() & LINK_CONFIGURATION_DEFINED_BITS,
                ))
            }
            _ => ordered_set,
        };
        match matching_set {
            Gen1OrderedSet::Skp => {}
            Gen1OrderedSet::Tseq => {
                self.last_training = None;
                self.consecutive = 0;
            }
            Gen1OrderedSet::Ts1(_) | Gen1OrderedSet::Ts2(_) => {
                self.consecutive = if self.last_training == Some(matching_set) {
                    (self.consecutive + 1).min(TRAINING_HANDSHAKE_SETS)
                } else {
                    1
                };
                self.last_training = Some(matching_set);
            }
        }
    }
}

enum Prefix {
    Incomplete { expected: usize },
    Complete(Gen1OrderedSet),
}

fn recognize_prefix(symbols: &[Symbol]) -> Result<Prefix, OrderedSetError> {
    let layouts = [
        Gen1OrderedSet::Skp,
        Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0)),
        Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0)),
        Gen1OrderedSet::Tseq,
    ];
    let mut candidates = [true; 4];
    for (index, &symbol) in symbols.iter().enumerate() {
        for (candidate, layout) in candidates.iter_mut().zip(layouts) {
            // Tables 6-4/6-5 require data symbols here; symbol 4's reserved byte is ignored.
            let variable_data = matches!(index, 4 | 5)
                && matches!(layout, Gen1OrderedSet::Ts1(_) | Gen1OrderedSet::Ts2(_))
                && matches!(symbol, Symbol::Data(_));
            *candidate &= index < layout.symbol_count()
                && (variable_data || symbol == layout.symbol_at(index));
        }
        if !candidates.contains(&true) {
            return Err(OrderedSetError::InvalidSymbol { index, symbol });
        }
    }
    // Initially all layouts survive; each symbol either preserves a candidate or returns above.
    // Thus if the first three candidates are gone, TSEQ must be the surviving layout.
    let layout = match candidates {
        [true, _, _, _] => layouts[0],
        [false, true, _, _] => layouts[1],
        [false, false, true, _] => layouts[2],
        _ => layouts[3],
    };
    if symbols.len() < layout.symbol_count() {
        return Ok(Prefix::Incomplete {
            expected: layout.symbol_count(),
        });
    }
    let ordered_set = match (layout, symbols.get(5)) {
        (Gen1OrderedSet::Ts1(_), Some(Symbol::Data(bits))) => {
            Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(*bits))
        }
        (Gen1OrderedSet::Ts2(_), Some(Symbol::Data(bits))) => {
            Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(*bits))
        }
        _ => layout,
    };
    Ok(Prefix::Complete(ordered_set))
}
