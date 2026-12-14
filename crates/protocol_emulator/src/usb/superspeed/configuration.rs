// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Single-lane Gen 1 Polling.Configuration handshake accounting.
//!
//! USB 3.2 Revision 1.1, Section 7.5.4.9.2 requires eight consecutive identical received
//! TS2 sets and sixteen transmitted TS2 sets after receiving the first of that run.
//! This module models only those two conditions, not an LTSSM or a transport. The caller
//! owns the 12 ms timeout, port-role/control-bit policy, SKP scheduling and Polling.Idle.

use super::ordered_sets::{
    Gen1OrderedSet, Gen1TrainingEvent, Gen1TrainingReceiver, LinkConfiguration, OrderedSetError,
    TRAINING_HANDSHAKE_SETS,
};
use super::{CodeWord10, RunningDisparity};

const CONFIGURATION_TRANSMIT_SETS: u8 = 16;

/// Accounts for the bidirectional Gen 1x1 Polling.Configuration exit handshake.
///
/// Start at the entry to Polling.Configuration, passing the current receive disparity.
/// Feed incoming code groups to [`Self::receive`] and report each successful, complete
/// local TS2 transmission with [`Self::ts2_transmitted`], in completion order. Encoding,
/// queueing, partial transmission and failed transmission are not completion events.
/// The caller must send identical TS2 sets with a legal, role-appropriate configuration;
/// it can encode them using [`Gen1OrderedSet::encode`]. TX coding state stays caller-owned.
///
/// Until eight matching TS2 sets have arrived, a changed configuration or interrupted run
/// discards the previous run's transmit credit. SKP between sets does not interrupt a run.
/// Once eight qualify, their configuration and transmit window are latched until reset:
/// the peer may advance to Idle before the remaining local transmissions complete.
/// Later incoming traffic is still decoded and errors are still returned, but neither
/// retracts that historical evidence. The caller decides whether an error requires reset.
/// [`Self::ready_for_idle`] never authorizes U0 or applies the received control bits.
#[derive(Debug)]
pub struct Gen1ConfigurationHandshake {
    receiver: Gen1TrainingReceiver,
    received_ts2: u8,
    transmitted_ts2: u8,
    configuration: Option<LinkConfiguration>,
}

impl Gen1ConfigurationHandshake {
    /// Starts a fresh Configuration handshake without reusing any Active-state run counts.
    #[must_use]
    pub const fn new(disparity: RunningDisparity) -> Self {
        Self {
            receiver: Gen1TrainingReceiver::new(disparity),
            received_ts2: 0,
            transmitted_ts2: 0,
            configuration: None,
        }
    }

    /// Receives one code group and returns the underlying training receiver's event.
    ///
    /// Partial sets do not count. Reserved bytes/bits are ignored for matching, while the
    /// eighth qualifying set's raw configuration is retained for subsequent policy decisions.
    ///
    /// # Errors
    /// Returns [`OrderedSetError::Codec`] or [`OrderedSetError::InvalidSymbol`]. An error
    /// clears an unqualified run and its transmit credit, but preserves a qualified run.
    pub fn receive(&mut self, codeword: CodeWord10) -> Result<Gen1TrainingEvent, OrderedSetError> {
        let event = match self.receiver.receive(codeword) {
            Ok(received) => received,
            Err(error) => {
                self.interrupt_candidate();
                return Err(error);
            }
        };
        if self.received_ts2 == TRAINING_HANDSHAKE_SETS {
            return Ok(event);
        }
        match event {
            Gen1TrainingEvent::OrderedSet(Gen1OrderedSet::Ts2(configuration)) => {
                let count = self.receiver.consecutive_training_sets();
                if count == 1 {
                    self.transmitted_ts2 = 0;
                }
                self.received_ts2 = count;
                self.configuration = Some(configuration);
            }
            Gen1TrainingEvent::Pending | Gen1TrainingEvent::OrderedSet(Gen1OrderedSet::Skp) => {}
            _ => self.interrupt_candidate(),
        }
        Ok(event)
    }

    /// Reports one successfully completed local TS2 transmission, exactly once.
    ///
    /// Call only after the entire set has been sent, not when it is encoded or queued.
    /// Failed/partial sends and SKP must not be reported here. Events before the first
    /// complete received TS2 earn no credit. Accounting uses completion order: a TS2
    /// whose completion is reported after that first receive earns one credit even if
    /// its transmission began earlier. The count saturates at sixteen.
    pub const fn ts2_transmitted(&mut self) {
        if self.received_ts2 != 0 && self.transmitted_ts2 < CONFIGURATION_TRANSMIT_SETS {
            self.transmitted_ts2 += 1;
        }
    }

    /// Returns the candidate receive count, latched at eight once the run qualifies.
    #[must_use]
    pub const fn received_ts2_sets(&self) -> u8 {
        self.received_ts2
    }

    /// Returns completed TS2 sends credited to the current receive window, capped at sixteen.
    #[must_use]
    pub const fn transmitted_ts2_sets(&self) -> u8 {
        self.transmitted_ts2
    }

    /// Returns the eighth qualifying TS2's raw configuration, or `None` before qualification.
    ///
    /// Use [`LinkConfiguration::effective_bits`] before interpreting received controls.
    /// This does not select a port role, enable loopback, reset the link or change scrambling.
    #[must_use]
    pub const fn peer_configuration(&self) -> Option<LinkConfiguration> {
        if self.received_ts2 == TRAINING_HANDSHAKE_SETS {
            self.configuration
        } else {
            None
        }
    }

    /// Reports whether both Configuration exit-handshake conditions have been met.
    ///
    /// The result stays true until [`Self::reset`]. Timeout and port-role policy remain
    /// external, and the separate Polling.Idle handshake is still required before U0.
    #[must_use]
    pub const fn ready_for_idle(&self) -> bool {
        self.received_ts2 == TRAINING_HANDSHAKE_SETS
            && self.transmitted_ts2 == CONFIGURATION_TRANSMIT_SETS
    }

    /// Returns the receive disparity for the next code group, including after qualification.
    #[must_use]
    pub const fn running_disparity(&self) -> RunningDisparity {
        self.receiver.running_disparity()
    }

    /// Checks end-of-stream; do not call this between ordinary input chunks.
    ///
    /// # Errors
    /// Returns [`OrderedSetError::Truncated`] and drains an unfinished set. An unqualified
    /// run loses its transmit credit; already qualified receive evidence is retained.
    pub const fn finish(&mut self) -> Result<(), OrderedSetError> {
        match self.receiver.finish() {
            Ok(()) => Ok(()),
            Err(error) => {
                self.interrupt_candidate();
                Err(error)
            }
        }
    }

    /// Clears all receive/transmit evidence and establishes the supplied receive disparity.
    ///
    /// Use on a new Configuration entry, timeout/abort or reacquisition of symbol lock.
    /// Reset/re-establishment of the transmitter's coding state remains caller-owned.
    pub const fn reset(&mut self, disparity: RunningDisparity) {
        self.receiver.reset(disparity);
        self.received_ts2 = 0;
        self.transmitted_ts2 = 0;
        self.configuration = None;
    }

    const fn interrupt_candidate(&mut self) {
        if self.received_ts2 < TRAINING_HANDSHAKE_SETS {
            self.received_ts2 = 0;
            self.transmitted_ts2 = 0;
            self.configuration = None;
        }
    }
}
