// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Wire credit counters and bounded dedicated buffering, USB4 v2.0 November 2025
//! §§5.3.2.1–5.3.2.3. Not the host receipt accounting in `transport`.
//!
//! Each egress object is one logical link. Calls to `transmit` mean actual completed
//! dispatch, not enqueue: PCC/SCC must not include queued packets. The caller provides
//! CL state, schedules grants at tCredits <=200us and sync at tSync <=64ms, and obeys
//! header gaps and arbitration (§§5.1.5, 5.3.3, Table 5-16). No wall-clock or PHY is
//! inferred. Disabling gates future packets immediately; hardware pending-packet drain,
//! tTeardown and safe HopID reuse remain external (§5.4).

use super::HopId;
use super::packet::TunneledPacket;
use super::wire::{self, CreditGrantRecord, CreditSync, CreditTarget, WireError};
use std::collections::VecDeque;

/// The logical link's transport permission, Table 5-11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// CL0; normal packets and sync packets may be dispatched.
    Active,
    /// Caller must wake the physical link before transmitting normal packets.
    LowPower,
    /// No traffic can be sent to the logical layer.
    Inactive,
}

/// EFC/ESE flags and the four schemes in Table 5-15.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowControl {
    /// No credit consumption; only suitable protocol paths may use this.
    Disabled,
    /// Requires only path credits.
    Dedicated,
    /// Requires only shared credits.
    Shared,
    /// Requires both path and shared credits, consumed together.
    RestrictedShared,
}

impl FlowControl {
    const fn dedicated(self) -> bool {
        matches!(self, Self::Dedicated | Self::RestrictedShared)
    }
    const fn shared(self) -> bool {
        matches!(self, Self::Shared | Self::RestrictedShared)
    }
}

/// Configuration, credit or packet failure. Credit failures leave counters unchanged.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CreditError {
    /// Hardware link state does not allow this operation.
    #[error("link is not active")]
    LinkNotActive,
    /// An enabled path already occupies this HopID.
    #[error("path {0} is already configured")]
    AlreadyConfigured(u8),
    /// Path is absent or disabled.
    #[error("path {0} is not enabled")]
    DisabledPath(u8),
    /// Lane HopIDs 1–7 are reserved for non-flow-controlled link functions.
    #[error("invalid flow control scheme for lane HopID {0}")]
    Scheme(u8),
    /// Modulo-256 difference is not in the permitted 1..128 half-window.
    #[error("insufficient wire credits")]
    Exhausted,
    /// Dedicated storage allocation must fit the unambiguous counter window.
    #[error("dedicated buffer allocation {0} is not in 1..128")]
    Allocation(u8),
    /// Packet belongs to another path.
    #[error("packet does not address this ingress path")]
    WrongPath,
    /// A sync packet addresses another counter.
    #[error("credit sync does not address this ingress path")]
    WrongSync,
    /// Complete transport packet could not be decoded.
    #[error("wire packet: {0}")]
    Wire(#[from] WireError),
}

#[derive(Clone, Copy, Debug)]
struct Path {
    scheme: FlowControl,
    enabled: bool,
    consumed: u8,
    limit: u8,
}

/// Wire credit state for all 128 HopIDs of one egress Lane Adapter.
#[derive(Debug)]
pub struct WireEgress {
    paths: [Option<Path>; 128],
    shared_consumed: u8,
    shared_limit: u8,
    state: LinkState,
}

impl WireEgress {
    /// Starts with no configured paths; the caller supplies the physical link state.
    #[must_use]
    pub const fn new(state: LinkState) -> Self {
        Self {
            paths: [None; 128],
            shared_consumed: 0,
            shared_limit: 0,
            state,
        }
    }

    /// Applies the externally established link state without resetting credit counters.
    pub const fn set_link_state(&mut self, state: LinkState) {
        self.state = state;
    }

    /// Sets up/enables a fresh path and initializes its counters to zero.
    /// Reuse of a disabled HopID requires the caller's completed hardware teardown.
    ///
    /// # Errors
    /// Returns `AlreadyConfigured` or `Scheme`; path zero must be dedicated and
    /// lane-management HopIDs 1..=7 must be non-flow-controlled.
    pub fn configure_path(&mut self, hop: HopId, scheme: FlowControl) -> Result<(), CreditError> {
        let index = usize::from(hop.get());
        if self.paths[index].is_some_and(|path| path.enabled) {
            return Err(CreditError::AlreadyConfigured(hop.get()));
        }
        if (hop.get() == 0 && scheme != FlowControl::Dedicated)
            || ((1..=7).contains(&hop.get()) && scheme != FlowControl::Disabled)
        {
            return Err(CreditError::Scheme(hop.get()));
        }
        if scheme.shared() && !self.has_shared() {
            self.shared_consumed = 0;
            self.shared_limit = 0;
        }
        self.paths[index] = Some(Path {
            scheme,
            enabled: true,
            consumed: 0,
            limit: 0,
        });
        Ok(())
    }

    /// Clears Valid and ignores subsequent path grants. If other shared paths remain,
    /// returns the shared sync required by §5.4.1; dispatch it when the link permits.
    ///
    /// # Errors
    /// Returns `DisabledPath` if this path is not enabled.
    pub fn disable_path(&mut self, hop: HopId) -> Result<Option<CreditSync>, CreditError> {
        let path = self.paths[usize::from(hop.get())]
            .as_mut()
            .filter(|path| path.enabled)
            .ok_or(CreditError::DisabledPath(hop.get()))?;
        path.enabled = false;
        let was_shared = path.scheme.shared();
        Ok((was_shared && self.has_shared()).then_some(CreditSync {
            target: CreditTarget::Shared,
            consumed: self.shared_consumed,
        }))
    }

    /// Applies an already ECC-validated absolute credit limit. Returns false for stale,
    /// disabled or non-flow-controlled targets, which must be ignored, not accumulated.
    #[must_use]
    pub fn grant(&mut self, record: CreditGrantRecord) -> bool {
        match record.target {
            CreditTarget::Path(hop) => {
                if let Some(path) = self.paths[usize::from(hop.get())]
                    .as_mut()
                    .filter(|path| path.enabled && path.scheme.dedicated())
                {
                    path.limit = record.credits;
                    true
                } else {
                    false
                }
            }
            CreditTarget::Shared => {
                if !self.has_shared() {
                    return false;
                }
                self.shared_limit = record.credits;
                true
            }
        }
    }

    /// Dispatches one complete wire packet and consumes its required credits atomically.
    /// On failure, neither path nor shared counter is modified.
    ///
    /// # Errors
    /// Returns `LinkNotActive` (wake is external), `Scheme` for lane-management
    /// HopIDs, `DisabledPath` or `Exhausted`.
    pub fn transmit(&mut self, packet: &TunneledPacket) -> Result<Vec<u32>, CreditError> {
        if self.state != LinkState::Active {
            return Err(CreditError::LinkNotActive);
        }
        let hop = packet.header().hop_id();
        if hop.get() < 8 {
            return Err(CreditError::Scheme(hop.get()));
        }
        let path = self.paths[usize::from(hop.get())]
            .as_mut()
            .filter(|path| path.enabled)
            .ok_or(CreditError::DisabledPath(hop.get()))?;
        if (path.scheme.dedicated() && !available(path.limit, path.consumed))
            || (path.scheme.shared() && !available(self.shared_limit, self.shared_consumed))
        {
            return Err(CreditError::Exhausted);
        }
        if path.scheme.dedicated() {
            path.consumed = path.consumed.wrapping_add(1);
        }
        if path.scheme.shared() {
            self.shared_consumed = self.shared_consumed.wrapping_add(1);
        }
        Ok(wire::encode_tunneled(packet))
    }

    /// Snapshots sync packets for all currently enabled flow-controlled counters.
    /// No counters reset across low-power entry or recoverable link errors.
    ///
    /// # Errors
    /// Returns `LinkNotActive` in Low Power/Inactive, where sync transmission is forbidden.
    pub fn sync_packets(&self) -> Result<Vec<CreditSync>, CreditError> {
        if self.state != LinkState::Active {
            return Err(CreditError::LinkNotActive);
        }
        let mut packets = Vec::new();
        for (index, path) in self.paths.iter().enumerate() {
            if let Some(active) = path.filter(|entry| entry.enabled && entry.scheme.dedicated()) {
                packets.push(CreditSync {
                    target: CreditTarget::Path(HopId(index.to_le_bytes()[0])),
                    consumed: active.consumed,
                });
            }
        }
        if self.has_shared() {
            packets.push(CreditSync {
                target: CreditTarget::Shared,
                consumed: self.shared_consumed,
            });
        }
        Ok(packets)
    }

    fn has_shared(&self) -> bool {
        self.paths
            .iter()
            .flatten()
            .any(|path| path.enabled && path.scheme.shared())
    }
}

/// One dedicated ingress path, with real bounded packet storage and PCR/PCA counters.
/// Packets lost before arrival do not consume PCR; a later wire sync repairs that loss.
#[derive(Debug)]
pub struct DedicatedIngress {
    hop: HopId,
    capacity: u8,
    packets: VecDeque<TunneledPacket>,
    received: u8,
    allocated: u8,
}

impl DedicatedIngress {
    /// Allocates at most 127 maximum-size packet slots, independent of actual packet length.
    ///
    /// # Errors
    /// Returns `Allocation` outside 1..=127, or `Scheme` for lane-management HopIDs 0..=7.
    /// The control path needs its own Control Packet parser and is not represented here.
    pub fn new(hop: HopId, capacity: u8) -> Result<Self, CreditError> {
        if capacity == 0 || capacity >= 128 {
            return Err(CreditError::Allocation(capacity));
        }
        if hop.get() < 8 {
            return Err(CreditError::Scheme(hop.get()));
        }
        Ok(Self {
            hop,
            capacity,
            packets: VecDeque::with_capacity(usize::from(capacity)),
            received: 0,
            allocated: capacity,
        })
    }

    /// Returns the current absolute allocation for initial/periodic wire advertisement.
    #[must_use]
    pub const fn grant(&self) -> CreditGrantRecord {
        CreditGrantRecord {
            target: CreditTarget::Path(self.hop),
            credits: self.allocated,
        }
    }

    /// Decodes and buffers a complete packet; corrupt, wrong-path and overflowing packets
    /// leave both storage and credit state unchanged (§5.3.2.1.2).
    ///
    /// # Errors
    /// Returns `Wire`, `WrongPath` or `Exhausted`.
    pub fn receive(&mut self, dwords: &[u32]) -> Result<(), CreditError> {
        let packet = wire::decode_tunneled(dwords)?;
        if packet.header().hop_id() != self.hop {
            return Err(CreditError::WrongPath);
        }
        if self.packets.len() == usize::from(self.capacity) {
            return Err(CreditError::Exhausted);
        }
        self.packets.push_back(packet);
        self.received = self.received.wrapping_add(1);
        Ok(())
    }

    /// Dequeues a whole packet and makes one additional credit available for advertisement.
    #[must_use]
    pub fn dequeue(&mut self) -> Option<TunneledPacket> {
        let packet = self.packets.pop_front()?;
        self.allocated = self.allocated.wrapping_add(1);
        Some(packet)
    }

    /// Applies an ECC-validated, in-order Path Credit Sync using the §5.3.2.1.2 equation.
    /// The sync must follow all packets it counts on this same link; no buffer is fabricated.
    ///
    /// # Errors
    /// Returns `WrongSync` without changing counters if another path/pool is addressed.
    pub fn synchronize(&mut self, sync: CreditSync) -> Result<(), CreditError> {
        if sync.target != CreditTarget::Path(self.hop) {
            return Err(CreditError::WrongSync);
        }
        self.allocated = self
            .allocated
            .wrapping_add(sync.consumed.wrapping_sub(self.received));
        self.received = sync.consumed;
        Ok(())
    }
}

const fn available(limit: u8, consumed: u8) -> bool {
    let distance = limit.wrapping_sub(consumed);
    distance > 0 && distance < 128
}
