// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded Gen 1x1 Polling.Idle handshake accounting, not an LTSSM.
//!
//! USB 3.2 Revision 1.1, Section 7.5.4.10.2 requires eight consecutive received Idle
//! Symbols and sixteen sent after receiving one Idle Symbol. Section 7.2.3 defines
//! Gen 1 Idle as data byte zero, scrambled by default. Unlike Configuration, the
//! transmit window is not tied to the final qualifying receive run.

use super::{
    CodeWord10, CodecError, Decoder, Gen1Context, Gen1Scrambler, RunningDisparity, Symbol,
};

const RECEIVE_IDLE_SYMBOLS: u8 = 8;
const TRANSMIT_IDLE_SYMBOLS: u8 = 16;

/// Caller-selected scrambling policy for ordinary traffic during this Idle attempt.
///
/// Section 7.5.4.10.1 requires enabling scrambling unless disabled by direction or
/// the received TS2 configuration. Resolving those controls is caller-owned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1IdleScrambling {
    /// Descramble ordinary data using the supplied, continuing LFSR state.
    Enabled,
    /// Bypass data XOR while still applying the existing LFSR advancement rules.
    Disabled,
}

/// Framing information supplied by the caller for one received code group.
///
/// This unit does not parse packets, link commands or residual training sets. The
/// caller must classify every symbol, including data zeroes inside framed traffic;
/// those are not Idle Symbols. This is not a raw-wire framing detector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1IdleContext {
    /// Outside packets, link commands and training; only decoded data zero is Idle.
    Unframed,
    /// Packet or link-command traffic; descramble but never count its data as Idle.
    Framed,
    /// Residual training traffic; bypass data XOR, advance/reset the LFSR as usual.
    Training,
}

/// A receive coding failure, or an attempt to reuse coding state after that failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Gen1IdleError {
    /// The first rejected code group; neither decoder nor LFSR was advanced for it.
    #[error("Gen 1 Idle 8b/10b decoding failed: {0}")]
    Codec(#[from] CodecError),
    /// Coding state must be re-established externally before further decoding or handoff.
    #[error("Gen 1 Idle coding state requires reset after: {0}")]
    CodingStateLost(#[source] CodecError),
}

/// Accounts for the two Gen 1x1 Polling.Idle exit-handshake conditions.
///
/// Transfer the current RX decoder and descrambler on entry; do not seed a fresh
/// LFSR just because Configuration ended (Section 6.3.1.3). Input must have established
/// symbol lock and caller-supplied framing via [`Gen1IdleContext`]. All decoded symbols
/// are returned, including early Header Sequence Number Advertisement traffic, which
/// the caller must process (Section 7.5.4.10.1). This unit does not validate that command.
///
/// Eight consecutive unframed Idle Symbols latch the receive condition. Any other
/// presented symbol, including SKP, breaks an unqualified run. Section 6.4.3.1's SKP
/// exception concerns consecutive TS1/TS2 detection, not Idle Symbols; no such exemption
/// is assumed here. Elasticity-buffer processing remains external; any supplied SKP
/// is decoded normally and does not advance the LFSR. There is no SKP-pair validation.
///
/// Report successful complete local Idle sends with [`Self::idle_transmitted`]. The
/// first received Idle opens that transmit window permanently for this attempt, even
/// if the receive run is later interrupted. Both counts saturate, and qualified receive
/// evidence remains latched because a peer may advance before local transmission ends.
///
/// TX encoding/scrambling, transport completion/error handling, the 2 ms timer, TS2
/// control/port-role policy, reset/recovery and all state transitions remain caller-owned.
/// Completion is historical handshake evidence, not permission to enter U0 or proof of
/// physical/link compliance. This unit does not implement multi-lane operation.
#[derive(Debug)]
pub struct Gen1IdleHandshake {
    decoder: Decoder,
    descrambler: Gen1Scrambler,
    scrambling: Gen1IdleScrambling,
    received_idle: u8,
    transmitted_idle: Option<u8>,
    coding_error: Option<CodecError>,
}

impl Gen1IdleHandshake {
    /// Starts a fresh Idle attempt with explicit, continuing receive coding state.
    ///
    /// The decoder must describe the next code group's disparity, and the descrambler
    /// must have processed all prior symbols, including training and COM. Scrambling
    /// selection is explicit and does not infer or apply the peer's TS2 controls.
    #[must_use]
    pub const fn new(
        decoder: Decoder,
        descrambler: Gen1Scrambler,
        scrambling: Gen1IdleScrambling,
    ) -> Self {
        Self {
            decoder,
            descrambler,
            scrambling,
            received_idle: 0,
            transmitted_idle: None,
            coding_error: None,
        }
    }

    /// Decodes/descrambles one code group, accounts for Idle and returns the symbol.
    ///
    /// Non-idle traffic resets only an unqualified receive run, not transmit credit.
    /// The caller must route returned framed symbols to its packet/command receiver;
    /// in particular, this API does not consume or discard early peer advertisements.
    ///
    /// # Errors
    /// Returns [`Gen1IdleError::Codec`] on a decoding failure. An unqualified receive
    /// run is cleared, but past sends and qualified receive evidence are preserved.
    /// Since the rejected symbol's effect on the LFSR is unknown, subsequent calls
    /// return [`Gen1IdleError::CodingStateLost`] without consuming input until [`Self::reset`]
    /// supplies externally re-established coding state. Error/abort policy is external.
    pub fn receive(
        &mut self,
        codeword: CodeWord10,
        context: Gen1IdleContext,
    ) -> Result<Symbol, Gen1IdleError> {
        if let Some(error) = self.coding_error {
            return Err(Gen1IdleError::CodingStateLost(error));
        }
        let decoded = match self.decoder.decode(codeword) {
            Ok(symbol) => symbol,
            Err(error) => {
                self.interrupt_candidate();
                self.coding_error = Some(error);
                return Err(Gen1IdleError::Codec(error));
            }
        };
        let coding_context = if context == Gen1IdleContext::Training
            || self.scrambling == Gen1IdleScrambling::Disabled
        {
            Gen1Context::Training
        } else {
            Gen1Context::Normal
        };
        let symbol = self.descrambler.process(decoded, coding_context);
        if context == Gen1IdleContext::Unframed && symbol == Symbol::Data(0) {
            if self.received_idle < RECEIVE_IDLE_SYMBOLS {
                self.received_idle += 1;
            }
            self.transmitted_idle.get_or_insert(0);
        } else {
            self.interrupt_candidate();
        }
        Ok(symbol)
    }

    /// Reports exactly one successfully completed local Idle Symbol transmission.
    ///
    /// Call only after sending an entire encoded Idle Symbol with the selected TX
    /// scrambling policy. Encoding, queueing, partial/failed sends, training and SKP
    /// are not completion events. Events before the first received Idle earn no credit.
    /// A symbol begun earlier but completed after that receive does earn credit: event
    /// order is completion order. The count saturates at sixteen, independent of later
    /// receive interruptions. Transport errors must be handled by the caller.
    pub const fn idle_transmitted(&mut self) {
        match &mut self.transmitted_idle {
            Some(count) if *count < TRANSMIT_IDLE_SYMBOLS => *count += 1,
            _ => {}
        }
    }

    /// Returns the current receive run, latched at eight once qualified.
    #[must_use]
    pub const fn received_idle_symbols(&self) -> u8 {
        self.received_idle
    }

    /// Returns credited complete local sends, capped at sixteen.
    #[must_use]
    pub const fn transmitted_idle_symbols(&self) -> u8 {
        match self.transmitted_idle {
            Some(count) => count,
            None => 0,
        }
    }

    /// Reports whether both historical handshake conditions have been satisfied.
    ///
    /// This stays true until reset, even if later receive coding fails. Such errors
    /// still propagate, and the caller must apply error, timer and transition policy.
    #[must_use]
    pub const fn handshake_complete(&self) -> bool {
        self.received_idle == RECEIVE_IDLE_SYMBOLS
            && matches!(self.transmitted_idle, Some(TRANSMIT_IDLE_SYMBOLS))
    }

    /// Returns the disparity after the last successfully decoded symbol.
    ///
    /// After a coding failure this is diagnostic only, not re-established wire state.
    #[must_use]
    pub const fn running_disparity(&self) -> RunningDisparity {
        self.decoder.running_disparity()
    }

    /// Transfers continuing RX coding state to the caller without resetting it.
    ///
    /// No handshake or U0 policy is enforced; this can also hand off an incomplete
    /// attempt. Subsequent traffic must still use the selected scrambling policy.
    ///
    /// # Errors
    /// Returns [`Gen1IdleError::CodingStateLost`] if a coding error made state unknown.
    pub const fn into_coding_state(self) -> Result<(Decoder, Gen1Scrambler), Gen1IdleError> {
        match self.coding_error {
            Some(error) => Err(Gen1IdleError::CodingStateLost(error)),
            None => Ok((self.decoder, self.descrambler)),
        }
    }

    /// Starts a new attempt, discarding all evidence and replacing RX coding state/policy.
    ///
    /// The caller owns reacquisition/re-establishment, TX state and timer restart. A
    /// coding failure cannot be repaired by assuming a new seed without wire evidence.
    pub const fn reset(
        &mut self,
        decoder: Decoder,
        descrambler: Gen1Scrambler,
        scrambling: Gen1IdleScrambling,
    ) {
        *self = Self::new(decoder, descrambler, scrambling);
    }

    const fn interrupt_candidate(&mut self) {
        if self.received_idle < RECEIVE_IDLE_SYMBOLS {
            self.received_idle = 0;
        }
    }
}
