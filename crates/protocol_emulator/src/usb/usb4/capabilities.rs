// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Real Get/Set Capabilities operations, USB4 v2.0 §§8.3.1, 8.3.1.3.2–3.
//! All sixteen unused Data DWs are cleared on initiation. Completion notifications
//! are advisory: only a matching register read with OV clear completes an operation.
use super::configuration::{ConfigError, ConfigManager, ConfigSpace, TopologyId};
use super::managed::Session;
use super::notifications::NotificationMode;
use std::time::Duration;

/// Progress of notification-sequence negotiation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityPhase {
    /// Reading whether the router operation slot is idle.
    Inspecting,
    /// Issuing or polling Get/Set Capabilities.
    Negotiating,
    /// Verified supported mode, or confirmed optional Get Capabilities unsupported.
    Complete,
    /// A confirmed remote failure or host deadline prevents further writes.
    Failed,
}
/// Failure to safely negotiate the optional notification capability.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CapabilityError {
    /// Configuration transaction or register reservation failure.
    #[error("capability transaction: {0}")]
    Transaction(#[from] ConfigError),
    /// Operation is invalid in the current phase.
    #[error("invalid capability phase {0:?}")]
    Phase(CapabilityPhase),
    /// Another operation is already running in hardware; never overwrite it.
    #[error("router operation is already valid")]
    OperationBusy,
    /// Opcode, metadata or supported/enabled bits are inconsistent.
    #[error("inconsistent capability operation completion")]
    Completion,
    /// A supported operation reported failure or Set Capabilities was unsupported.
    #[error("router operation failed with status {0:#x}")]
    Status(u8),
    /// Host policy: one operation may take at most one second, including transactions.
    #[error("router operation exceeded the one-second host deadline")]
    Deadline,
}
#[derive(Clone, Copy, Debug)]
enum Action {
    Inspect,
    Write(u16, u8),
    Read(u16, u8),
}

/// Enables notification sequencing only after Get, Set and verifying Get complete.
/// One exclusive router-register lease is retained on any uncertain failure. Remove
/// the observed router only after actual reset/removal; cancellation is not rollback.
#[derive(Debug)]
pub struct NotificationSetup {
    session: Session,
    action: Action,
    state: CapabilityPhase,
    mode: NotificationMode,
    started: Duration,
    last_read: Option<Duration>,
}
impl NotificationSetup {
    /// Selects an already enumerated router; no register access occurs yet.
    #[must_use]
    pub fn new(route: TopologyId) -> Self {
        Self {
            session: Session::new(route, ConfigSpace::Router, 0),
            action: Action::Inspect,
            state: CapabilityPhase::Inspecting,
            mode: NotificationMode::Legacy,
            started: Duration::ZERO,
            last_read: None,
        }
    }
    /// Current negotiation lifecycle.
    #[must_use]
    pub const fn phase(&self) -> CapabilityPhase {
        self.state
    }
    /// Verified mode, never inferred from a write acknowledgement alone.
    /// # Errors
    /// Returns the current phase until negotiation completes.
    pub fn mode(&self) -> Result<NotificationMode, CapabilityError> {
        if self.phase() != CapabilityPhase::Complete {
            return Err(CapabilityError::Phase(self.phase()));
        }
        Ok(self.mode)
    }
    /// Dispatches real register reads/writes and drives configuration retries.
    /// Polls busy operations no faster than once per millisecond (host policy).
    /// # Errors
    /// Returns ownership/time/transaction errors or the one-second host deadline.
    pub fn poll(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
    ) -> Result<Option<Vec<u32>>, CapabilityError> {
        if matches!(
            self.state,
            CapabilityPhase::Complete | CapabilityPhase::Failed
        ) {
            return Err(CapabilityError::Phase(self.phase()));
        }
        self.session.check(cm, now)?;
        self.deadline(now)?;
        if self.session.waiting() {
            return self.session.poll(cm, now).map_err(CapabilityError::from);
        }
        let words = match self.action {
            Action::Inspect => self.session.send(cm, now, 26, 1, None)?,
            Action::Write(opcode, index) => {
                let mut data = [0; 18];
                data[16] = u32::from(index) | if opcode == 0x32 { 1 << 8 } else { 0 };
                data[17] = (1 << 31) | u32::from(opcode);
                let words = self.session.send(cm, now, 9, 18, Some(&data))?;
                self.started = now;
                words
            }
            Action::Read(..) => {
                if self
                    .last_read
                    .is_some_and(|last| now - last < Duration::from_millis(1))
                {
                    return Ok(None);
                }
                let words = self.session.send(cm, now, 9, 18, None)?;
                self.last_read = Some(now);
                words
            }
        };
        Ok(Some(words))
    }
    /// Consumes only this operation's actual response; malformed traffic keeps it pending.
    /// # Errors
    /// Returns transaction/integrity errors or confirmed remote-operation failures.
    pub fn response(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        words: &[u32],
    ) -> Result<(), CapabilityError> {
        if matches!(
            self.state,
            CapabilityPhase::Complete | CapabilityPhase::Failed
        ) {
            return Err(CapabilityError::Phase(self.phase()));
        }
        self.session.check(cm, now)?;
        self.deadline(now)?;
        let packet = self.session.response(cm, now, words)?;
        let result = self.advance(packet.data());
        if result.is_err() {
            self.state = CapabilityPhase::Failed;
        }
        if self.phase() == CapabilityPhase::Complete {
            cm.confirmed_notification_mode(self.session.route, self.mode);
            self.session.release(cm);
        }
        result
    }
    fn deadline(&mut self, now: Duration) -> Result<(), CapabilityError> {
        if (matches!(self.action, Action::Read(..))
            || matches!(self.action, Action::Write(..)) && self.session.waiting())
            && now - self.started >= Duration::from_secs(1)
        {
            self.state = CapabilityPhase::Failed;
            return Err(CapabilityError::Deadline);
        }
        Ok(())
    }
    fn advance(&mut self, data: &[u32]) -> Result<(), CapabilityError> {
        match self.action {
            Action::Inspect => {
                if data[0] & (1 << 31) != 0 {
                    return Err(CapabilityError::OperationBusy);
                }
                self.action = Action::Write(0x31, 0);
                self.state = CapabilityPhase::Negotiating;
            }
            Action::Write(opcode, index) => {
                self.action = Action::Read(opcode, index);
                self.last_read = None;
            }
            Action::Read(opcode, index) => {
                let completion = data[17];
                if completion & (1 << 31) != 0 {
                    return Ok(());
                }
                if completion & 65535 != u32::from(opcode) {
                    return Err(CapabilityError::Completion);
                }
                if completion & (1 << 30) != 0 && opcode == 0x31 && index == 0 {
                    self.state = CapabilityPhase::Complete;
                    return Ok(());
                }
                let status = ((completion >> 24) & 127) as u8;
                if status != 0 {
                    return Err(CapabilityError::Status(status));
                }
                self.completed(opcode, index, data)?;
            }
        }
        Ok(())
    }
    fn completed(&mut self, opcode: u16, index: u8, data: &[u32]) -> Result<(), CapabilityError> {
        if opcode == 0x32 {
            self.action = Action::Write(0x31, 2);
            return Ok(());
        }
        let metadata = data[16];
        if ((metadata >> 8) & 255) != u32::from(index) {
            return Err(CapabilityError::Completion);
        }
        let (supported, enabled) = if index == 0 {
            if metadata & 0xc000_0000 != 0 {
                return Err(CapabilityError::Completion);
            }
            if metadata & 255 < 2 {
                (false, false)
            } else {
                (data[0] & 16 != 0, data[0] & 32 != 0)
            }
        } else {
            (metadata & (1 << 30) != 0, metadata & (1 << 31) != 0)
        };
        if enabled && !supported {
            return Err(CapabilityError::Completion);
        }
        if index == 2 && (!supported || !enabled || metadata & 255 < 2) {
            return Err(CapabilityError::Completion);
        }
        if supported && !enabled {
            self.action = Action::Write(0x32, 2);
        } else {
            self.mode = if enabled {
                NotificationMode::Sequenced
            } else {
                NotificationMode::Legacy
            };
            self.state = CapabilityPhase::Complete;
        }
        Ok(())
    }
}
