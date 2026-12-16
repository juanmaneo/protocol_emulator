// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! A bounded downstream-port SuperSpeed Gen 1x1 Polling model, not a complete LTSSM or PHY.
//!
//! USB 3.2 Revision 1.1 Sections 7.5.4.2 and 7.5.4.8–7.5.4.10 specify the
//! handshakes, 12/12/2 ms timers and downstream `cPollingTimeout` behavior modeled
//! here. Entry assumes the omitted Rx.Detect, LFPS, RxEQ and symbol-lock work has
//! already succeeded. SuperSpeedPlus operation and its different timeout exits are
//! not modeled. The caller owns the transmitter, SKP scheduling, framing, early
//! link commands, electrical behavior and all unmodeled states.
//!
//! This model follows the normal Polling path and the explicit disable/warm-reset
//! exits. A peer TS2 requesting Reset or Loopback is handed to external policy;
//! this module does not silently take the U0 path or implement those states.
//! Administrative Disable and Warm Reset directives remain available while that
//! policy is pending. It assumes locally transmitted TS2s do not request Reset or
//! Loopback. A successful U0 transition is handshake evidence, not a claim of full
//! USB compliance.

mod recovery;
pub use recovery::Gen1PollingRecoveryState;

use std::time::Duration;

use super::configuration::Gen1ConfigurationHandshake;
use super::idle::{Gen1IdleContext, Gen1IdleError, Gen1IdleHandshake, Gen1IdleScrambling};
use super::ordered_sets::{
    Gen1TrainingEvent, Gen1TrainingReceiver, LinkConfiguration, OrderedSetError,
};
use super::{
    CodeWord10, CodecError, Decoder, Gen1Context, Gen1Scrambler, RunningDisparity, Symbol,
};

/// Gen 1x1 Polling.Active timeout, measured from entry to that substate.
pub const GEN1_POLLING_ACTIVE_TIMEOUT: Duration = Duration::from_millis(12);
/// Gen 1x1 Polling.Configuration timeout, measured from entry to that substate.
pub const GEN1_POLLING_CONFIGURATION_TIMEOUT: Duration = Duration::from_millis(12);
/// Gen 1x1 Polling.Idle timeout, measured from entry to that substate.
pub const GEN1_POLLING_IDLE_TIMEOUT: Duration = Duration::from_millis(2);

const RESET_OR_LOOPBACK: u8 = 0x05;
const DISABLE_SCRAMBLING: u8 = 0x08;

/// The downstream port's consecutive Polling-to-Rx.Detect timeout count.
///
/// This includes timeouts in Polling substates outside this model. It saturates at
/// two; the next modeled timeout exits to eSS.Inactive and resets the count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1PollingTimeoutCount {
    /// No consecutive Polling-to-Rx.Detect timeouts.
    Zero,
    /// One consecutive timeout.
    One,
    /// Two consecutive timeouts; the next timeout exits to eSS.Inactive.
    Two,
}

/// The modeled state or an exit point whose subsequent behavior is external.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1HostPollingState {
    /// Polling.Active, receiving TS1 or TS2 training sets.
    Active,
    /// Polling.Configuration, exchanging TS2 sets.
    Configuration,
    /// Polling.Idle, processing peer controls and the Idle handshake.
    Idle,
    /// The modeled Idle exit handshake completed; U0 initialization is external.
    U0,
    /// Rx.Detect was reached; receiver detection and subsequent Polling are external.
    RxDetect,
    /// eSS.Inactive was reached; its subsequent behavior is external.
    Inactive,
    /// eSS.Disabled was reached; its subsequent behavior is external.
    Disabled,
}

/// The cause of a transition produced by this bounded model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1PollingTransitionCause {
    /// Eight consecutive matching received TS1 or TS2 sets qualified Active.
    ActiveHandshake,
    /// Both Configuration TS2 handshake conditions were satisfied.
    ConfigurationHandshake,
    /// Both Idle Symbol handshake conditions were satisfied.
    IdleHandshake,
    /// The current Polling substate's timeout expired.
    Timeout,
    /// The downstream port was directed to disable.
    Disable,
    /// The downstream port was directed to issue Warm Reset.
    WarmReset,
}

/// One state change made by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gen1PollingTransition {
    /// State immediately before the transition.
    pub from: Gen1HostPollingState,
    /// State immediately after the transition.
    pub to: Gen1HostPollingState,
    /// The event responsible for the transition.
    pub cause: Gen1PollingTransitionCause,
}

/// Result of presenting a received code group to a timed Polling substate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1PollingInput<T> {
    /// The code group was consumed. A transition may have followed its processing.
    Received {
        /// The training event or decoded/descrambled Idle-phase symbol.
        value: T,
        /// The handshake transition, if this input completed one.
        transition: Option<Gen1PollingTransition>,
    },
    /// The deadline expired first; the supplied code group was not consumed.
    TimedOut(Gen1PollingTransition),
}

/// Downstream directives supported in the modeled Polling substates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1PollingDirective {
    /// Exit to eSS.Disabled.
    Disable,
    /// Exit to Rx.Detect and leave Warm Reset signaling to the caller.
    WarmReset,
}

/// Identifies an operation rejected in the current state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gen1PollingOperation {
    /// Receive a training code group.
    ReceiveTraining,
    /// Report a complete TS2 transmission.
    Ts2Transmitted,
    /// Receive an Idle-phase code group.
    ReceiveIdle,
    /// Report a complete Idle Symbol transmission.
    IdleTransmitted,
    /// Apply a downstream directive.
    Direct,
    /// Resume Active after externally completing the omitted states.
    ResumeActive,
    /// Transfer the Idle-phase receive coding state.
    TakeCodingState,
    /// Replace failed receive coding after caller-established reacquisition.
    RecoverReceiveCoding,
}

/// Invalid model use, a wire coding/layout error, or an external-policy handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Gen1HostPollingError {
    /// The operation is not defined in the current modeled state.
    #[error("cannot perform {operation:?} in {state:?}")]
    InvalidState {
        /// The attempted operation.
        operation: Gen1PollingOperation,
        /// The state in which it was attempted.
        state: Gen1HostPollingState,
    },
    /// An event timestamp preceded the last accepted timestamp.
    #[error("Polling time moved backwards from {previous:?} to {received:?}")]
    NonMonotonicTime {
        /// Last accepted timestamp in the caller's clock domain.
        previous: Duration,
        /// Rejected timestamp.
        received: Duration,
    },
    /// A training code group or ordered set was invalid.
    #[error("Polling training failed: {0}")]
    Training(#[from] OrderedSetError),
    /// An Idle-phase code group could not be decoded.
    #[error("Polling Idle receive failed: {0}")]
    Idle(#[from] Gen1IdleError),
    /// A prior 8b/10b error made the continuing RX coding state unknown.
    #[error("Polling RX coding state requires external reacquisition after: {0}")]
    CodingStateLost(#[source] CodecError),
    /// Reacquisition was requested without a preceding receive coding failure.
    #[error("Polling receive coding has not failed")]
    ReceiveCodingNotLost,
    /// The peer's effective TS2 controls need policy not implemented here.
    ///
    /// Idle traffic and timer service defer to that policy, but administrative
    /// directives remain available through [`Gen1HostPolling::direct`].
    #[error("peer TS2 controls require external Polling.Idle policy: {configuration:?}")]
    ExternalControlRequired {
        /// The raw eighth qualifying TS2 configuration, including reserved bits.
        configuration: LinkConfiguration,
    },
}

#[derive(Debug)]
struct TrainingCoding {
    decoder: Decoder,
    descrambler: Gen1Scrambler,
}

impl TrainingCoding {
    fn receive(&mut self, codeword: CodeWord10) -> Result<(), OrderedSetError> {
        let symbol = self.decoder.decode(codeword)?;
        self.descrambler.process(symbol, Gen1Context::Training);
        Ok(())
    }
}

#[derive(Debug)]
enum Phase {
    Active {
        receiver: Gen1TrainingReceiver,
        coding: TrainingCoding,
    },
    Configuration {
        handshake: Gen1ConfigurationHandshake,
        coding: TrainingCoding,
    },
    Idle {
        handshake: Gen1IdleHandshake,
        scrambling: Gen1IdleScrambling,
        peer: LinkConfiguration,
    },
    U0 {
        handshake: Gen1IdleHandshake,
        scrambling: Gen1IdleScrambling,
        peer: LinkConfiguration,
    },
    RxDetect,
    Inactive,
    Disabled,
}

impl Phase {
    const fn state(&self) -> Gen1HostPollingState {
        match self {
            Self::Active { .. } => Gen1HostPollingState::Active,
            Self::Configuration { .. } => Gen1HostPollingState::Configuration,
            Self::Idle { .. } => Gen1HostPollingState::Idle,
            Self::U0 { .. } => Gen1HostPollingState::U0,
            Self::RxDetect => Gen1HostPollingState::RxDetect,
            Self::Inactive => Gen1HostPollingState::Inactive,
            Self::Disabled => Gen1HostPollingState::Disabled,
        }
    }
}

/// Drives the normal downstream SuperSpeed Gen 1x1 Active, Configuration and Idle handshakes.
///
/// Every timestamp is a monotonic [`Duration`] in one caller-chosen clock domain.
/// A deadline wins over an input or directive at exactly the same timestamp: that
/// input is not consumed or credited. Call [`Self::advance_time`] even when no
/// traffic arrives. This deterministic boundary convention is a model choice,
/// not a claim about simultaneous physical events.
///
/// During Active the caller sends identical TS1 sets; during Configuration it sends
/// identical, role-appropriate TS2 sets without Reset or Loopback. Report each
/// *completed* TS2 or Idle transmission exactly once, not when queued or encoded.
/// Partial/failed transmissions, transmit coding, SKP insertion and physical
/// transport failures remain caller-owned. Receive events and completions must be
/// supplied in their actual completion order.
///
/// During Idle the caller classifies framing for every code group and routes all
/// returned framed symbols to its link-command/packet parser. In particular, an
/// early Header Sequence Number Advertisement must not be discarded. The model
/// preserves the decoder and descrambler across substates and can hand them off at
/// Idle or U0, but it does not itself parse advertisements or initialize U0 credits.
#[derive(Debug)]
pub struct Gen1HostPolling {
    phase: Phase,
    entered_at: Duration,
    last_time: Duration,
    timeouts: Gen1PollingTimeoutCount,
    local_scrambling: Gen1IdleScrambling,
    coding_error: Option<CodecError>,
}

impl Gen1HostPolling {
    /// Enters Polling.Active after external RxEQ and symbol-lock establishment.
    ///
    /// `decoder` and `descrambler` must describe the next received symbol after
    /// all previous traffic, including TSEQ and COM. `timeouts` must include any
    /// preceding Polling timeouts in omitted substates. `local_scrambling` is the
    /// local directive: `Enabled` means no local disable request, while `Disabled`
    /// requires the caller to advertise the corresponding TS2 control. A peer's
    /// effective Disable Scrambling control also selects disabled Idle scrambling.
    #[must_use]
    pub const fn new(
        now: Duration,
        timeouts: Gen1PollingTimeoutCount,
        decoder: Decoder,
        descrambler: Gen1Scrambler,
        local_scrambling: Gen1IdleScrambling,
    ) -> Self {
        let receiver = Gen1TrainingReceiver::new(decoder.running_disparity());
        Self {
            phase: Phase::Active {
                receiver,
                coding: TrainingCoding {
                    decoder,
                    descrambler,
                },
            },
            entered_at: now,
            last_time: now,
            timeouts,
            local_scrambling,
            coding_error: None,
        }
    }

    /// Returns the current modeled state or external exit point.
    #[must_use]
    pub const fn state(&self) -> Gen1HostPollingState {
        self.phase.state()
    }

    /// Returns the current downstream consecutive Polling timeout count.
    #[must_use]
    pub const fn timeout_count(&self) -> Gen1PollingTimeoutCount {
        self.timeouts
    }

    /// Returns the raw qualifying peer TS2 configuration in Idle or U0.
    #[must_use]
    pub const fn peer_configuration(&self) -> Option<LinkConfiguration> {
        match &self.phase {
            Phase::Idle { peer, .. } | Phase::U0 { peer, .. } => Some(*peer),
            _ => None,
        }
    }

    /// Returns the selected Idle/U0 scrambling policy, once Configuration has ended.
    #[must_use]
    pub const fn idle_scrambling(&self) -> Option<Gen1IdleScrambling> {
        match &self.phase {
            Phase::Idle { scrambling, .. } | Phase::U0 { scrambling, .. } => Some(*scrambling),
            _ => None,
        }
    }

    /// Returns the last successfully decoded disparity while receive coding is retained.
    ///
    /// After an 8b/10b failure this value is diagnostic only; it does not establish
    /// the missing symbol's effect on disparity or the scrambler.
    #[must_use]
    pub const fn running_disparity(&self) -> Option<RunningDisparity> {
        match &self.phase {
            Phase::Active { coding, .. } | Phase::Configuration { coding, .. } => {
                Some(coding.decoder.running_disparity())
            }
            Phase::Idle { handshake, .. } | Phase::U0 { handshake, .. } => {
                Some(handshake.running_disparity())
            }
            _ => None,
        }
    }

    /// Services the current substate timer, including when there is no received traffic.
    ///
    /// A first or second timeout exits to Rx.Detect and increments the count; a
    /// third exits to eSS.Inactive and clears it. Terminal exit points have no
    /// timer in this model. The clock is not advanced on an error.
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::NonMonotonicTime`] for a backwards timestamp,
    /// or [`Gen1HostPollingError::ExternalControlRequired`] when peer Reset or
    /// Loopback controls require handing Polling.Idle to external policy.
    pub fn advance_time(
        &mut self,
        now: Duration,
    ) -> Result<Option<Gen1PollingTransition>, Gen1HostPollingError> {
        self.check_time(now)?;
        self.check_idle_controls()?;
        Ok(self.update_time(now))
    }

    /// Receives one code group during Active or Configuration.
    ///
    /// The event is the existing training receiver's event; any unexpected normal
    /// traffic is returned as decoded, not descrambled, training-context data. A
    /// timeout leaves the supplied group unconsumed. A malformed ordered set is
    /// returned as an error after consuming its valid code group; callers decide
    /// whether to continue or abort. A coding failure prevents further handshake
    /// progress until external reacquisition, supplied through
    /// [`Self::resume_after_receive_reacquisition`].
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::InvalidState`],
    /// [`Gen1HostPollingError::NonMonotonicTime`],
    /// [`Gen1HostPollingError::Training`] or
    /// [`Gen1HostPollingError::CodingStateLost`].
    pub fn receive_training(
        &mut self,
        now: Duration,
        codeword: CodeWord10,
    ) -> Result<Gen1PollingInput<Gen1TrainingEvent>, Gen1HostPollingError> {
        // Wrong-state calls reach the dispatch error without checking or advancing time.
        // On a valid state, update_time either preserves the phase or returns a timeout here.
        if matches!(
            self.phase,
            Phase::Active { .. } | Phase::Configuration { .. }
        ) {
            self.check_time(now)?;
            if let Some(transition) = self.update_time(now) {
                return Ok(Gen1PollingInput::TimedOut(transition));
            }
            self.check_coding()?;
        }
        let result = match &mut self.phase {
            Phase::Active { receiver, coding } => coding
                .receive(codeword)
                .and_then(|()| receiver.receive(codeword)),
            Phase::Configuration { handshake, coding } => coding
                .receive(codeword)
                .and_then(|()| handshake.receive(codeword)),
            _ => return Err(self.invalid_state(Gen1PollingOperation::ReceiveTraining)),
        };
        if let Err(OrderedSetError::Codec(error)) = result {
            self.coding_error = Some(error);
        }
        let value = result?;
        let transition = self.advance_handshake(now);
        Ok(Gen1PollingInput::Received { value, transition })
    }

    /// Reports one complete local TS2 transmission during Configuration.
    ///
    /// A timeout result means the completion was not credited. The transmitted
    /// set and its coding/transport must satisfy the type-level contract above.
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::InvalidState`],
    /// [`Gen1HostPollingError::NonMonotonicTime`] or
    /// [`Gen1HostPollingError::CodingStateLost`].
    pub fn ts2_transmitted(
        &mut self,
        now: Duration,
    ) -> Result<Option<Gen1PollingTransition>, Gen1HostPollingError> {
        if matches!(self.phase, Phase::Configuration { .. }) {
            self.check_time(now)?;
            if let Some(transition) = self.update_time(now) {
                return Ok(Some(transition));
            }
            self.check_coding()?;
        }
        match &mut self.phase {
            Phase::Configuration { handshake, .. } => handshake.ts2_transmitted(),
            _ => return Err(self.invalid_state(Gen1PollingOperation::Ts2Transmitted)),
        }
        Ok(self.advance_handshake(now))
    }

    /// Receives one code group during Polling.Idle.
    ///
    /// The caller must supply framing context and process every returned symbol,
    /// including early link commands. A timeout leaves the group unconsumed. Peer
    /// Reset or Loopback controls require external policy instead of this path.
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::InvalidState`],
    /// [`Gen1HostPollingError::NonMonotonicTime`],
    /// [`Gen1HostPollingError::ExternalControlRequired`],
    /// [`Gen1HostPollingError::Idle`] or
    /// [`Gen1HostPollingError::CodingStateLost`].
    pub fn receive_idle(
        &mut self,
        now: Duration,
        codeword: CodeWord10,
        context: Gen1IdleContext,
    ) -> Result<Gen1PollingInput<Symbol>, Gen1HostPollingError> {
        if matches!(self.phase, Phase::Idle { .. }) {
            self.check_time(now)?;
            self.check_idle_controls()?;
            if let Some(transition) = self.update_time(now) {
                return Ok(Gen1PollingInput::TimedOut(transition));
            }
            self.check_coding()?;
        }
        let result = match &mut self.phase {
            Phase::Idle { handshake, .. } => handshake.receive(codeword, context),
            _ => return Err(self.invalid_state(Gen1PollingOperation::ReceiveIdle)),
        };
        if let Err(Gen1IdleError::Codec(error) | Gen1IdleError::CodingStateLost(error)) = result {
            self.coding_error = Some(error);
        }
        let value = result?;
        let transition = self.advance_handshake(now);
        Ok(Gen1PollingInput::Received { value, transition })
    }

    /// Reports one complete local Idle Symbol transmission during Polling.Idle.
    ///
    /// A timeout result means the completion was not credited. Do not report
    /// encoded, queued, failed or partial sends as completed transmissions.
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::InvalidState`],
    /// [`Gen1HostPollingError::NonMonotonicTime`],
    /// [`Gen1HostPollingError::ExternalControlRequired`] or
    /// [`Gen1HostPollingError::CodingStateLost`].
    pub fn idle_transmitted(
        &mut self,
        now: Duration,
    ) -> Result<Option<Gen1PollingTransition>, Gen1HostPollingError> {
        if matches!(self.phase, Phase::Idle { .. }) {
            self.check_time(now)?;
            self.check_idle_controls()?;
            if let Some(transition) = self.update_time(now) {
                return Ok(Some(transition));
            }
            self.check_coding()?;
        }
        match &mut self.phase {
            Phase::Idle { handshake, .. } => handshake.idle_transmitted(),
            _ => return Err(self.invalid_state(Gen1PollingOperation::IdleTransmitted)),
        }
        Ok(self.advance_handshake(now))
    }

    /// Applies a downstream Disable or Warm Reset directive during modeled Polling.
    ///
    /// Both exits reset the timeout count. Directives remain available after peer
    /// Reset/Loopback controls require external policy or a receive coding error
    /// prevents handshake progress. They do not require either condition to be resolved.
    ///
    /// A deadline at or before the directive wins instead, including while peer
    /// control policy is pending. This is the same deterministic model convention
    /// used for normal Polling, not a normative priority among simultaneous USB
    /// events. Electrical Warm Reset signaling and destination-state behavior are
    /// not implemented here.
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::InvalidState`] outside Active, Configuration
    /// and Idle, or [`Gen1HostPollingError::NonMonotonicTime`] for a backwards timestamp.
    pub fn direct(
        &mut self,
        now: Duration,
        directive: Gen1PollingDirective,
    ) -> Result<Gen1PollingTransition, Gen1HostPollingError> {
        self.require_state(
            Gen1PollingOperation::Direct,
            matches!(
                self.phase,
                Phase::Active { .. } | Phase::Configuration { .. } | Phase::Idle { .. }
            ),
        )?;
        self.check_time(now)?;
        if let Some(transition) = self.update_time(now) {
            return Ok(transition);
        }
        let from = self.state();
        let (phase, cause) = match directive {
            Gen1PollingDirective::Disable => (Phase::Disabled, Gen1PollingTransitionCause::Disable),
            Gen1PollingDirective::WarmReset => {
                (Phase::RxDetect, Gen1PollingTransitionCause::WarmReset)
            }
        };
        let to = phase.state();
        self.phase = phase;
        self.timeouts = Gen1PollingTimeoutCount::Zero;
        Ok(Gen1PollingTransition { from, to, cause })
    }

    /// Resumes Active after the caller completes the omitted states following Rx.Detect.
    ///
    /// This is a handoff across external Rx.Detect, LFPS, RxEQ and symbol lock,
    /// not a direct LTSSM transition. It preserves the timeout count. If an omitted
    /// substate or far-end termination removal changed that count, construct a new
    /// model with the actual count instead. Supply newly established receive coding
    /// state; none is assumed.
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::InvalidState`] unless at Rx.Detect, or
    /// [`Gen1HostPollingError::NonMonotonicTime`] for a backwards timestamp.
    pub fn resume_active_after_external_polling(
        &mut self,
        now: Duration,
        decoder: Decoder,
        descrambler: Gen1Scrambler,
    ) -> Result<(), Gen1HostPollingError> {
        self.require_state(
            Gen1PollingOperation::ResumeActive,
            matches!(self.phase, Phase::RxDetect),
        )?;
        self.check_time(now)?;
        let receiver = Gen1TrainingReceiver::new(decoder.running_disparity());
        self.phase = Phase::Active {
            receiver,
            coding: TrainingCoding {
                decoder,
                descrambler,
            },
        };
        self.entered_at = now;
        self.last_time = now;
        self.coding_error = None;
        Ok(())
    }

    /// Transfers continuing RX coding state and the selected policy to the caller.
    ///
    /// This consumes the model and is permitted in Idle as well as U0, so external
    /// control policy can take over without losing the LFSR. Calling it in Idle
    /// does not assert that the Idle handshake or U0 transition has completed.
    ///
    /// # Errors
    /// Returns [`Gen1HostPollingError::InvalidState`] outside Idle/U0,
    /// [`Gen1HostPollingError::CodingStateLost`] after an 8b/10b error.
    pub fn into_coding_state(
        self,
    ) -> Result<(Decoder, Gen1Scrambler, Gen1IdleScrambling), Gen1HostPollingError> {
        let state = self.state();
        match self.phase {
            Phase::Idle {
                handshake,
                scrambling,
                ..
            }
            | Phase::U0 {
                handshake,
                scrambling,
                ..
            } => {
                // Idle receives mirror every coding failure into both error latches, and U0
                // retains that handshake unchanged. Let its handoff perform the single check.
                let (decoder, descrambler) =
                    handshake.into_coding_state().map_err(|error| match error {
                        Gen1IdleError::Codec(cause) | Gen1IdleError::CodingStateLost(cause) => {
                            Gen1HostPollingError::CodingStateLost(cause)
                        }
                    })?;
                Ok((decoder, descrambler, scrambling))
            }
            _ => Err(Gen1HostPollingError::InvalidState {
                operation: Gen1PollingOperation::TakeCodingState,
                state,
            }),
        }
    }

    const fn require_state(
        &self,
        operation: Gen1PollingOperation,
        valid: bool,
    ) -> Result<(), Gen1HostPollingError> {
        if valid {
            Ok(())
        } else {
            Err(self.invalid_state(operation))
        }
    }

    const fn invalid_state(&self, operation: Gen1PollingOperation) -> Gen1HostPollingError {
        Gen1HostPollingError::InvalidState {
            operation,
            state: self.state(),
        }
    }

    fn check_time(&self, now: Duration) -> Result<(), Gen1HostPollingError> {
        if now < self.last_time {
            Err(Gen1HostPollingError::NonMonotonicTime {
                previous: self.last_time,
                received: now,
            })
        } else {
            Ok(())
        }
    }

    const fn check_coding(&self) -> Result<(), Gen1HostPollingError> {
        match self.coding_error {
            Some(error) => Err(Gen1HostPollingError::CodingStateLost(error)),
            None => Ok(()),
        }
    }

    const fn check_idle_controls(&self) -> Result<(), Gen1HostPollingError> {
        match &self.phase {
            Phase::Idle { peer, .. } if peer.effective_bits() & RESET_OR_LOOPBACK != 0 => {
                Err(Gen1HostPollingError::ExternalControlRequired {
                    configuration: *peer,
                })
            }
            _ => Ok(()),
        }
    }

    fn update_time(&mut self, now: Duration) -> Option<Gen1PollingTransition> {
        self.last_time = now;
        let timeout = match self.phase {
            Phase::Active { .. } => GEN1_POLLING_ACTIVE_TIMEOUT,
            Phase::Configuration { .. } => GEN1_POLLING_CONFIGURATION_TIMEOUT,
            Phase::Idle { .. } => GEN1_POLLING_IDLE_TIMEOUT,
            _ => return None,
        };
        if now.saturating_sub(self.entered_at) < timeout {
            return None;
        }
        let from = self.state();
        match self.timeouts {
            Gen1PollingTimeoutCount::Zero => {
                self.timeouts = Gen1PollingTimeoutCount::One;
                self.phase = Phase::RxDetect;
            }
            Gen1PollingTimeoutCount::One => {
                self.timeouts = Gen1PollingTimeoutCount::Two;
                self.phase = Phase::RxDetect;
            }
            Gen1PollingTimeoutCount::Two => {
                self.timeouts = Gen1PollingTimeoutCount::Zero;
                self.phase = Phase::Inactive;
            }
        }
        Some(Gen1PollingTransition {
            from,
            to: self.state(),
            cause: Gen1PollingTransitionCause::Timeout,
        })
    }

    fn advance_handshake(&mut self, now: Duration) -> Option<Gen1PollingTransition> {
        // The temporary value is never exposed; moving the old phase preserves RX coding state.
        let previous = std::mem::replace(&mut self.phase, Phase::RxDetect);
        let (phase, transition) = match previous {
            Phase::Active { receiver, coding } if receiver.active_handshake_complete() => {
                let handshake = Gen1ConfigurationHandshake::new(coding.decoder.running_disparity());
                (
                    Phase::Configuration { handshake, coding },
                    Some(Gen1PollingTransition {
                        from: Gen1HostPollingState::Active,
                        to: Gen1HostPollingState::Configuration,
                        cause: Gen1PollingTransitionCause::ActiveHandshake,
                    }),
                )
            }
            Phase::Configuration { handshake, coding } => {
                match (handshake.ready_for_idle(), handshake.peer_configuration()) {
                    (true, Some(peer)) => {
                        let scrambling = if self.local_scrambling == Gen1IdleScrambling::Disabled
                            || peer.effective_bits() & DISABLE_SCRAMBLING != 0
                        {
                            Gen1IdleScrambling::Disabled
                        } else {
                            Gen1IdleScrambling::Enabled
                        };
                        let idle =
                            Gen1IdleHandshake::new(coding.decoder, coding.descrambler, scrambling);
                        (
                            Phase::Idle {
                                handshake: idle,
                                scrambling,
                                peer,
                            },
                            Some(Gen1PollingTransition {
                                from: Gen1HostPollingState::Configuration,
                                to: Gen1HostPollingState::Idle,
                                cause: Gen1PollingTransitionCause::ConfigurationHandshake,
                            }),
                        )
                    }
                    _ => (Phase::Configuration { handshake, coding }, None),
                }
            }
            Phase::Idle {
                handshake,
                scrambling,
                peer,
            } if handshake.handshake_complete() => {
                self.timeouts = Gen1PollingTimeoutCount::Zero;
                (
                    Phase::U0 {
                        handshake,
                        scrambling,
                        peer,
                    },
                    Some(Gen1PollingTransition {
                        from: Gen1HostPollingState::Idle,
                        to: Gen1HostPollingState::U0,
                        cause: Gen1PollingTransitionCause::IdleHandshake,
                    }),
                )
            }
            other => (other, None),
        };
        self.phase = phase;
        if transition.is_some() {
            self.entered_at = now;
        }
        transition
    }
}
