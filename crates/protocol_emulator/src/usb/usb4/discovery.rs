// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded read-only capability discovery through actual configuration transactions.
//! USB4 v2.0 November 2025 §§8.2.1–8.2.2, Tables 8-3, 8-6, 8-7, 8-9 and 8-10.
//! The caller selects an observed router, Lane 0 or non-Lane Adapter. In particular,
//! it must not select Lane 1 of an aggregated Link (§8.2.2). This reader does not unlock
//! ports, assign TopologyIDs, interpret vendor registers or enable protocol adapters.
use super::configuration::{
    ConfigError, ConfigKind, ConfigManager, ConfigPacket, ConfigSpace, ConfigTarget, ConfigTicket,
    TopologyId,
};
use super::{AdapterCapabilities, AdapterNumber, HopId};
use std::time::Duration;

/// Configuration Space whose basic registers and linked capability headers are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryTarget {
    /// USB4 v2 Router Configuration Space; requires the v2 register layout.
    Router,
    /// Lane 0 or non-Lane Adapter selected using actual port topology; Lane 1 is unsupported.
    Adapter(AdapterNumber),
}
impl DiscoveryTarget {
    const fn space(self) -> ConfigSpace {
        match self {
            Self::Router => ConfigSpace::Router,
            Self::Adapter(_) => ConfigSpace::Adapter,
        }
    }
    const fn number(self) -> u8 {
        match self {
            Self::Router => 0,
            Self::Adapter(number) => number.get(),
        }
    }
    const fn basic_count(self) -> u8 {
        match self {
            Self::Router => 5,
            Self::Adapter(_) => 6,
        }
    }
    const fn minimum_capability(self) -> u16 {
        match self {
            Self::Router => 27,
            Self::Adapter(_) => 9,
        }
    }
}

/// One discovered capability header; vendor contents are not interpreted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilityHeader {
    /// Absolute DW address in the selected Configuration Space.
    pub address: u16,
    /// Eight-bit Capability ID.
    pub id: u8,
    /// Vendor-defined subtype for ID 5; absent for other IDs.
    pub vendor: Option<u8>,
    /// Declared total DW length for VSC/VSEC; other capabilities have no generic length.
    pub length: Option<u16>,
    /// Absolute next-header DW address, zero at the end.
    pub next: u16,
}

/// Complete snapshot from one observed router incarnation, not partial discovery output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilitySnapshot {
    target: DiscoveryTarget,
    basic: Vec<u32>,
    headers: Vec<CapabilityHeader>,
}
impl CapabilitySnapshot {
    /// Target whose basic register layout was validated.
    #[must_use]
    pub const fn target(&self) -> DiscoveryTarget {
        self.target
    }
    /// First five Router or six Adapter configuration DWs, in register-address order.
    #[must_use]
    pub fn basic_registers(&self) -> &[u32] {
        &self.basic
    }
    /// Capability headers in linked-list order, bounded to 64 entries.
    #[must_use]
    pub fn headers(&self) -> &[CapabilityHeader] {
        &self.headers
    }
    /// Derives the existing router model's limits from actual ADP_CS_2/ADP_CS_5.
    /// This does not authorize topology connectivity or change hardware registers.
    ///
    /// # Errors
    /// Rejects Router snapshots, unsupported/unknown Adapter Types, inconsistent Host
    /// Interface limits, and limits with no usable tunneled HopID.
    pub fn routing_capabilities(&self) -> Result<AdapterCapabilities, DiscoveryError> {
        if self.target == DiscoveryTarget::Router {
            return Err(DiscoveryError::NotAdapter);
        }
        let kind = self.basic[2] & 0x00ff_ffff;
        let max_input = HopId((self.basic[5] & 127) as u8);
        let max_output = HopId(((self.basic[5] >> 11) & 127) as u8);
        if kind == 2 {
            if max_input != max_output || max_input.get() == 0 {
                return Err(DiscoveryError::Limits);
            }
            return Ok(AdapterCapabilities::HostInterface { max_hop: max_input });
        }
        if kind != 1 && !protocol_type(kind) {
            return Err(DiscoveryError::UnsupportedAdapter(kind));
        }
        if max_input.get() < 8 || max_output.get() < 8 {
            return Err(DiscoveryError::Limits);
        }
        Ok(if kind == 1 {
            AdapterCapabilities::Lane {
                max_input,
                max_output,
            }
        } else {
            AdapterCapabilities::Protocol {
                max_input,
                max_output,
            }
        })
    }
}

/// Observable discovery lifecycle; malformed complete register replies fail closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryState {
    /// No request has been dispatched yet.
    Start,
    /// A next bounded read is ready to dispatch.
    Ready,
    /// Waiting for the outstanding configuration read response.
    Waiting,
    /// All headers and required capability IDs were validated.
    Complete,
    /// A timeout or invalid register layout prevents publishing a snapshot.
    Failed,
}

/// Invalid, unsupported or interrupted read-only discovery.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DiscoveryError {
    /// Underlying configuration transaction failed or changed ownership/incarnation.
    #[error("capability transaction: {0}")]
    Transaction(#[from] ConfigError),
    /// Operation is invalid before a read or after completion/failure.
    #[error("invalid discovery state {0:?}")]
    State(DiscoveryState),
    /// A capability points into basic registers or beyond the Configuration Space.
    #[error("invalid capability address or length")]
    Address,
    /// A capability chain revisits or overlaps a previously read header.
    #[error("cyclic or overlapping capability chain")]
    Cycle,
    /// This bounded reader permits at most 64 capability headers.
    #[error("capability header limit exceeded")]
    Limit,
    /// Required capability ID was not present before the chain terminated.
    #[error("missing required capability {0}")]
    MissingCapability(u8),
    /// The Router's declared USB4 version is not the supported v2 layout.
    #[error("unsupported router USB4 version {0:#x}")]
    Version(u8),
    /// ADP_CS_3 did not identify the requested Adapter.
    #[error("adapter identity differs from requested adapter")]
    AdapterIdentity,
    /// Router snapshots cannot produce Adapter routing limits.
    #[error("not an adapter snapshot")]
    NotAdapter,
    /// Reserved, unsupported or vendor-specific Adapter Type cannot authorize routing.
    #[error("unsupported adapter type {0:#x}")]
    UnsupportedAdapter(u32),
    /// Reported limits cannot represent a usable tunnel or a consistent Host Interface.
    #[error("invalid adapter hop limits")]
    Limits,
}

#[derive(Clone, Copy, Debug)]
enum ReadStep {
    Basic,
    Header(u16),
    Extended(u16, u32),
}
impl ReadStep {
    const fn address(self) -> u16 {
        match self {
            Self::Basic => 0,
            Self::Header(address) => address,
            Self::Extended(address, _) => address + 1,
        }
    }
}
#[derive(Debug)]
enum Phase {
    Start,
    Ready(ReadStep),
    Waiting(ReadStep, ConfigTicket),
    Complete,
    Failed,
}

/// Executes one bounded capability walk using the domain manager's serialized read channel.
#[derive(Debug)]
pub struct CapabilityScan {
    route: TopologyId,
    pub(super) snapshot: CapabilitySnapshot,
    phase: Phase,
    router_lease: ConfigTicket,
    now: Duration,
}
impl CapabilityScan {
    /// Creates a read-only walk; hardware presence/capabilities are not assumed.
    #[must_use]
    pub fn new(route: TopologyId, target: DiscoveryTarget) -> Self {
        Self {
            route,
            snapshot: CapabilitySnapshot {
                target,
                basic: Vec::new(),
                headers: Vec::new(),
            },
            phase: Phase::Start,
            router_lease: ConfigTicket::new(),
            now: Duration::ZERO,
        }
    }
    /// Current state; only Complete exposes a snapshot.
    #[must_use]
    pub const fn state(&self) -> DiscoveryState {
        match self.phase {
            Phase::Start => DiscoveryState::Start,
            Phase::Ready(_) => DiscoveryState::Ready,
            Phase::Waiting(..) => DiscoveryState::Waiting,
            Phase::Complete => DiscoveryState::Complete,
            Phase::Failed => DiscoveryState::Failed,
        }
    }
    /// Publishes only a complete, validated capability walk.
    ///
    /// # Errors
    /// Returns the current state if discovery is incomplete or failed.
    pub fn snapshot(&self) -> Result<&CapabilitySnapshot, DiscoveryError> {
        if self.state() != DiscoveryState::Complete {
            return Err(DiscoveryError::State(self.state()));
        }
        Ok(&self.snapshot)
    }
    /// Sends the next actual read or drives the manager's 10ms bounded retry policy.
    /// Returned DWs must be dispatched to the real transport at `now`.
    ///
    /// # Errors
    /// Returns transaction/state/time errors. Timeout fails the walk. A wrong manager,
    /// cancellation or router replacement never authorizes combining register snapshots.
    pub fn poll(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
    ) -> Result<Option<Vec<u32>>, DiscoveryError> {
        self.check_time(now)?;
        let step = match &self.phase {
            Phase::Start => {
                self.router_lease = cm.router_lease(self.route)?;
                ReadStep::Basic
            }
            Phase::Ready(step) => {
                cm.check_router_lease(self.route, &self.router_lease)?;
                *step
            }
            Phase::Waiting(_, ticket) => {
                cm.check_router_lease(self.route, &self.router_lease)?;
                cm.check_ticket(ticket)?;
                let result = cm.poll(now);
                if result == Err(ConfigError::Timeout) {
                    self.phase = Phase::Failed;
                }
                let words = result?;
                self.now = now;
                return Ok(words);
            }
            _ => return Err(DiscoveryError::State(self.state())),
        };
        let target = self.snapshot.target;
        let count = if matches!(step, ReadStep::Basic) {
            target.basic_count()
        } else {
            1
        };
        let range = ConfigTarget::discovery_registers(
            target.space(),
            target.number(),
            step.address(),
            count,
        );
        let (words, ticket) =
            cm.request_tracked(now, ConfigKind::ReadRequest, self.route, range, &[])?;
        self.phase = Phase::Waiting(step, ticket);
        self.now = now;
        Ok(Some(words))
    }
    /// Accepts only this walk's configuration response. Corrupt/mismatched traffic
    /// retains the request; valid but malformed register contents fail the whole walk.
    ///
    /// # Errors
    /// Returns transaction, layout, cycle, bound, required-capability or state errors.
    pub fn response(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        words: &[u32],
    ) -> Result<(), DiscoveryError> {
        self.check_time(now)?;
        let Phase::Waiting(step, ticket) = &self.phase else {
            return Err(DiscoveryError::State(self.state()));
        };
        let current = *step;
        cm.check_router_lease(self.route, &self.router_lease)?;
        cm.check_ticket(ticket)?;
        let packet = cm.response(now, words)?;
        self.now = now;
        let result = self.apply(current, &packet);
        if result.is_err() {
            self.phase = Phase::Failed;
        }
        result
    }
    fn check_time(&self, now: Duration) -> Result<(), DiscoveryError> {
        if now < self.now {
            Err(ConfigError::Time.into())
        } else {
            Ok(())
        }
    }
    fn apply(&mut self, step: ReadStep, packet: &ConfigPacket) -> Result<(), DiscoveryError> {
        let data = packet.data();
        match step {
            ReadStep::Basic => {
                match self.snapshot.target {
                    DiscoveryTarget::Router if data[4] >> 24 != 0x40 => {
                        return Err(DiscoveryError::Version(data[4].to_be_bytes()[0]));
                    }
                    DiscoveryTarget::Adapter(number)
                        if (data[3] >> 20) & 63 != u32::from(number.get()) =>
                    {
                        return Err(DiscoveryError::AdapterIdentity);
                    }
                    _ => {}
                }
                self.snapshot.basic.extend_from_slice(data);
                self.next(u16::from(data[1].to_le_bytes()[0]))
            }
            ReadStep::Header(address) => {
                let word = data[0];
                let id = word.to_le_bytes()[1];
                if id == 5 && word >> 24 == 0 {
                    if address == 8191 {
                        return Err(DiscoveryError::Address);
                    }
                    self.phase = Phase::Ready(ReadStep::Extended(address, word));
                    return Ok(());
                }
                let length = (id == 5).then_some(u16::from(word.to_be_bytes()[0]));
                self.record(address, word, length, u16::from(word.to_le_bytes()[0]))
            }
            ReadStep::Extended(address, word) => self.record(
                address,
                word,
                Some((data[0] >> 16) as u16),
                (data[0] & 65535) as u16,
            ),
        }
    }
    fn record(
        &mut self,
        address: u16,
        word: u32,
        length: Option<u16>,
        next: u16,
    ) -> Result<(), DiscoveryError> {
        if let Some(size) = length {
            let minimum = if word >> 24 == 0 { 2 } else { 1 };
            if size < minimum || u32::from(address) + u32::from(size) > 8192 {
                return Err(DiscoveryError::Address);
            }
        }
        let end = u32::from(address) + u32::from(length.unwrap_or(1));
        if self.snapshot.headers.iter().any(|prior| {
            u32::from(prior.address) < end
                && u32::from(address)
                    < u32::from(prior.address) + u32::from(prior.length.unwrap_or(1))
        }) {
            return Err(DiscoveryError::Cycle);
        }
        let id = word.to_le_bytes()[1];
        self.snapshot.headers.push(CapabilityHeader {
            address,
            id,
            vendor: (id == 5).then_some(word.to_le_bytes()[2]),
            length,
            next,
        });
        self.next(next)
    }
    fn next(&mut self, address: u16) -> Result<(), DiscoveryError> {
        if address == 0 {
            let required: &[u8] = match self.snapshot.target {
                DiscoveryTarget::Router => &[3],
                DiscoveryTarget::Adapter(_) if self.snapshot.basic[2] & 0x00ff_ffff == 1 => {
                    &[1, 3, 6]
                }
                DiscoveryTarget::Adapter(_)
                    if protocol_type(self.snapshot.basic[2] & 0x00ff_ffff)
                        || self.snapshot.basic[2] & 0x00ff_0000 == 0x00ff_0000 =>
                {
                    &[4]
                }
                _ => &[],
            };
            for id in required {
                if !self.snapshot.headers.iter().any(|header| header.id == *id) {
                    return Err(DiscoveryError::MissingCapability(*id));
                }
            }
            self.phase = Phase::Complete;
            return Ok(());
        }
        if address < self.snapshot.target.minimum_capability() || address > 8191 {
            return Err(DiscoveryError::Address);
        }
        if self.snapshot.headers.iter().any(|header| {
            address >= header.address
                && u32::from(address)
                    < u32::from(header.address) + u32::from(header.length.unwrap_or(1))
        }) {
            return Err(DiscoveryError::Cycle);
        }
        if self.snapshot.headers.len() == 64 {
            return Err(DiscoveryError::Limit);
        }
        self.phase = Phase::Ready(ReadStep::Header(address));
        Ok(())
    }
}

const fn protocol_type(kind: u32) -> bool {
    matches!(
        kind,
        0x100101
            | 0x100102
            | 0x0e0101
            | 0x0e0102
            | 0x0e0103
            | 0x200101
            | 0x200102
            | 0x210101
            | 0x210102
    )
}
