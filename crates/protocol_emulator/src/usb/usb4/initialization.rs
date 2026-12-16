// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded enumeration and conservative initialization of an observed USB4 v2 router.
//! §§5.2.1, 6.7, 6.10, 8.2.1.1: enumeration is one DW1..4 write, RR/CR have
//! 50ms bounds. Adapter inventory skips each consecutive Lane 1, never probing its
//! capability space. This does not infer physical links from adapter numbers.
//!
//! This initializer supports the TMU Off policy only, not periodic/time-synchronized
//! traffic. It refuses an already active time domain rather than reconfiguring it.
//! It does not unlock downstream ports, enable PCIe, or admit isochronous tunnels.
use super::AdapterNumber;
use super::capabilities::{CapabilityError, NotificationSetup};
use super::configuration::{ConfigError, ConfigManager, ConfigSpace, ConfigTicket, TopologyId};
use super::discovery::{
    CapabilityScan, CapabilitySnapshot, DiscoveryError, DiscoveryState, DiscoveryTarget,
};
use super::managed::Session;
use std::time::Duration;

/// Device-router tunneling policy; no periodic admission or PCIe authorization is implied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouterPolicy {
    /// Initialize configuration with all protocol tunneling disabled.
    Disabled,
    /// Permit USB3 Gen X adapter lifecycle; TMU and Gen T remain disabled.
    Usb3GenX,
}
/// Automatic enumeration/initialization progress for one physically observed route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitializationPhase {
    /// Reading identity, assigning TopologyID, or waiting for Router Ready.
    Enumerating,
    /// Walking the router and effective adapter capability lists.
    Discovering,
    /// Applying the conservative TMU/tunneling policy and waiting for Configuration Ready.
    Configuring,
    /// Performing actual Get/Set Capabilities notification negotiation.
    Notifications,
    /// A stable snapshot is available.
    Complete,
    /// A confirmed invalid layout, policy conflict or deadline halted initialization.
    Failed,
}
/// Fail-closed initialization failure; uncertain writes retain their ownership lease.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InitializationError {
    /// Actual configuration request or ownership failed.
    #[error("initialization transaction: {0}")]
    Transaction(#[from] ConfigError),
    /// The bounded capability walk rejected the router or adapter.
    #[error("capability discovery: {0}")]
    Discovery(#[from] DiscoveryError),
    /// Notification negotiation failed.
    #[error("notification setup: {0}")]
    Notifications(#[from] CapabilityError),
    /// Requested operation is not valid in this lifecycle phase.
    #[error("invalid initialization phase {0:?}")]
    Phase(InitializationPhase),
    /// Spec-defined RR/CR 50ms deadline, or five-second total host budget, expired.
    #[error("router initialization deadline expired")]
    Deadline,
    /// Unsupported version, inconsistent assigned route, or invalid upstream adapter.
    #[error("router identity or enumeration fields are inconsistent")]
    Identity,
    /// Existing Configuration Valid fields differ from the requested immutable policy.
    #[error("router is already configured with a different policy")]
    Policy,
    /// This operation cannot disrupt an active TMU configuration.
    #[error("active TMU requires domain-wide time synchronization policy")]
    ActiveTmu,
}
/// Completed router inventory tied to one observed incarnation.
#[derive(Clone, Debug)]
pub struct ReadyRouter {
    pub(super) route: TopologyId,
    pub(super) lease: ConfigTicket,
    pub(super) basic: [u32; 9],
    pub(super) adapters: Vec<CapabilitySnapshot>,
    pub(super) policy: RouterPolicy,
}
impl ReadyRouter {
    /// Assigned route, not a guessed connector-to-adapter mapping.
    #[must_use]
    pub const fn route(&self) -> TopologyId {
        self.route
    }
    /// Effective adapter snapshots in number order; Lane 1 entries are omitted.
    #[must_use]
    pub fn adapters(&self) -> &[CapabilitySnapshot] {
        &self.adapters
    }
    /// Tunneling policy confirmed by initialization.
    #[must_use]
    pub const fn policy(&self) -> RouterPolicy {
        self.policy
    }
}
#[derive(Clone, Copy, Debug)]
enum Io {
    Basic,
    Enumerate,
    Ready,
    RouterTmu,
    TmuRead,
    TmuWrite(usize),
    PolicyWrite,
    ConfigReady,
}
#[derive(Clone, Copy, Debug)]
enum Step {
    Io(Io),
    Scan,
    Notifications,
    Complete,
    Failed,
}

/// Drives one observed router to an enumerated, inventoried, configured state.
/// Call `ConfigManager::connected` only from a real connection/control-read observation;
/// then construct this operation for that route. All emitted DWs need actual dispatch.
#[derive(Debug)]
pub struct RouterSetup {
    session: Session,
    step: Step,
    snapshot: ReadyRouter,
    scan: CapabilityScan,
    router_tmu: u16,
    notifications: NotificationSetup,
    started: Option<Duration>,
    wait_since: Duration,
    now: Duration,
    tmu: u16,
    tmu_words: [u32; 7],
}
impl RouterSetup {
    /// Starts no I/O; selects a real observed route and a conservative policy.
    #[must_use]
    pub fn new(route: TopologyId, policy: RouterPolicy) -> Self {
        Self {
            session: Session::new(route, ConfigSpace::Router, 0),
            step: Step::Io(Io::Basic),
            snapshot: ReadyRouter {
                route,
                lease: ConfigTicket::new(),
                basic: [0; 9],
                adapters: Vec::new(),
                policy,
            },
            scan: CapabilityScan::new(route, DiscoveryTarget::Router),
            router_tmu: 0,
            notifications: NotificationSetup::new(route),
            started: None,
            wait_since: Duration::ZERO,
            now: Duration::ZERO,
            tmu: 0,
            tmu_words: [0; 7],
        }
    }
    /// Current phase. Completion does not mean physical USB4 compliance.
    #[must_use]
    pub const fn phase(&self) -> InitializationPhase {
        match self.step {
            Step::Io(Io::Basic) | Step::Io(Io::Enumerate) | Step::Io(Io::Ready) => {
                InitializationPhase::Enumerating
            }
            Step::Scan => InitializationPhase::Discovering,
            Step::Notifications => InitializationPhase::Notifications,
            Step::Complete => InitializationPhase::Complete,
            Step::Failed => InitializationPhase::Failed,
            _ => InitializationPhase::Configuring,
        }
    }
    /// Returns only the completed, incarnation-bound inventory.
    /// # Errors
    /// Incomplete or failed initialization cannot authorize tunnel setup.
    pub fn ready(&self) -> Result<&ReadyRouter, InitializationError> {
        if self.phase() != InitializationPhase::Complete {
            return Err(InitializationError::Phase(self.phase()));
        }
        Ok(&self.snapshot)
    }
    /// Sends the next bounded read/write or services retries; no synthetic responses.
    /// # Errors
    /// Returns ownership, time, discovery, policy or bounded deadline errors.
    pub fn poll(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
    ) -> Result<Option<Vec<u32>>, InitializationError> {
        self.check(cm, now)?;
        self.deadline(now, false)?;
        let result = match self.step {
            Step::Io(io) => self.dispatch(cm, now, io),
            Step::Scan => self.scan.poll(cm, now).map_err(InitializationError::from),
            Step::Notifications => self
                .notifications
                .poll(cm, now)
                .map_err(InitializationError::from),
            Step::Complete | Step::Failed => return Err(InitializationError::Phase(self.phase())),
        }?;
        self.started.get_or_insert(now);
        self.now = now;
        Ok(result)
    }
    fn dispatch(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        io: Io,
    ) -> Result<Option<Vec<u32>>, InitializationError> {
        if self.session.waiting() {
            return self
                .session
                .poll(cm, now)
                .map_err(InitializationError::from);
        }
        let words = match io {
            Io::Basic => self.session.send(cm, now, 0, 9, None)?,
            Io::Enumerate => {
                let raw = self.snapshot.route.raw();
                let depth = raw.to_le_bytes().iter().take_while(|n| **n != 0).count() as u32;
                let data = [
                    (self.snapshot.basic[1] & 0xff0f_ffff) | (depth << 20),
                    raw as u32,
                    ((raw >> 32) as u32) | (1 << 31),
                    0x4000_200a,
                ];
                let words = self.session.send(cm, now, 1, 4, Some(&data))?;
                self.wait_since = now;
                words
            }
            Io::Ready | Io::ConfigReady => self.session.send(cm, now, 6, 1, None)?,
            Io::RouterTmu => self.session.send(cm, now, self.router_tmu + 3, 1, None)?,
            Io::TmuRead => {
                let upstream = ((self.snapshot.basic[1] >> 8) & 63) as u8;
                let range = super::configuration::ConfigTarget::discovery_registers(
                    ConfigSpace::Adapter,
                    upstream,
                    self.tmu + 3,
                    7,
                );
                self.session.send_target(cm, now, range, None)?
            }
            Io::TmuWrite(index) => {
                let upstream = ((self.snapshot.basic[1] >> 8) & 63) as u8;
                let (offset, value) = [(3, 0), (6, self.tmu_words[3] | 2), (8, 0), (9, 0)][index];
                let target = super::configuration::ConfigTarget::discovery_registers(
                    ConfigSpace::Adapter,
                    upstream,
                    self.tmu + offset,
                    1,
                );
                self.session.send_target(cm, now, target, Some(&[value]))?
            }
            Io::PolicyWrite => {
                let value = 0x8080_0000
                    | if self.snapshot.policy == RouterPolicy::Usb3GenX {
                        1 << 25
                    } else {
                        0
                    };
                let words = self.session.send(cm, now, 5, 1, Some(&[value]))?;
                self.wait_since = now;
                words
            }
        };
        Ok(Some(words))
    }
    /// Applies the actual reply and schedules the next dependent operation.
    /// # Errors
    /// Corrupt/mismatched responses remain pending; invalid completed contents fail closed.
    pub fn response(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        words: &[u32],
    ) -> Result<(), InitializationError> {
        self.check(cm, now)?;
        self.deadline(now, true)?;
        let result = if matches!(self.step, Step::Scan) {
            self.scan.response(cm, now, words)?;
            self.scanned()
        } else if matches!(self.step, Step::Notifications) {
            self.notifications.response(cm, now, words)?;
            if self.notifications.phase() == super::capabilities::CapabilityPhase::Complete {
                self.step = Step::Complete;
            }
            Ok(())
        } else if let Step::Io(io) = self.step {
            let packet = self.session.response(cm, now, words)?;
            self.advance(cm, now, io, packet.data())
        } else {
            return Err(InitializationError::Phase(self.phase()));
        };
        if result.is_err() {
            self.step = Step::Failed;
        }
        self.now = now;
        result
    }
    fn advance(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        io: Io,
        data: &[u32],
    ) -> Result<(), InitializationError> {
        match io {
            Io::Basic => {
                self.snapshot.basic.copy_from_slice(data);
                let upstream = (data[1] >> 8) & 63;
                if data[4] >> 24 != 0x40 || upstream == 0 || upstream > (data[1] >> 14) & 63 {
                    return Err(InitializationError::Identity);
                }
                self.snapshot.lease = self.session.lease.clone();
                self.step = if data[3] & (1 << 31) == 0 {
                    Step::Io(Io::Enumerate)
                } else {
                    let raw = u64::from(data[2]) | (u64::from(data[3] & 0x00ff_ffff) << 32);
                    let depth = self
                        .snapshot
                        .route
                        .raw()
                        .to_le_bytes()
                        .iter()
                        .take_while(|n| **n != 0)
                        .count() as u32;
                    if raw != self.snapshot.route.raw()
                        || (data[1] >> 20) & 7 != depth
                        || (data[4] >> 8) & 255 != 0x20
                    {
                        return Err(InitializationError::Identity);
                    }
                    self.wait_since = now;
                    Step::Io(Io::Ready)
                };
            }
            Io::Enumerate => self.step = Step::Io(Io::Ready),
            Io::Ready if data[0] & (1 << 24) != 0 => self.step = Step::Scan,
            Io::Ready | Io::ConfigReady => {
                if matches!(self.step, Step::Io(Io::ConfigReady)) && data[0] & (1 << 25) != 0 {
                    self.start_notifications(cm);
                } else if now - self.wait_since >= Duration::from_millis(50) {
                    return Err(InitializationError::Deadline);
                }
            }
            Io::RouterTmu => {
                if data[0] >> 16 != 0 {
                    return Err(InitializationError::ActiveTmu);
                }
                if self.snapshot.route.raw() == 0 {
                    self.start_notifications(cm);
                } else {
                    self.step = Step::Io(Io::TmuRead);
                }
            }
            Io::TmuRead => {
                self.tmu_words.copy_from_slice(data);
                if data[0] & 0xe000_0000 != 0 || data[5] & (1 << 15) != 0 || data[6] >> 16 != 0 {
                    return Err(InitializationError::ActiveTmu);
                }
                self.step = Step::Io(Io::TmuWrite(0));
            }
            Io::TmuWrite(index) => {
                self.step = if index != 3 {
                    Step::Io(Io::TmuWrite(index + 1))
                } else if self.snapshot.basic[5] & (1 << 31) != 0 {
                    self.wait_since = now;
                    Step::Io(Io::ConfigReady)
                } else {
                    Step::Io(Io::PolicyWrite)
                };
            }
            Io::PolicyWrite => self.step = Step::Io(Io::ConfigReady),
        }
        Ok(())
    }

    fn scanned(&mut self) -> Result<(), InitializationError> {
        if self.scan.state() != DiscoveryState::Complete {
            return Ok(());
        }
        let snapshot = self.scan.snapshot.clone();
        let next = match snapshot.target() {
            DiscoveryTarget::Router => {
                // Completed router discovery guarantees at least one TMU header.
                self.router_tmu = snapshot
                    .headers()
                    .iter()
                    .filter(|h| h.id == 3)
                    .take(1)
                    .map(|h| h.address)
                    .sum();
                1
            }
            DiscoveryTarget::Adapter(number) => {
                let next = number.get()
                    + if snapshot.basic_registers()[2] & 0x00ff_ffff == 1 {
                        2
                    } else {
                        1
                    };
                self.snapshot.adapters.push(snapshot);
                next
            }
        };
        let max = ((self.snapshot.basic[1] >> 14) & 63) as u8;
        if next <= max {
            self.scan = CapabilityScan::new(
                self.snapshot.route,
                DiscoveryTarget::Adapter(AdapterNumber(next)),
            );
        } else {
            self.prepare_policy()?;
        }
        Ok(())
    }
    fn prepare_policy(&mut self) -> Result<(), InitializationError> {
        if self.router_tmu > 8188 {
            return Err(InitializationError::Identity);
        }
        if self.snapshot.route.raw() != 0 {
            let desired = 0x8080_0000
                | if self.snapshot.policy == RouterPolicy::Usb3GenX {
                    1 << 25
                } else {
                    0
                };
            if self.snapshot.basic[5] & (1 << 31) != 0
                && self.snapshot.basic[5] & 0x9f80_0000 != desired
            {
                return Err(InitializationError::Policy);
            }
            {
                let upstream = ((self.snapshot.basic[1] >> 8) & 63) as u8;
                let adapter = self
                    .snapshot
                    .adapters
                    .iter()
                    .find(|s| matches!(s.target(), DiscoveryTarget::Adapter(number) if number.get() == upstream))
                    .ok_or(InitializationError::Identity)?;
                self.tmu = adapter
                    .headers()
                    .iter()
                    .find(|header| header.id == 3)
                    .ok_or(InitializationError::Identity)?
                    .address;
                if self.tmu > 8182 {
                    return Err(InitializationError::Identity);
                }
            }
        }
        self.step = Step::Io(Io::RouterTmu);
        Ok(())
    }
    fn start_notifications(&mut self, cm: &mut ConfigManager) {
        self.session.release(cm);
        self.step = Step::Notifications;
    }
    fn check(&mut self, cm: &ConfigManager, now: Duration) -> Result<(), InitializationError> {
        if now < self.now {
            return Err(ConfigError::Time.into());
        }
        if matches!(self.step, Step::Notifications | Step::Complete) {
            cm.check_router_lease(self.snapshot.route, &self.snapshot.lease)?;
        } else {
            self.session.check(cm, now)?;
        }
        self.now = now;
        Ok(())
    }
    fn deadline(&mut self, now: Duration, response: bool) -> Result<(), InitializationError> {
        let elapsed = now.saturating_sub(self.wait_since);
        let active = !matches!(self.step, Step::Complete | Step::Failed);
        let timed_register = matches!(self.step, Step::Io(Io::Ready | Io::ConfigReady))
            || self.session.waiting()
                && matches!(self.step, Step::Io(Io::Enumerate | Io::PolicyWrite));
        if active
            && self
                .started
                .is_some_and(|start| now - start >= Duration::from_secs(5))
            || (timed_register
                && (elapsed > Duration::from_millis(50)
                    || !response && elapsed == Duration::from_millis(50)))
        {
            self.step = Step::Failed;
            return Err(InitializationError::Deadline);
        }
        Ok(())
    }
}
