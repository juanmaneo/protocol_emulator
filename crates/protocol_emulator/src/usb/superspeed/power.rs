// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Downstream Gen1x1 power-state policy, USB 3.2 Rev 1.1 §§7.2.4.2, 7.5.7–7.5.9.
//! Commands start timers only at connector completion. LFPS generation/detection,
//! receiver detection and Recovery training are explicit PHY work, not simulated
//! electrical success. [`super::port::Gen1Port`] integrates this policy with link queues.

use super::link_commands::Gen1LinkCommand;
use std::time::Duration;

/// A negotiated low-power link state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowPowerState {
    /// Shallow sleep, with 3us local minimum residency and downstream Ping supervision.
    U1,
    /// Deeper sleep, with periodic receiver detection.
    U2,
    /// Downstream-initiated suspend, with periodic receiver detection.
    U3,
}

/// Higher-layer decision for peer U1/U2 entry (§7.2.4.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryPolicy {
    /// Reject peer requests even when the link is quiescent.
    Reject,
    /// Accept only when all link queues, acknowledgements and credits are quiescent.
    Allow,
    /// Set Link Function's Force Link PM Accept overrides those conditions.
    ForceAccept,
}

/// Observable software LTSSM boundary. Negotiating states still use U0 signaling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PowerState {
    /// Ordinary packet operation.
    U0,
    /// A local request is being sent or awaiting LAU/LXU/LPMA transmission.
    Requesting(LowPowerState),
    /// A peer request was accepted; LAU is pending or LPMA is awaited.
    Accepting(LowPowerState),
    /// The PHY must maintain the requested low-power electrical state.
    LowPower(LowPowerState),
    /// The PHY must perform the corresponding LFPS exit/wakeup handshake.
    Exiting(LowPowerState),
    /// The PHY must perform physical Recovery training.
    Recovery,
    /// Software intervention/Inactive receiver detection is required.
    Inactive,
    /// Receiver detection and Warm Reset/reattachment are external.
    RxDetect,
    /// Administrative disable; a new initialization epoch is required.
    Disabled,
}

/// A physical or higher-layer event, never an invented electrical observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PowerEvent {
    /// Higher layer initiates LFPS exit, subject to U1 minimum residency.
    LocalExit,
    /// PHY detected peer LFPS exit; respond without imposing local U1 residency.
    PeerExit,
    /// PHY completed the LFPS handshake successfully; begin Recovery training.
    LfpsComplete,
    /// PHY received a valid Ping.LFPS while in U1.
    Ping,
    /// PHY completed the due periodic receiver detection in U2/U3.
    ReceiverDetected(bool),
    /// Configured higher-layer U2 inactivity timer expired during U1.
    U2Inactivity,
    /// PHY detected TS1, or a higher layer directed Recovery.
    Recovery,
    /// Higher layer directed eSS.Inactive.
    Inactive,
    /// Higher layer directed eSS.Disabled.
    Disable,
    /// Higher layer directed Warm Reset; start Rx.Detect externally.
    WarmReset,
}

/// Invalid caller sequencing, not an inferred hardware failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PowerError {
    /// The operation does not apply in the current software state.
    #[error("power operation is invalid in this state")]
    State,
    /// A callback does not match the pending power command.
    #[error("power command completion does not match pending command")]
    Callback,
    /// Timestamp precedes the previous event.
    #[error("power event time moved backwards")]
    Time,
    /// Local U1 exit was requested before the mandatory minimum residency.
    #[error("U1 minimum residency has not elapsed")]
    Residency,
    /// A U3 wakeup retry was requested before the 100ms delay elapsed.
    #[error("U3 wakeup retry delay has not elapsed")]
    RetryDelay,
}

#[derive(Debug)]
enum Phase {
    U0,
    Request(LowPowerState),
    Reply(LowPowerState, Duration),
    Accept(LowPowerState),
    Lpma(LowPowerState, Duration),
    Confirm(LowPowerState),
    Low(LowPowerState, Duration),
    Exit(LowPowerState, Duration),
    Recovery,
    Inactive,
    RxDetect,
    Disabled,
}

/// Downstream-only power engine. A standalone caller enforces link readiness and
/// suppresses packets/commands according to `packets_allowed`/`commands_allowed`.
/// Poll deadlines and service PHY work promptly; timestamps are connector boundaries.
#[derive(Debug)]
pub struct Gen1PowerPolicy {
    phase: Phase,
    now: Duration,
    u3_attempts: u8,
    retry: Option<LowPowerState>,
    exit_started: Option<Duration>,
    wake_failed: Option<Duration>,
    ping_since: Duration,
    detect_since: Duration,
    peer_exit_pending: bool,
}

impl Gen1PowerPolicy {
    /// Starts after successful U0 entry. Higher-layer acceptance defaults live in
    /// the caller; this engine never assumes an enabled U1/U2 inactivity timer.
    #[must_use]
    pub const fn new(now: Duration) -> Self {
        Self {
            phase: Phase::U0,
            now,
            u3_attempts: 0,
            retry: None,
            exit_started: None,
            wake_failed: None,
            ping_since: now,
            detect_since: now,
            peer_exit_pending: false,
        }
    }

    /// Returns the current software/PHY work boundary.
    #[must_use]
    pub const fn state(&self) -> PowerState {
        match self.phase {
            Phase::U0 => PowerState::U0,
            Phase::Request(target) | Phase::Reply(target, _) | Phase::Confirm(target) => {
                PowerState::Requesting(target)
            }
            Phase::Accept(target) | Phase::Lpma(target, _) => PowerState::Accepting(target),
            Phase::Low(target, _) => PowerState::LowPower(target),
            Phase::Exit(target, _) => PowerState::Exiting(target),
            Phase::Recovery => PowerState::Recovery,
            Phase::Inactive => PowerState::Inactive,
            Phase::RxDetect => PowerState::RxDetect,
            Phase::Disabled => PowerState::Disabled,
        }
    }

    /// Whether new endpoint/header packets may be scheduled. A queued local request
    /// does not block packets until its LGO is issued (§7.2.4.2.3); recheck link readiness
    /// before issuing that command so work arriving after the request can drain.
    #[must_use]
    pub const fn packets_allowed(&self) -> bool {
        matches!(self.phase, Phase::U0 | Phase::Request(_))
    }

    /// Whether non-power link commands may be sent. LAU/LPMA completion forbids
    /// further commands until Recovery and a fresh U0 entry.
    #[must_use]
    pub const fn commands_allowed(&self) -> bool {
        matches!(
            self.phase,
            Phase::U0
                | Phase::Request(_)
                | Phase::Reply(_, _)
                | Phase::Accept(_)
                | Phase::Confirm(_)
        )
    }

    /// Returns the next mandatory power command, if its transmission is pending.
    #[must_use]
    pub const fn pending_command(&self) -> Option<Gen1LinkCommand> {
        match self.phase {
            Phase::Request(LowPowerState::U1) => Some(Gen1LinkCommand::LgoU1),
            Phase::Request(LowPowerState::U2) => Some(Gen1LinkCommand::LgoU2),
            Phase::Request(LowPowerState::U3) => Some(Gen1LinkCommand::LgoU3),
            Phase::Accept(_) => Some(Gen1LinkCommand::Lau),
            Phase::Confirm(_) => Some(Gen1LinkCommand::Lpma),
            _ => None,
        }
    }

    /// Entry interrupted by Recovery should be retried after U0 if higher-layer
    /// conditions still hold (§7.2.4.2.6). No electrical completion is implied.
    #[must_use]
    pub const fn retry_request(&self) -> Option<LowPowerState> {
        self.retry
    }

    /// Whether the downstream PHY owes a 100ms U2/U3 receiver-detection operation.
    #[must_use]
    pub fn receiver_detection_due(&self) -> bool {
        matches!(
            self.phase,
            Phase::Low(LowPowerState::U2 | LowPowerState::U3, _)
        ) && self.now - self.detect_since >= Duration::from_millis(100)
    }

    /// Begins a higher-layer-approved entry. The caller must first ensure all link
    /// buffers/credits/advertisements are quiescent and protocol-layer conditions hold.
    ///
    /// # Errors
    /// Returns `State` outside U0 or `Time` for a backwards timestamp.
    pub fn request(&mut self, now: Duration, target: LowPowerState) -> Result<(), PowerError> {
        if !matches!(self.phase, Phase::U0) {
            return Err(PowerError::State);
        }
        self.check_time(now)?;
        self.now = now;
        self.begin_request(target);
        Ok(())
    }

    pub(super) const fn begin_request(&mut self, target: LowPowerState) {
        self.retry = Some(target);
        if !matches!(target, LowPowerState::U3) {
            self.u3_attempts = 0;
        }
        self.phase = Phase::Request(target);
    }

    /// Reports the last symbol of the exact pending power command. Timers do not
    /// start on request/enqueue. LPMA completion is the requesting port's Ux entry.
    ///
    /// # Errors
    /// Returns `Callback` or `Time` without consuming a pending command.
    pub fn command_transmitted(
        &mut self,
        now: Duration,
        command: Gen1LinkCommand,
    ) -> Result<(), PowerError> {
        self.check_time(now)?;
        if self.pending_command() != Some(command) {
            return Err(PowerError::Callback);
        }
        self.transmitted(now, command);
        Ok(())
    }

    pub(super) fn transmitted(&mut self, now: Duration, command: Gen1LinkCommand) {
        match self.phase {
            Phase::Request(target) if self.pending_command() == Some(command) => {
                if target == LowPowerState::U3 {
                    self.u3_attempts += 1;
                }
                self.phase = Phase::Reply(target, now);
            }
            Phase::Accept(target) if command == Gen1LinkCommand::Lau => {
                self.phase = Phase::Lpma(target, now)
            }
            Phase::Confirm(target) if command == Gen1LinkCommand::Lpma => {
                self.enter_low(target, now)
            }
            _ => {}
        }
        self.now = now;
    }

    /// Applies a CRC-validated power command. Returns LXU for a rejected/concurrent
    /// peer request. Downstream requests win concurrency; upstream LGO_U3 and
    /// unexpected replies are ignored per the recommendation in §7.3.14.
    /// `quiescent` covers the link conditions in §7.2.4.2.2, not higher-layer policy.
    ///
    /// # Errors
    /// Returns `Time` for a backwards timestamp. Expired deadlines take precedence.
    pub fn receive(
        &mut self,
        now: Duration,
        command: Gen1LinkCommand,
        permission: EntryPolicy,
        quiescent: bool,
    ) -> Result<Option<Gen1LinkCommand>, PowerError> {
        self.advance_time(now)?;
        Ok(self.received_command(command, permission, quiescent))
    }

    pub(super) fn received_command(
        &mut self,
        command: Gen1LinkCommand,
        permission: EntryPolicy,
        quiescent: bool,
    ) -> Option<Gen1LinkCommand> {
        let target = match command {
            Gen1LinkCommand::LgoU1 => Some(LowPowerState::U1),
            Gen1LinkCommand::LgoU2 => Some(LowPowerState::U2),
            _ => None,
        };
        if let Some(requested) = target {
            match self.phase {
                Phase::U0 => {
                    if permission == EntryPolicy::ForceAccept
                        || (permission == EntryPolicy::Allow && quiescent)
                    {
                        self.phase = Phase::Accept(requested);
                    } else {
                        return Some(Gen1LinkCommand::Lxu);
                    }
                }
                Phase::Request(_) | Phase::Reply(_, _) | Phase::Confirm(_) => {
                    return Some(Gen1LinkCommand::Lxu);
                }
                _ => {}
            }
        } else {
            match (command, &self.phase) {
                (Gen1LinkCommand::Lau, Phase::Reply(requested, _)) => {
                    self.phase = Phase::Confirm(*requested)
                }
                (Gen1LinkCommand::Lxu, Phase::Reply(requested, _))
                    if *requested != LowPowerState::U3 =>
                {
                    self.phase = Phase::U0;
                    self.retry = None;
                }
                (Gen1LinkCommand::Lpma, Phase::Lpma(requested, _)) => {
                    self.enter_low(*requested, self.now)
                }
                _ => {}
            }
        }
        None
    }

    /// Applies PM 4us/8us deadlines, U1 Ping supervision, LFPS timeout and the
    /// 6ms locally initiated U1/U2 exit bound (which includes Recovery training).
    ///
    /// # Errors
    /// Returns `Time` without mutation for a backwards timestamp.
    pub fn advance_time(&mut self, now: Duration) -> Result<PowerState, PowerError> {
        self.check_time(now)?;
        Ok(self.update_time(now))
    }

    // The integrated port validates its single connector clock before these shared operations.
    pub(super) fn update_time(&mut self, now: Duration) -> PowerState {
        self.now = now;
        match self.phase {
            Phase::Reply(target, start) if now - start >= Duration::from_micros(4) => {
                self.phase = if target == LowPowerState::U3 && self.u3_attempts >= 3 {
                    Phase::Inactive
                } else {
                    Phase::Recovery
                };
            }
            Phase::Lpma(target, start) if now - start >= Duration::from_micros(8) => {
                self.enter_low(target, start.saturating_add(Duration::from_micros(8)))
            }
            Phase::Exit(target, start) => {
                let timeout = if target == LowPowerState::U3 {
                    Duration::from_millis(10)
                } else {
                    Duration::from_millis(2)
                };
                if now - start >= timeout {
                    if target == LowPowerState::U3 {
                        let failed = start.saturating_add(timeout);
                        self.enter_low(target, failed);
                        self.wake_failed = Some(failed);
                    } else {
                        self.phase = Phase::Inactive;
                    }
                }
            }
            _ => {}
        }
        if self.peer_exit_pending {
            if let Phase::Low(target, _) = self.phase {
                self.phase = Phase::Exit(target, now);
                self.peer_exit_pending = false;
            }
        }
        if matches!(self.phase, Phase::Low(LowPowerState::U1, _))
            && now - self.ping_since >= Duration::from_millis(300)
        {
            self.phase = Phase::RxDetect;
        }
        if self
            .exit_started
            .is_some_and(|start| now - start >= Duration::from_millis(6))
        {
            self.phase = Phase::Inactive;
        }
        self.state()
    }

    /// Applies a real PHY/higher-layer event. Local/peer exit requests tell the
    /// adapter to start LFPS now; `LfpsComplete` only requests Recovery, not U0.
    ///
    /// # Errors
    /// Returns `State`, `Residency`, `RetryDelay` or `Time`. Timeouts are processed
    /// first, so a late successful handshake cannot resurrect a failed exit.
    pub fn event(&mut self, now: Duration, event: PowerEvent) -> Result<PowerState, PowerError> {
        self.advance_time(now)?;
        match event {
            PowerEvent::PeerExit if matches!(self.phase, Phase::Lpma(_, _)) => {
                // A lost LPMA may be followed by peer LFPS. Complete entry first
                // and respond only when PM_ENTRY_TIMER has expired (§7.2.4.2.3).
                self.peer_exit_pending = true;
            }
            PowerEvent::LocalExit | PowerEvent::PeerExit => {
                let Phase::Low(target, entered) = self.phase else {
                    return Err(PowerError::State);
                };
                if event == PowerEvent::LocalExit {
                    if target == LowPowerState::U1 && now - entered < Duration::from_micros(3) {
                        return Err(PowerError::Residency);
                    }
                    if target == LowPowerState::U3
                        && self
                            .wake_failed
                            .is_some_and(|failed| now - failed < Duration::from_millis(100))
                    {
                        return Err(PowerError::RetryDelay);
                    }
                    if target != LowPowerState::U3 {
                        self.exit_started = Some(now);
                    }
                }
                self.phase = Phase::Exit(target, now);
            }
            PowerEvent::LfpsComplete => {
                if !matches!(self.phase, Phase::Exit(_, _)) {
                    return Err(PowerError::State);
                }
                self.phase = Phase::Recovery;
            }
            PowerEvent::Ping => {
                if !matches!(self.phase, Phase::Low(LowPowerState::U1, _)) {
                    return Err(PowerError::State);
                }
                self.ping_since = now;
            }
            PowerEvent::ReceiverDetected(present) => {
                if !matches!(
                    self.phase,
                    Phase::Low(LowPowerState::U2 | LowPowerState::U3, _)
                ) {
                    return Err(PowerError::State);
                }
                self.detect_since = now;
                if !present {
                    self.phase = Phase::RxDetect;
                }
            }
            PowerEvent::U2Inactivity => {
                if !matches!(self.phase, Phase::Low(LowPowerState::U1, _)) {
                    return Err(PowerError::State);
                }
                self.enter_low(LowPowerState::U2, now);
            }
            PowerEvent::Recovery => {
                if !matches!(
                    self.phase,
                    Phase::U0
                        | Phase::Request(_)
                        | Phase::Reply(_, _)
                        | Phase::Accept(_)
                        | Phase::Lpma(_, _)
                        | Phase::Confirm(_)
                        | Phase::Recovery
                ) {
                    return Err(PowerError::State);
                }
                self.phase = Phase::Recovery;
                self.peer_exit_pending = false;
            }
            PowerEvent::Inactive => self.require_inactive(),
            PowerEvent::Disable => {
                self.phase = Phase::Disabled;
                self.exit_started = None;
                self.peer_exit_pending = false;
            }
            PowerEvent::WarmReset => {
                self.phase = Phase::RxDetect;
                self.exit_started = None;
                self.peer_exit_pending = false;
            }
        }
        Ok(self.state())
    }

    /// Reports actual Recovery-to-U0 training completion. A pending entry retry
    /// remains observable; the caller rechecks higher-layer readiness before retrying.
    ///
    /// # Errors
    /// Returns `State` unless Recovery is pending, or `Time` on backwards time.
    /// An expired 6ms exit bound returns Inactive rather than claiming successful U0.
    pub fn recovery_complete(&mut self, now: Duration) -> Result<PowerState, PowerError> {
        if !matches!(self.phase, Phase::Recovery) {
            return Err(PowerError::State);
        }
        self.advance_time(now)?;
        if matches!(self.phase, Phase::Recovery) {
            self.enter_u0();
        }
        Ok(self.state())
    }

    pub(super) const fn enter_u0(&mut self) {
        self.phase = Phase::U0;
        self.exit_started = None;
    }

    pub(super) const fn require_inactive(&mut self) {
        self.phase = Phase::Inactive;
        self.exit_started = None;
        self.peer_exit_pending = false;
    }

    pub(super) const fn require_recovery(&mut self) {
        self.phase = Phase::Recovery;
        self.peer_exit_pending = false;
    }

    const fn enter_low(&mut self, target: LowPowerState, now: Duration) {
        self.phase = Phase::Low(target, now);
        self.retry = None;
        self.u3_attempts = 0;
        self.ping_since = now;
        self.detect_since = now;
        self.wake_failed = None;
    }

    fn check_time(&self, now: Duration) -> Result<(), PowerError> {
        if now < self.now {
            Err(PowerError::Time)
        } else {
            Ok(())
        }
    }
}
