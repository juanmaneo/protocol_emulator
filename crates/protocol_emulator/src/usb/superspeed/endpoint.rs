// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Non-stream SuperSpeed bulk packet/burst engines (USB 3.2 Rev 1.1 §§8.5, 8.6,
//! 8.10–8.11). Link acknowledgements never retire endpoint data. These engines retain
//! data until an ACK TP, independently of link retries and Recovery. They do not run
//! control, interrupt, isochronous, stream, transaction-timeout or enumeration policy.

use super::packet::{DataPayload, HeaderPacket};
use super::port::ReceivedTransfer;
use super::transfer::{Gen1Transfer, TransferError};
use std::collections::VecDeque;

/// Direction relative to the device, not the local link transmitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointDirection {
    /// Host to device.
    Out,
    /// Device to host.
    In,
}

/// Validated non-stream bulk endpoint identity and descriptor burst limit.
/// SuperSpeed bulk maximum packet size is 1024 bytes (§9.6.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BulkEndpointConfig {
    route: u32,
    device: u8,
    endpoint: u8,
    direction: EndpointDirection,
    max_burst: u8,
}

/// Configuration, peer protocol or bounded-queue failure. Errors do not consume data.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EndpointError {
    /// A route, device, endpoint or burst field cannot represent a bulk endpoint.
    #[error("invalid bulk endpoint configuration")]
    Configuration,
    /// Packet type/subtype or a defined field is invalid for this operation.
    #[error("packet is not a supported non-stream bulk transaction")]
    Packet,
    /// Device address, endpoint number or direction differs from this endpoint.
    #[error("packet addresses another endpoint")]
    Address,
    /// Endpoint sequence is not within the transmitted window or is not expected.
    #[error("unexpected endpoint sequence {0}")]
    Sequence(u8),
    /// NumP or supplied buffer availability exceeds the endpoint burst limit.
    #[error("packet buffer count {0} exceeds endpoint burst limit")]
    Buffers(u8),
    /// All retained/queued data slots are occupied.
    #[error("bulk endpoint queue is full")]
    QueueFull,
    /// Only the host may resume OUT without ERDY; only a device sends ERDY.
    #[error("operation is invalid for this endpoint direction")]
    Direction,
    /// A device cannot send ERDY unless flow controlled.
    #[error("endpoint is not flow controlled")]
    NotFlowControlled,
    /// A device must receive the endpoint ACK for its last DP before sending NRDY/ERDY.
    #[error("endpoint still has unacknowledged data")]
    Outstanding,
    /// An IN NRDY requires an active host request, not a completed or paused burst.
    #[error("endpoint has no active IN request")]
    NotRequested,
    /// Link packet association failed; original cause is retained.
    #[error("bulk packet association: {0}")]
    Transfer(#[from] TransferError),
}

impl BulkEndpointConfig {
    /// Creates a non-stream bulk endpoint. `max_burst` is bMaxBurst + 1, not its
    /// descriptor encoding. `route` is used only on host-originated headers.
    ///
    /// # Errors
    /// Returns `Configuration` unless route fits 20 bits, device fits 7 bits,
    /// endpoint is 1..=15 and max_burst is 1..=16.
    pub const fn new(
        route: u32,
        device: u8,
        endpoint: u8,
        direction: EndpointDirection,
        max_burst: u8,
    ) -> Result<Self, EndpointError> {
        if route > 0x000f_ffff
            || device > 127
            || endpoint == 0
            || endpoint > 15
            || max_burst == 0
            || max_burst > 16
        {
            return Err(EndpointError::Configuration);
        }
        Ok(Self {
            route,
            device,
            endpoint,
            direction,
            max_burst,
        })
    }

    fn information(self, word1: u32, host_originated: bool) -> [u8; 12] {
        let mut information = [0; 12];
        let route = if host_originated { self.route } else { 0 };
        let word0 = (route << 5) | (u32::from(self.device) << 25);
        information[..4].copy_from_slice(&word0.to_le_bytes());
        let direction_bit = u32::from(self.direction == EndpointDirection::In) << 7;
        information[4..8].copy_from_slice(
            &(word1 | direction_bit | (u32::from(self.endpoint) << 8)).to_le_bytes(),
        );
        information
    }

    fn validate(self, header: HeaderPacket, kind: u8) -> Result<(), EndpointError> {
        let info = header.information();
        if info[0] & 31 != kind {
            return Err(EndpointError::Packet);
        }
        let device = info[3] >> 1;
        let direction = info[4] & 0x80 != 0;
        if device != self.device
            || info[5] & 15 != self.endpoint
            || direction != (self.direction == EndpointDirection::In)
        {
            return Err(EndpointError::Address);
        }
        Ok(())
    }

    const fn buffers(self, count: u8) -> Result<(), EndpointError> {
        if count > self.max_burst {
            return Err(EndpointError::Buffers(count));
        }
        Ok(())
    }

    fn transaction(self, word1: u32) -> Gen1Transfer {
        Gen1Transfer::endpoint(
            self.information(word1, self.direction == EndpointDirection::In),
            None,
        )
    }

    fn ack(self, sequence: u8, buffers: u8, retry: bool, host_error: bool) -> Gen1Transfer {
        self.transaction(
            1 | (u32::from(retry) << 6)
                | (u32::from(host_error) << 15)
                | (u32::from(buffers) << 16)
                | (u32::from(sequence) << 21),
        )
    }
}

#[derive(Debug)]
struct RetainedData {
    sequence: u8,
    payload: DataPayload,
    sent: bool,
    ends_burst: bool,
}

/// Endpoint transmitter with at most max_burst retained and queued DPs.
/// Returned transfers must be submitted in order to the link, once each. Replays
/// caused by link LBAD are the link's responsibility; endpoint retries use ACK.rty.
#[derive(Debug)]
pub struct BulkSender {
    config: BulkEndpointConfig,
    pending: VecDeque<RetainedData>,
    next: u8,
    allowance: u8,
    flow_controlled: bool,
    burst_ended: bool,
}

impl BulkSender {
    /// Starts at endpoint sequence zero with no grant. An IN endpoint needs an ACK;
    /// a host may call `resume_out` for the initial or a resumed OUT burst.
    #[must_use]
    pub const fn new(config: BulkEndpointConfig) -> Self {
        Self {
            config,
            pending: VecDeque::new(),
            next: 0,
            allowance: 0,
            flow_controlled: false,
            burst_ended: false,
        }
    }

    /// Copies one packet into bounded retention, including zero-length short packets.
    ///
    /// # Errors
    /// Returns `QueueFull` or the original payload length error; sequence is unchanged.
    pub fn enqueue(&mut self, bytes: &[u8]) -> Result<(), EndpointError> {
        if self.pending.len() == usize::from(self.config.max_burst) {
            return Err(EndpointError::QueueFull);
        }
        let payload = DataPayload::new(bytes).map_err(TransferError::from)?;
        self.pending.push_back(RetainedData {
            sequence: self.next,
            payload,
            sent: false,
            ends_burst: false,
        });
        self.next = (self.next + 1) & 31;
        Ok(())
    }

    /// Reinitializes host OUT burst credit to max_burst, less still-outstanding DPs
    /// (§8.10.2.1). This explicitly represents host scheduling, not a fake ERDY.
    ///
    /// # Errors
    /// Returns `Direction` on an IN endpoint.
    pub fn resume_out(&mut self) -> Result<(), EndpointError> {
        if self.config.direction != EndpointDirection::Out {
            return Err(EndpointError::Direction);
        }
        self.allowance = self.config.max_burst.saturating_sub(self.sent_count());
        self.flow_controlled = false;
        self.burst_ended = false;
        Ok(())
    }

    /// Processes ACK, NRDY or ERDY from the receiver. ACKs retire a transmitted prefix;
    /// retries retain all packets from SeqNum onward and resend them under the new NumP.
    /// ERDY outside flow control is ignored (§8.10.1). Returns packets newly retired.
    ///
    /// # Errors
    /// Returns packet/address/sequence/NumP errors before mutating the endpoint.
    pub fn transaction(&mut self, header: HeaderPacket) -> Result<usize, EndpointError> {
        self.config.validate(header, 4)?;
        if header.control().deferred() {
            return Err(EndpointError::Packet);
        }
        let info = header.information();
        match info[4] & 15 {
            1 => self.acknowledge(header),
            2 if self.config.direction == EndpointDirection::Out => {
                self.flow_controlled = true;
                self.allowance = 0;
                // NRDY did not accept the unacknowledged OUT DPs. A resumed burst
                // starts at the last endpoint-acknowledged sequence, not after them.
                for data in &mut self.pending {
                    data.sent = false;
                }
                Ok(0)
            }
            3 if self.config.direction == EndpointDirection::Out => {
                let buffers = info[6] & 31;
                self.config.buffers(buffers)?;
                if self.flow_controlled {
                    self.allowance = buffers.saturating_sub(self.sent_count());
                    self.flow_controlled = false;
                    self.burst_ended = false;
                }
                Ok(0)
            }
            _ => Err(EndpointError::Packet),
        }
    }

    /// Schedules one new or endpoint-retried DP. EOB is supplied for each attempt
    /// because a device must re-evaluate it on retry (§8.6). Short/EOB packets end
    /// this burst; subsequent data needs a new ACK or explicit host OUT scheduling.
    ///
    /// # Errors
    /// Returns `Direction` for EOB on OUT. Backpressure returns `None` without consuming data.
    pub fn next_packet(
        &mut self,
        end_of_burst: bool,
    ) -> Result<Option<Gen1Transfer>, EndpointError> {
        if end_of_burst && self.config.direction == EndpointDirection::Out {
            return Err(EndpointError::Direction);
        }
        if self.allowance == 0 || self.flow_controlled || self.burst_ended {
            return Ok(None);
        }
        let Some(data) = self.pending.iter_mut().find(|value| !value.sent) else {
            return Ok(None);
        };
        // DataPayload bounds this length to 1024, which fits the wire's u16.
        let length = data.payload.bytes().len() as u16;
        let information = self.config.information(
            u32::from(data.sequence) | (u32::from(end_of_burst) << 6),
            self.config.direction == EndpointDirection::Out,
        );
        let transfer = Gen1Transfer::endpoint(information, Some(data.payload.clone()));
        data.sent = true;
        self.allowance -= 1;
        data.ends_burst = length < 1024 || end_of_burst;
        self.burst_ended = data.ends_burst;
        if end_of_burst {
            self.flow_controlled = true;
        }
        Ok(Some(transfer))
    }

    /// Builds device IN NRDY when the application cannot provide a DP for the active
    /// host request (§§8.5.2, 8.10.1). The caller decides readiness and enforces the
    /// transaction response deadline. Queued data is retained, not discarded.
    ///
    /// # Errors
    /// Returns `Direction`, `Outstanding` or `NotRequested` without changing the grant.
    pub fn not_ready_in(&mut self) -> Result<Gen1Transfer, EndpointError> {
        if self.config.direction != EndpointDirection::In {
            return Err(EndpointError::Direction);
        }
        if self.sent_count() != 0 {
            return Err(EndpointError::Outstanding);
        }
        if self.allowance == 0 {
            return Err(EndpointError::NotRequested);
        }
        let transfer = Gen1Transfer::endpoint(self.config.information(2, false), None);
        self.allowance = 0;
        self.flow_controlled = true;
        Ok(transfer)
    }

    /// Builds device IN ERDY after an NRDY/EOB flow-control condition. No data may be
    /// sent until the host supplies a new ACK grant.
    ///
    /// # Errors
    /// Returns `Direction`, `NotFlowControlled`, `Outstanding` or `Buffers` (including zero).
    pub fn ready_in(&mut self, buffers: u8) -> Result<Gen1Transfer, EndpointError> {
        if self.config.direction != EndpointDirection::In {
            return Err(EndpointError::Direction);
        }
        if !self.flow_controlled {
            return Err(EndpointError::NotFlowControlled);
        }
        if self.sent_count() != 0 {
            return Err(EndpointError::Outstanding);
        }
        self.config.buffers(buffers)?;
        if buffers == 0 {
            return Err(EndpointError::Buffers(buffers));
        }
        // ERDY originates at the device, unlike the ACKs received by an IN sender.
        let information = self
            .config
            .information(3 | (u32::from(buffers) << 16), false);
        let transfer = Gen1Transfer::endpoint(information, None);
        self.flow_controlled = false;
        self.burst_ended = false;
        Ok(transfer)
    }

    /// Returns data packets retained until endpoint ACK, including unsent packets.
    #[must_use]
    pub fn retained(&self) -> usize {
        self.pending.len()
    }

    fn sent_count(&self) -> u8 {
        // The entire queue is bounded by max_burst <= 16.
        self.pending.iter().filter(|value| value.sent).count() as u8
    }

    fn acknowledge(&mut self, header: HeaderPacket) -> Result<usize, EndpointError> {
        let info = header.information();
        let sequence = (info[6] >> 5) | ((info[7] & 3) << 3);
        let buffers = info[6] & 31;
        self.config.buffers(buffers)?;
        let retry = info[4] & 0x40 != 0;
        if info[5] & 0x80 != 0 && (self.config.direction != EndpointDirection::In || !retry) {
            return Err(EndpointError::Packet);
        }
        let first = self.pending.front().map_or(self.next, |data| data.sequence);
        let retired = usize::from(sequence.wrapping_sub(first) & 31);
        if retired > usize::from(self.sent_count()) {
            return Err(EndpointError::Sequence(sequence));
        }
        self.pending.drain(..retired);
        if retry {
            for data in &mut self.pending {
                data.sent = false;
            }
        }
        self.allowance = buffers.saturating_sub(self.sent_count());
        self.flow_controlled = buffers == 0
            && (self.config.direction == EndpointDirection::Out || self.flow_controlled);
        self.burst_ended = self.pending.iter().any(|data| data.sent && data.ends_burst);
        Ok(retired)
    }
}

/// One receiver decision. Only `data` is deliverable to the application; every
/// response is a protocol TP to enqueue on the link, never an LGOOD substitute.
#[derive(Debug, PartialEq, Eq)]
pub struct BulkReception {
    /// Accepted application bytes; absent on retry or unavailable-buffer responses.
    pub data: Option<DataPayload>,
    /// ACK or NRDY to serialize through the link.
    pub response: Gen1Transfer,
    /// A successfully received short packet completed the current transfer.
    pub transfer_complete: bool,
}

/// Receiver sequencing and flow-control responses for one non-stream bulk endpoint.
#[derive(Debug)]
pub struct BulkReceiver {
    config: BulkEndpointConfig,
    next: u8,
    flow_controlled: bool,
    last_buffers: u8,
}

impl BulkReceiver {
    /// Starts at sequence zero. Link Recovery must not recreate this engine.
    #[must_use]
    pub const fn new(config: BulkEndpointConfig) -> Self {
        Self {
            config,
            next: 0,
            flow_controlled: false,
            last_buffers: 0,
        }
    }

    /// Builds an initial or resumed host IN ACK grant at the next expected sequence.
    /// The caller reserves the advertised storage before submitting this TP to the link.
    ///
    /// # Errors
    /// Returns `Direction` for OUT or `Buffers` for zero/excess storage.
    pub fn request_in(&mut self, buffers: u8) -> Result<Gen1Transfer, EndpointError> {
        if self.config.direction != EndpointDirection::In {
            return Err(EndpointError::Direction);
        }
        self.config.buffers(buffers)?;
        if buffers == 0 {
            return Err(EndpointError::Buffers(buffers));
        }
        let transfer = self.config.ack(self.next, buffers, false, false);
        self.last_buffers = buffers;
        self.flow_controlled = false;
        Ok(transfer)
    }

    /// Processes device IN NRDY/ERDY. A solicited ERDY returns its informative NumP
    /// hint; unsolicited ERDY is ignored (§8.10.1). NRDY records flow control and
    /// returns `None`. No TP is generated: the host decides when to `request_in`,
    /// and may resume even without ERDY. Endpoint sequence is unchanged.
    ///
    /// # Errors
    /// Returns `Direction` for OUT, or packet/address/NumP errors without mutation.
    pub fn transaction(&mut self, header: HeaderPacket) -> Result<Option<u8>, EndpointError> {
        if self.config.direction != EndpointDirection::In {
            return Err(EndpointError::Direction);
        }
        self.config.validate(header, 4)?;
        if header.control().deferred() {
            return Err(EndpointError::Packet);
        }
        let info = header.information();
        match info[4] & 15 {
            2 => {
                self.flow_controlled = true;
                self.last_buffers = 0;
                Ok(None)
            }
            3 => {
                let buffers = info[6] & 31;
                self.config.buffers(buffers)?;
                if self.flow_controlled {
                    self.flow_controlled = false;
                    Ok(Some(buffers))
                } else {
                    Ok(None)
                }
            }
            _ => Err(EndpointError::Packet),
        }
    }

    /// Processes a link-accepted DP, including a rejected/corrupt DPP. `buffers` is
    /// free packet storage including this packet (0..=max_burst). Host IN short/EOB
    /// responses request zero packets; no automatic next application transfer is assumed.
    /// Invalid DPHs return an error: discard them without a TP (§8.11).
    ///
    /// # Errors
    /// Returns invalid packet/address/sequence/NumP or association failures without
    /// advancing sequence. Deferred and SETUP DPHs require other protocol policy.
    pub fn receive(
        &mut self,
        delivery: &ReceivedTransfer,
        buffers: u8,
    ) -> Result<BulkReception, EndpointError> {
        self.config.buffers(buffers)?;
        let header = match delivery {
            ReceivedTransfer::Packet(transfer) => transfer.header(),
            ReceivedTransfer::Rejected { header, .. } => *header,
        };
        self.config.validate(header, 8)?;
        let info = header.information();
        let sequence = info[4] & 31;
        if sequence != self.next {
            return Err(EndpointError::Sequence(sequence));
        }
        let length = u16::from_le_bytes([info[6], info[7]]);
        if header.control().deferred()
            || info[5] & 0x80 != 0
            || length > 1024
            || (self.config.direction == EndpointDirection::Out && info[4] & 0x40 != 0)
        {
            return Err(EndpointError::Packet);
        }
        if buffers == 0 {
            let response = if self.config.direction == EndpointDirection::Out {
                self.config.transaction(2)
            } else {
                self.config.ack(self.next, 1, true, true)
            };
            self.flow_controlled = self.config.direction == EndpointDirection::Out;
            self.last_buffers = if self.flow_controlled { 0 } else { 1 };
            return Ok(BulkReception {
                data: None,
                response,
                transfer_complete: false,
            });
        }
        let data = match delivery {
            ReceivedTransfer::Packet(transfer) => transfer.payload(),
            ReceivedTransfer::Rejected { .. } => None,
        };
        let Some(payload) = data else {
            let retry_buffers = self.grant_count(buffers, true);
            self.last_buffers = retry_buffers;
            self.flow_controlled = retry_buffers == 0;
            return Ok(BulkReception {
                data: None,
                response: self.config.ack(self.next, retry_buffers, true, false),
                transfer_complete: false,
            });
        };
        let complete = length < 1024;
        let eob = info[4] & 0x40 != 0;
        let remaining = if self.config.direction == EndpointDirection::In && (complete || eob) {
            0
        } else {
            self.grant_count(buffers - 1, false)
        };
        let next = (self.next + 1) & 31;
        let response = self.config.ack(next, remaining, false, false);
        self.next = next;
        self.last_buffers = remaining;
        self.flow_controlled = remaining == 0;
        Ok(BulkReception {
            data: Some(payload.clone()),
            response,
            transfer_complete: complete,
        })
    }

    /// Builds device OUT ERDY after storage becomes available. The caller sends it
    /// only when its application is ready; the host may also resume without ERDY.
    ///
    /// # Errors
    /// Returns `Direction`, `NotFlowControlled` or `Buffers` (including zero).
    pub fn ready(&mut self, buffers: u8) -> Result<Gen1Transfer, EndpointError> {
        if self.config.direction != EndpointDirection::Out {
            return Err(EndpointError::Direction);
        }
        if !self.flow_controlled {
            return Err(EndpointError::NotFlowControlled);
        }
        self.config.buffers(buffers)?;
        if buffers == 0 {
            return Err(EndpointError::Buffers(buffers));
        }
        let transfer = self.config.transaction(3 | (u32::from(buffers) << 16));
        self.last_buffers = buffers;
        self.flow_controlled = false;
        Ok(transfer)
    }

    fn grant_count(&self, requested: u8, retry: bool) -> u8 {
        // A nonzero NumP may decrease by at most one, except host retry ACKs
        // (§8.10.2.1). If storage shrank further, stop rather than over-advertise.
        if requested < self.last_buffers.saturating_sub(1)
            && !(retry && self.config.direction == EndpointDirection::In)
        {
            0
        } else {
            requested
        }
    }
}
