// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Exclusive adjacent-router USB3 Gen X tunnels, USB4 v2.0 §§5.2, 5.4, 8.2.3, 9.3.
//! This deliberately supports one HopID-8 tunnel per selected Lane/Protocol Adapter,
//! dedicated buffers, and no periodic/time-domain admission. It refuses occupied
//! adapters, unsupported layouts and non-CL0 links rather than guessing allocation.
//! Remote register reads, not caller-declared successful writes, authorize progress.
use super::AdapterNumber;
use super::configuration::{
    ConfigError, ConfigManager, ConfigSpace, ConfigTarget, ConfigTicket, TopologyId,
};
use super::discovery::DiscoveryTarget;
use super::initialization::{ReadyRouter, RouterPolicy};
use super::managed::Session;
use std::time::Duration;

/// Tunnel state; failures never make an uncertain reservation reusable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunnelPhase {
    /// Validating link, adapter and all path entries, then installing four directions.
    Installing,
    /// All paths and both protocol adapters have acknowledged their setup writes.
    Active,
    /// Disabling protocol sources, clearing paths, and reading actual Pending Packets.
    Draining,
    /// Drain confirmed; waiting for both 2us path quiet and 500ms USB3 replacement bounds.
    Quiet,
    /// All owned resources have been safely released.
    Vacant,
    /// Uncertain or invalid remote state; reservations remain held.
    Failed,
}
/// Unsupported topology, failed ownership or remote lifecycle failure.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TunnelError {
    /// Configuration transaction, incarnation, or reservation failure.
    #[error("tunnel transaction: {0}")]
    Transaction(#[from] ConfigError),
    /// Only adjacent parent/device routes and downstream/upstream Gen X adapters apply.
    #[error("unsupported tunnel topology, policy or adapter")]
    Unsupported,
    /// Credits must be nonzero, representable, and fit observed unused dedicated buffers.
    #[error("insufficient or invalid dedicated lane credits")]
    Credits,
    /// Existing enabled path, pending packet or enabled protocol adapter requires recovery.
    #[error("adapter contains an active or unresolved path")]
    Occupied,
    /// Actual Lane state is not CL0; this layer cannot train or resume the physical link.
    #[error("tunnel requires an observed CL0 link")]
    LinkNotReady,
    /// Wrong lifecycle operation.
    #[error("invalid tunnel phase {0:?}")]
    Phase(TunnelPhase),
    /// One-second host setup/drain policy expired, with allocations retained.
    #[error("tunnel setup or drain exceeded the host deadline")]
    Deadline,
}
#[derive(Debug)]
struct End {
    session: Session,
    protocol: bool,
    capability: u16,
    max: u8,
    budget: u16,
    credits: u8,
    output: u8,
    saved: [u32; 2],
    installed: [u32; 2],
    control: u32,
}
impl End {
    fn new(
        router: &ReadyRouter,
        number: u8,
        kind: u32,
        output: u8,
        credits: u8,
    ) -> Result<Self, TunnelError> {
        let protocol = kind != 1;
        let (snapshot, capability) = router
            .adapters
            .iter()
            .filter(|s| {
                matches!(s.target(), DiscoveryTarget::Adapter(n) if n.get() == number)
                    && s.basic_registers()[2] & 0x00ff_ffff == kind
            })
            .find_map(|s| {
                s.headers()
                    .iter()
                    .find(|h| h.id == if protocol { 4 } else { 1 })
                    .map(|h| (s, h.address))
            })
            .ok_or(TunnelError::Unsupported)?;
        let basic = snapshot.basic_registers();
        if basic[5] & 127 < 8 || (basic[5] >> 11) & 127 < 8 || !protocol && capability > 8190 {
            return Err(TunnelError::Unsupported);
        }
        let total = ((basic[4] >> 20) & 1023) as u16;
        let committed = ((basic[4] & 1023) + ((basic[5] >> 22) & 127)) as u16;
        let budget = total.saturating_sub(committed);
        Ok(Self {
            session: Session::new(router.route, ConfigSpace::Adapter, number),
            protocol,
            capability,
            max: (basic[5] & 127) as u8,
            budget,
            credits,
            output,
            saved: [0; 2],
            installed: [0; 2],
            control: 0,
        })
    }
    const fn path(&self, address: u16, count: u8) -> ConfigTarget {
        ConfigTarget::path_registers(self.session.adapter, address, count)
    }
    fn scan(&mut self, address: u16, data: &[u32]) -> Result<(), TunnelError> {
        for (offset, pair) in data.chunks_exact(2).enumerate() {
            // A matched configuration reply has at most 60 DWs (30 entries).
            let index = address + 2 * offset as u16;
            if index == 0 && !self.protocol {
                let control_credits = ((pair[0] >> 17) & 127) as u16;
                if control_credits < 2 || control_credits + u16::from(self.credits) > self.budget {
                    return Err(TunnelError::Credits);
                }
            } else if index != 0 && (pair[0] & (1 << 31) != 0 || pair[1] & (1 << 28) != 0) {
                return Err(TunnelError::Occupied);
            }
            if index == 16 {
                self.saved.copy_from_slice(pair);
            }
        }
        Ok(())
    }
    fn prepare(&mut self) {
        let credits = if self.protocol {
            self.saved[0] & 0x00fe_0000
        } else {
            u32::from(self.credits) << 17
        };
        let preserved = if self.protocol {
            self.saved[1] & 0x2500_0000
        } else {
            self.saved[1] & 0x2000_0000
        };
        // CM Guide Table 5-4: protocol egress is dedicated; lane ingress is
        // dedicated and its local protocol-facing egress has flow control disabled.
        let flow = if self.protocol { 1 << 25 } else { 1 << 24 };
        self.installed = [
            0x8000_0008 | (u32::from(self.output) << 11) | credits,
            preserved | flow | 0x0101,
        ];
    }
}
#[derive(Clone, Copy, Debug)]
enum Io {
    Inspect(usize),
    Scan(usize, u16),
    Install(usize),
    Enable(usize),
    Disable(usize),
    Clear(usize),
    Pending(usize),
}
impl Io {
    const fn index(self) -> usize {
        match self {
            Self::Inspect(i)
            | Self::Scan(i, _)
            | Self::Install(i)
            | Self::Enable(i)
            | Self::Disable(i)
            | Self::Clear(i)
            | Self::Pending(i) => i,
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Step {
    Io(Io),
    Active,
    Quiet,
    Vacant,
    Failed,
}

/// Complete four-entry, two-adapter Gen X lifecycle across one actual parent/child link.
/// No PCIe, DP, Gen T, cross-domain, multihop, shared-buffer or isochronous admission.
#[derive(Debug)]
pub struct GenXTunnel {
    ends: [End; 4],
    leases: [(TopologyId, ConfigTicket); 2],
    step: Step,
    now: Duration,
    started: Option<Duration>,
    disabled: Duration,
    quiet: Duration,
}
impl GenXTunnel {
    /// Chooses HopID 8 in both directions on an adjacent, inventoried parent/device pair.
    /// Supplied credits are checked against actual total, shared, non-flow and Path-0 allocation.
    /// # Errors
    /// Rejects stale snapshots, nonadjacent topology, wrong adapter types/policy and credits.
    pub fn new(
        cm: &ConfigManager,
        parent: &ReadyRouter,
        source: AdapterNumber,
        child: &ReadyRouter,
        destination: AdapterNumber,
        credits: [u8; 2],
    ) -> Result<Self, TunnelError> {
        cm.check_router_lease(parent.route, &parent.lease)?;
        cm.check_router_lease(child.route, &child.lease)?;
        if parent.policy != RouterPolicy::Usb3GenX || child.policy != RouterPolicy::Usb3GenX {
            return Err(TunnelError::Unsupported);
        }
        if credits.iter().any(|n| *n == 0 || *n > 127) {
            return Err(TunnelError::Credits);
        }
        let p = parent.route.raw().to_le_bytes();
        let c = child.route.raw().to_le_bytes();
        let depth = p.iter().take_while(|n| **n != 0).count();
        if depth >= 5 || c[..depth] != p[..depth] || c[depth] == 0 || c[depth + 1] != 0 {
            return Err(TunnelError::Unsupported);
        }
        let a = c[depth];
        let b = ((child.basic[1] >> 8) & 63) as u8;
        if source.get() == a || destination.get() == b {
            return Err(TunnelError::Unsupported);
        }
        Ok(Self {
            ends: [
                End::new(parent, a, 1, source.get(), credits[0])?,
                End::new(parent, source.get(), 0x200101, a, 0)?,
                End::new(child, b, 1, destination.get(), credits[1])?,
                End::new(child, destination.get(), 0x200102, b, 0)?,
            ],
            leases: [
                (parent.route, parent.lease.clone()),
                (child.route, child.lease.clone()),
            ],
            step: Step::Io(Io::Inspect(0)),
            now: Duration::ZERO,
            started: None,
            disabled: Duration::ZERO,
            quiet: Duration::ZERO,
        })
    }
    /// Current lifecycle; Active describes confirmed software setup, not physical compliance.
    #[must_use]
    pub const fn phase(&self) -> TunnelPhase {
        match self.step {
            Step::Io(Io::Inspect(_))
            | Step::Io(Io::Scan(..))
            | Step::Io(Io::Install(_))
            | Step::Io(Io::Enable(_)) => TunnelPhase::Installing,
            Step::Active => TunnelPhase::Active,
            Step::Quiet => TunnelPhase::Quiet,
            Step::Vacant => TunnelPhase::Vacant,
            Step::Failed => TunnelPhase::Failed,
            _ => TunnelPhase::Draining,
        }
    }
    /// Stops new protocol traffic before clearing any path.
    /// # Errors
    /// Rejects stale ownership, backwards time, or anything other than Active.
    pub fn teardown(&mut self, cm: &ConfigManager, now: Duration) -> Result<(), TunnelError> {
        self.check(cm, now)?;
        if self.phase() != TunnelPhase::Active {
            return Err(TunnelError::Phase(self.phase()));
        }
        self.step = Step::Io(Io::Disable(1));
        self.started = Some(now);
        self.now = now;
        Ok(())
    }
    /// Dispatches actual configuration requests/retries and services quiet/cooldown timers.
    /// # Errors
    /// Fails closed on ownership, hardware-layout or deadline errors; no reservation is released.
    pub fn poll(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
    ) -> Result<Option<Vec<u32>>, TunnelError> {
        self.check(cm, now)?;
        if matches!(self.step, Step::Active) {
            self.now = now;
            return Ok(None);
        }
        if matches!(self.step, Step::Quiet) {
            if now - self.quiet >= Duration::from_micros(2)
                && now - self.disabled >= Duration::from_millis(500)
            {
                for end in &self.ends {
                    cm.release_path(end.session.route, end.path(16, 2), &end.session.owner);
                    end.session.release(cm);
                }
                self.step = Step::Vacant;
            }
            self.now = now;
            return Ok(None);
        }
        let Step::Io(io) = self.step else {
            return Err(TunnelError::Phase(self.phase()));
        };
        self.deadline(now)?;
        let result = self.dispatch(cm, now, io)?;
        self.started.get_or_insert(now);
        self.now = now;
        Ok(result)
    }
    fn dispatch(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        io: Io,
    ) -> Result<Option<Vec<u32>>, TunnelError> {
        let index = io.index();
        let end = &mut self.ends[index];
        if end.session.waiting() {
            return end.session.poll(cm, now).map_err(TunnelError::from);
        }
        let result = match io {
            Io::Inspect(_) => {
                end.session
                    .send(cm, now, end.capability + u16::from(!end.protocol), 1, None)?
            }
            Io::Scan(_, address) => {
                let count = if address == 0 {
                    2
                } else {
                    (2 * (u16::from(end.max) + 1) - address).min(60) as u8
                };
                end.session
                    .send_target(cm, now, end.path(address, count), None)?
            }
            Io::Install(_) => {
                end.prepare();
                end.session
                    .install(cm, now, end.path(16, 2), &end.installed)?
            }
            Io::Enable(_) | Io::Disable(_) => {
                let enable = matches!(io, Io::Enable(_));
                let value = (end.control & 65535) | (1 << 30) | if enable { 1 << 31 } else { 0 };
                end.session
                    .send(cm, now, end.capability, 1, Some(&[value]))?
            }
            Io::Clear(_) => end.session.send_target(
                cm,
                now,
                end.path(16, 2),
                Some(&[end.installed[0] & 0x7fff_ffff, end.installed[1]]),
            )?,
            Io::Pending(_) => end.session.send_target(cm, now, end.path(16, 2), None)?,
        };
        Ok(Some(result))
    }
    /// Advances only on the matching configuration response, retaining uncertain state.
    /// # Errors
    /// Rejects corrupt/mismatched responses, occupancy, credits, link state or deadlines.
    pub fn response(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        words: &[u32],
    ) -> Result<(), TunnelError> {
        self.check(cm, now)?;
        let Step::Io(io) = self.step else {
            return Err(TunnelError::Phase(self.phase()));
        };
        self.deadline(now)?;
        let index = io.index();
        let packet = self.ends[index].session.response(cm, now, words)?;
        let result = self.advance(io, packet.data(), now);
        if result.is_err() {
            self.step = Step::Failed;
        }
        self.now = now;
        result
    }
    fn advance(&mut self, io: Io, data: &[u32], now: Duration) -> Result<(), TunnelError> {
        let index = io.index();
        let end = &mut self.ends[index];
        self.step = match io {
            Io::Inspect(_) => {
                if end.protocol {
                    if data[0] & (1 << 31) != 0 {
                        return Err(TunnelError::Occupied);
                    }
                    end.control = data[0];
                } else if (data[0] >> 26) & 15 != 2 {
                    return Err(TunnelError::LinkNotReady);
                }
                Step::Io(Io::Scan(index, if end.protocol { 16 } else { 0 }))
            }
            Io::Scan(_, address) => {
                end.scan(address, data)?;
                let next = if address == 0 {
                    16
                } else {
                    address + data.len() as u16
                };
                if next < 2 * (u16::from(end.max) + 1) {
                    Step::Io(Io::Scan(index, next))
                } else {
                    Step::Io(Io::Install(index))
                }
            }
            Io::Install(_) => {
                if index == 3 {
                    Step::Io(Io::Enable(1))
                } else {
                    Step::Io(Io::Inspect(index + 1))
                }
            }
            Io::Enable(_) => {
                if index == 1 {
                    Step::Io(Io::Enable(3))
                } else {
                    Step::Active
                }
            }
            Io::Disable(_) => {
                self.disabled = now;
                if index == 1 {
                    Step::Io(Io::Disable(3))
                } else {
                    Step::Io(Io::Clear(3))
                }
            }
            Io::Clear(_) => Step::Io(Io::Pending(index)),
            Io::Pending(_) => {
                if data[1] & (1 << 28) != 0 {
                    Step::Io(Io::Pending(index))
                } else if index == 0 {
                    self.quiet = now;
                    Step::Quiet
                } else {
                    Step::Io(Io::Clear(index - 1))
                }
            }
        };
        Ok(())
    }
    fn check(&mut self, cm: &ConfigManager, now: Duration) -> Result<(), TunnelError> {
        if now < self.now {
            return Err(ConfigError::Time.into());
        }
        for (route, lease) in &self.leases {
            cm.check_router_lease(*route, lease)?;
        }
        if !matches!(self.step, Step::Vacant) {
            for end in &mut self.ends {
                end.session.check(cm, now)?;
            }
        }
        Ok(())
    }
    fn deadline(&mut self, now: Duration) -> Result<(), TunnelError> {
        if self
            .started
            .is_some_and(|start| now - start >= Duration::from_secs(1))
        {
            self.step = Step::Failed;
            return Err(TunnelError::Deadline);
        }
        Ok(())
    }
}
