// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Host recovery after external RX coding reacquisition, not USB Recovery.* LTSSM states.

use super::*;

/// Receive coding health, independent of the current Polling substate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1PollingRecoveryState {
    /// No coding error is latched; terminal exits still require their external entry procedure.
    Ready,
    /// Handshake progress is blocked until externally established RX state is supplied.
    AwaitingReceiveCoding(CodecError),
}

impl Gen1HostPolling {
    /// Returns the latched receive coding condition, without claiming PHY lock.
    #[must_use]
    pub const fn recovery_state(&self) -> Gen1PollingRecoveryState {
        match self.coding_error {
            Some(error) => Gen1PollingRecoveryState::AwaitingReceiveCoding(error),
            None => Gen1PollingRecoveryState::Ready,
        }
    }

    /// Continues the current attempt with externally reacquired receive coding.
    ///
    /// The caller must establish symbol alignment, disparity and descrambler state through
    /// actual observed traffic. This does not perform PHY recovery or enter Recovery.Active.
    /// It conservatively discards *all* RX/TX handshake evidence in the current substate:
    /// traffic missed during loss cannot authorize an exit. Idle retains negotiated controls
    /// and scrambling policy. The original substate deadline and timeout count are preserved;
    /// an expired deadline wins without installing the supplied coding state.
    ///
    /// # Errors
    /// Returns `InvalidState` outside Active/Configuration/Idle, `NonMonotonicTime` for a
    /// backwards timestamp, or `ReceiveCodingNotLost` if no coding fault is pending.
    /// Errors leave the model unchanged. External Reset/Loopback policy is not cleared.
    pub fn resume_after_receive_reacquisition(
        &mut self,
        now: Duration,
        decoder: Decoder,
        descrambler: Gen1Scrambler,
    ) -> Result<Option<Gen1PollingTransition>, Gen1HostPollingError> {
        let phase = match &self.phase {
            Phase::Active { .. } => Phase::Active {
                receiver: Gen1TrainingReceiver::new(decoder.running_disparity()),
                coding: TrainingCoding {
                    decoder,
                    descrambler,
                },
            },
            Phase::Configuration { .. } => Phase::Configuration {
                handshake: Gen1ConfigurationHandshake::new(decoder.running_disparity()),
                coding: TrainingCoding {
                    decoder,
                    descrambler,
                },
            },
            Phase::Idle {
                scrambling, peer, ..
            } => Phase::Idle {
                handshake: Gen1IdleHandshake::new(decoder, descrambler, *scrambling),
                scrambling: *scrambling,
                peer: *peer,
            },
            _ => return Err(self.invalid_state(Gen1PollingOperation::RecoverReceiveCoding)),
        };
        self.check_time(now)?;
        if self.coding_error.is_none() {
            return Err(Gen1HostPollingError::ReceiveCodingNotLost);
        }
        if let Some(transition) = self.update_time(now) {
            return Ok(Some(transition));
        }
        self.phase = phase;
        self.coding_error = None;
        Ok(None)
    }
}
