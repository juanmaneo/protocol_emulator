// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded host transport over an owned routing snapshot, not USB4 wire flow control.
//!
//! One credit here reserves one receiver packet slot (up to 256 unpadded bytes). The caller
//! supplies negotiated slot counts and returns a receipt only when that receiver releases
//! its slot, never merely on local transmission completion. USB4 credit packet encoding,
//! counters, shared/dedicated buffer allocation and link retries remain external.
//! Queued plus outstanding packets are bounded globally at construction, at most 256.

use std::collections::{HashMap, VecDeque, hash_map::Entry};
use std::rc::Rc;

use super::packet::TunneledPacket;
use super::{AdapterNumber, HopId, PathState, Usb4Error, Usb4Router};

type Path = (AdapterNumber, HopId);

/// Host queue, credit or lifecycle error; failures leave all transport state unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TransportError {
    /// Underlying routing or allocation validation failed.
    #[error("USB4 route rejected: {0}")]
    Routing(#[from] Usb4Error),
    /// Global packet capacity or per-path receiver slots are outside 1..=256.
    #[error("packet slot count {0} is outside 1..=256")]
    InvalidCapacity(usize),
    /// This path already has an installed receiver-credit contract.
    #[error("credit contract already configured for {0:?}")]
    AlreadyConfigured((AdapterNumber, HopId)),
    /// This path has no receiver-credit contract.
    #[error("credit contract missing for {0:?}")]
    NotConfigured((AdapterNumber, HopId)),
    /// Queued and outstanding packets already occupy the global capacity.
    #[error("bounded host transport is full")]
    Full,
    /// The peer has no free packet slots for this path.
    #[error("receiver credits exhausted for {0:?}")]
    CreditsExhausted((AdapterNumber, HopId)),
    /// A receipt is foreign to this transport or has already been returned.
    #[error("credit receipt is not outstanding on this transport")]
    UnknownReceipt,
    /// A path cannot be released while queued or remotely owned packets remain.
    #[error("path {0:?} still has queued or outstanding packets")]
    Busy((AdapterNumber, HopId)),
}

/// Unforgeable host receipt identifying one remotely occupied packet slot.
///
/// Its identity is local to a transport instance, not an on-wire USB4 identifier.
/// Retain it through transmission until the peer reports release of that slot.
#[derive(Debug)]
pub struct CreditReceipt {
    identity: Rc<()>,
}

/// A routed packet and the receipt that must eventually release its receiver credit.
#[derive(Debug)]
pub struct DispatchedPacket {
    /// Selected egress adapter at enqueue time.
    pub output_adapter: AdapterNumber,
    /// Complete payload with rewritten HopID and HEC.
    pub packet: TunneledPacket,
    /// Return exactly once after receiver buffer release, including an agreed remote discard.
    pub receipt: CreditReceipt,
}

#[derive(Debug)]
struct Flow {
    output: AdapterNumber,
    available: usize,
    queued: VecDeque<TunneledPacket>,
    outstanding: Vec<Rc<()>>,
}

/// Owns routing, admitted packets and receiver-slot credit lifetime for one host model.
///
/// Disabling a path rejects new enqueues but drains previously admitted packets. Release
/// requires the path to be disabled and both its queue and outstanding receipts to be empty.
/// This establishes software lifetime only, not hardware teardown or a spec reuse delay.
#[derive(Debug)]
pub struct Usb4Transport {
    router: Usb4Router,
    flows: HashMap<Path, Flow>,
    capacity: usize,
    occupied: usize,
}

impl Usb4Transport {
    /// Takes ownership of a routing snapshot and a global queued-plus-outstanding packet limit.
    ///
    /// # Errors
    /// Returns `InvalidCapacity` unless `capacity` is in 1..=256.
    pub fn new(router: Usb4Router, capacity: usize) -> Result<Self, TransportError> {
        validate_capacity(capacity)?;
        Ok(Self {
            router,
            flows: HashMap::new(),
            capacity,
            occupied: 0,
        })
    }

    /// Installs a new enabled route using the existing router's capability/allocation checks.
    ///
    /// # Errors
    /// Returns `Routing` on invalid or already allocated input/output paths.
    pub fn install_path(
        &mut self,
        ingress: AdapterNumber,
        input: HopId,
        output: AdapterNumber,
        output_hop: HopId,
    ) -> Result<(), TransportError> {
        self.router
            .install_path(ingress, input, output, output_hop)?;
        Ok(())
    }

    /// Establishes a receiver packet-slot contract on an enabled route; it starts with all slots free.
    ///
    /// # Errors
    /// Returns `InvalidCapacity`, `Routing`, or `AlreadyConfigured`. No allocation is replaced.
    pub fn configure_credits(
        &mut self,
        ingress: AdapterNumber,
        input: HopId,
        slots: usize,
    ) -> Result<(), TransportError> {
        validate_capacity(slots)?;
        let probe = super::TunneledHeader::new(0, input, 1)?;
        let routed = self.router.route_header(ingress, probe)?;
        match self.flows.entry((ingress, input)) {
            Entry::Occupied(_) => Err(TransportError::AlreadyConfigured((ingress, input))),
            Entry::Vacant(entry) => {
                entry.insert(Flow {
                    output: routed.output_adapter,
                    available: slots,
                    queued: VecDeque::new(),
                    outstanding: Vec::new(),
                });
                Ok(())
            }
        }
    }

    /// Admits and copies one complete packet, snapshots its route and rewrites its header.
    ///
    /// Copying a borrowed packet leaves caller ownership intact on backpressure or other errors.
    /// No receiver credit is consumed until dispatch. Payload bytes are never changed.
    ///
    /// # Errors
    /// Returns `Routing`, `NotConfigured`, or `Full` without accepting the packet.
    pub fn enqueue(
        &mut self,
        ingress: AdapterNumber,
        packet: &TunneledPacket,
    ) -> Result<(), TransportError> {
        let routed = self.router.route_header(ingress, packet.header())?;
        let key = (ingress, packet.header().hop_id());
        let flow = self
            .flows
            .get_mut(&key)
            .ok_or(TransportError::NotConfigured(key))?;
        if self.occupied == self.capacity {
            return Err(TransportError::Full);
        }
        let mut queued = packet.clone();
        queued.rewrite_header(routed.header);
        flow.queued.push_back(queued);
        self.occupied += 1;
        Ok(())
    }

    /// Dispatches one queued packet in FIFO order, reserving one receiver slot.
    ///
    /// Returns `None` for an empty queue. Disabled routes still drain admitted packets.
    /// The caller owns scheduling between paths and reliable handoff after dispatch; failed
    /// local sends must retain/retry the returned packet and receipt, not return credit early.
    ///
    /// # Errors
    /// Returns `NotConfigured` or `CreditsExhausted` without removing a queued packet.
    pub fn dispatch(
        &mut self,
        ingress: AdapterNumber,
        input: HopId,
    ) -> Result<Option<DispatchedPacket>, TransportError> {
        let key = (ingress, input);
        let flow = self
            .flows
            .get_mut(&key)
            .ok_or(TransportError::NotConfigured(key))?;
        if flow.queued.is_empty() {
            return Ok(None);
        }
        if flow.available == 0 {
            return Err(TransportError::CreditsExhausted(key));
        }
        Ok(flow.queued.pop_front().map(|packet| {
            let identity = Rc::new(());
            flow.outstanding.push(Rc::clone(&identity));
            flow.available -= 1;
            DispatchedPacket {
                output_adapter: flow.output,
                packet,
                receipt: CreditReceipt { identity },
            }
        }))
    }

    /// Returns one receiver slot and global packet slot after peer-confirmed release.
    ///
    /// # Errors
    /// Returns `UnknownReceipt` for a foreign or already-returned receipt; credits cannot inflate.
    pub fn return_credit(&mut self, receipt: &CreditReceipt) -> Result<(), TransportError> {
        for flow in self.flows.values_mut() {
            if let Some(index) = flow
                .outstanding
                .iter()
                .position(|identity| Rc::ptr_eq(identity, &receipt.identity))
            {
                flow.outstanding.swap_remove(index);
                flow.available += 1;
                self.occupied -= 1;
                return Ok(());
            }
        }
        Err(TransportError::UnknownReceipt)
    }

    /// Changes admission policy; existing queues and outstanding receipts remain owned.
    ///
    /// # Errors
    /// Returns `Routing` if the route does not exist.
    pub fn set_path_state(
        &mut self,
        ingress: AdapterNumber,
        input: HopId,
        state: PathState,
    ) -> Result<(), TransportError> {
        self.router.set_path_state(ingress, input, state)?;
        Ok(())
    }

    /// Cancels only undispatched packets, returning them with their already rewritten headers.
    ///
    /// Outstanding peer buffers are not cancelled or credited by this operation.
    /// # Errors
    /// Returns `NotConfigured` if the path has no credit contract.
    pub fn cancel_queued(
        &mut self,
        ingress: AdapterNumber,
        input: HopId,
    ) -> Result<Vec<TunneledPacket>, TransportError> {
        let key = (ingress, input);
        let flow = self
            .flows
            .get_mut(&key)
            .ok_or(TransportError::NotConfigured(key))?;
        self.occupied -= flow.queued.len();
        Ok(flow.queued.drain(..).collect())
    }

    /// Releases a disabled, fully drained route and its credit contract for later explicit reuse.
    ///
    /// # Errors
    /// Returns `Busy` while any admitted packet remains, or `Routing` if absent/still enabled.
    pub fn release_path(
        &mut self,
        ingress: AdapterNumber,
        input: HopId,
    ) -> Result<(), TransportError> {
        let key = (ingress, input);
        if let Some(flow) = self.flows.get(&key) {
            if !flow.queued.is_empty() || !flow.outstanding.is_empty() {
                return Err(TransportError::Busy(key));
            }
        }
        self.router.release_path(ingress, input)?;
        self.flows.remove(&key);
        Ok(())
    }
}

fn validate_capacity(capacity: usize) -> Result<(), TransportError> {
    if !(1..=256).contains(&capacity) {
        return Err(TransportError::InvalidCapacity(capacity));
    }
    Ok(())
}
