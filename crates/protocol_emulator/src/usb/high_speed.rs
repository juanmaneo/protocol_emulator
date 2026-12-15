// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Packet-level USB 2.0 High-Speed bulk, interrupt and isochronous transfers.
//!
//! Endpoint and device models cover DATA toggles where required, bounded buffering and transaction
//! handshakes. Bulk transfers include NAK, NYET and PING flow control; interrupt and isochronous
//! transfers model caller-scheduled transactions with the USB 2.0 high-bandwidth PID sequences. The
//! host also performs packet-level
//! endpoint-zero enumeration. Hosts can opt into a retry limit for bulk transfers. Periodic host
//! transfers use caller-supplied microframe ordinals; the High-Speed PHY is not modeled.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroUsize;

use super::{
    Address, DataPid, Endpoint, EndpointDirection, EndpointTransferType, HandshakePid, PacketError,
    PacketKind, TokenPid, UsbPacket,
};

/// Maximum packet size for a USB 2.0 High-Speed bulk endpoint, in bytes.
pub const HIGH_SPEED_BULK_MAX_PACKET_SIZE: usize = 512;
/// Maximum packet size for one USB 2.0 High-Speed interrupt transaction, in bytes.
pub const HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE: usize = 1024;
/// Maximum packet size for one USB 2.0 High-Speed isochronous transaction, in bytes.
pub const HIGH_SPEED_ISOCHRONOUS_MAX_PACKET_SIZE: usize = 1024;

/// Reports invalid packets or endpoint configuration in the High-Speed bulk OUT model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HighSpeedBulkOutError {
    /// The receive buffer must hold at least one packet.
    #[error("High-Speed bulk OUT buffer capacity must be nonzero")]
    InvalidBufferCapacity,
    /// The endpoint received a packet other than a PING token.
    #[error("expected a High-Speed PING token")]
    NotPingToken,
    /// The endpoint received a packet other than DATA0 or DATA1.
    #[error("expected a High-Speed DATA0 or DATA1 packet")]
    NotDataPacket,
    /// The packet uses a data PID that is not valid for bulk OUT.
    #[error("data PID {0:?} is not valid for High-Speed bulk OUT")]
    UnsupportedDataPid(DataPid),
    /// A received payload exceeds the High-Speed bulk maximum packet size.
    #[error("payload length {length} exceeds High-Speed bulk maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
}

const fn validate_buffer_capacity(buffer_capacity: usize) -> Result<(), HighSpeedBulkOutError> {
    if buffer_capacity == 0 {
        Err(HighSpeedBulkOutError::InvalidBufferCapacity)
    } else {
        Ok(())
    }
}

/// Models a High-Speed bulk OUT endpoint with a bounded receive queue.
///
/// The first accepted packet uses DATA0. An accepted packet fills one queue slot and advances the
/// expected toggle. If that packet fills the queue, the endpoint replies NYET: the packet was
/// accepted, but the host must PING before sending more data. PING receives ACK when a slot is free,
/// NAK when the queue is full, and STALL while halted. Repeated packets using the previous toggle
/// are ACKed but are not queued again.
#[derive(Debug)]
pub struct HighSpeedBulkOutEndpoint {
    buffer_capacity: usize,
    maximum_packet_size: usize,
    expected_toggle: DataToggle,
    halted: bool,
    received_payloads: VecDeque<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DataToggle {
    Zero,
    One,
}

impl DataToggle {
    const fn pid(self) -> DataPid {
        match self {
            Self::Zero => DataPid::Data0,
            Self::One => DataPid::Data1,
        }
    }

    const fn next(self) -> Self {
        match self {
            Self::Zero => Self::One,
            Self::One => Self::Zero,
        }
    }
}

impl HighSpeedBulkOutEndpoint {
    /// Creates an endpoint with room for `buffer_capacity` received packets.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutError::InvalidBufferCapacity`] when the capacity is zero.
    pub const fn new(buffer_capacity: usize) -> Result<Self, HighSpeedBulkOutError> {
        match validate_buffer_capacity(buffer_capacity) {
            Ok(()) => Ok(Self::with_maximum_packet_size(
                buffer_capacity,
                HIGH_SPEED_BULK_MAX_PACKET_SIZE,
            )),
            Err(error) => Err(error),
        }
    }

    const fn with_maximum_packet_size(buffer_capacity: usize, maximum_packet_size: usize) -> Self {
        Self {
            buffer_capacity,
            maximum_packet_size,
            expected_toggle: DataToggle::Zero,
            halted: false,
            received_payloads: VecDeque::new(),
        }
    }

    /// Processes a PING token and returns the endpoint's readiness handshake.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutError::NotPingToken`] unless `packet` is a PING token.
    pub fn receive_ping(&self, packet: &UsbPacket) -> Result<HandshakePid, HighSpeedBulkOutError> {
        if !matches!(
            &packet.kind,
            PacketKind::Token {
                pid: TokenPid::Ping,
                ..
            }
        ) {
            return Err(HighSpeedBulkOutError::NotPingToken);
        }
        Ok(self.ping_response())
    }

    fn ping_response(&self) -> HandshakePid {
        if self.halted {
            return HandshakePid::Stall;
        }
        if self.has_buffer_space() {
            HandshakePid::Ack
        } else {
            HandshakePid::Nak
        }
    }

    /// Processes one High-Speed DATA packet and returns its handshake response.
    ///
    /// DATA0 or DATA1 matching the expected toggle is queued once. The response is NYET when the
    /// accepted packet fills the buffer and ACK when another packet can be accepted. A duplicate
    /// previous toggle is ACKed without being queued again. A full buffer NAKs a new packet.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutError::NotDataPacket`] for a non-data packet,
    /// [`HighSpeedBulkOutError::UnsupportedDataPid`] for DATA2 or MDATA, or
    /// [`HighSpeedBulkOutError::PayloadTooLarge`] when the payload exceeds 512 bytes.
    pub fn receive_data_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<HandshakePid, HighSpeedBulkOutError> {
        if self.halted {
            return Ok(HandshakePid::Stall);
        }
        let PacketKind::Data { pid, payload } = &packet.kind else {
            return Err(HighSpeedBulkOutError::NotDataPacket);
        };
        self.receive_data(*pid, payload)
    }

    fn receive_data(
        &mut self,
        pid: DataPid,
        payload: &[u8],
    ) -> Result<HandshakePid, HighSpeedBulkOutError> {
        if self.halted {
            return Ok(HandshakePid::Stall);
        }
        if payload.len() > self.maximum_packet_size {
            return Err(HighSpeedBulkOutError::PayloadTooLarge {
                length: payload.len(),
                maximum: self.maximum_packet_size,
            });
        }
        if !matches!(pid, DataPid::Data0 | DataPid::Data1) {
            return Err(HighSpeedBulkOutError::UnsupportedDataPid(pid));
        }
        if pid != self.expected_toggle.pid() {
            return Ok(HandshakePid::Ack);
        }
        if !self.has_buffer_space() {
            return Ok(HandshakePid::Nak);
        }

        self.received_payloads.push_back(payload.to_vec());
        self.expected_toggle = self.expected_toggle.next();
        if self.has_buffer_space() {
            Ok(HandshakePid::Ack)
        } else {
            Ok(HandshakePid::Nyet)
        }
    }

    /// Removes and returns the oldest accepted payload, freeing one packet buffer slot.
    pub fn pop_received_payload(&mut self) -> Option<Vec<u8>> {
        self.received_payloads.pop_front()
    }

    /// Returns the number of accepted payloads waiting for the application.
    pub fn buffered_packet_count(&self) -> usize {
        self.received_payloads.len()
    }

    /// Returns the configured receive-buffer capacity in packets.
    pub const fn buffer_capacity(&self) -> usize {
        self.buffer_capacity
    }

    /// Returns the DATA PID expected for the next new packet.
    pub const fn expected_data_pid(&self) -> DataPid {
        self.expected_toggle.pid()
    }

    /// Sets the halted state; clearing a halt resets the DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        if self.halted && !halted {
            self.expected_toggle = DataToggle::Zero;
        }
        self.halted = halted;
    }

    fn has_buffer_space(&self) -> bool {
        self.received_payloads.len() < self.buffer_capacity
    }
}

/// Reports invalid configuration or packet order for a High-Speed bulk OUT device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HighSpeedBulkOutDeviceError {
    /// The configured USB address or endpoint number is outside its token field width.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// The endpoint rejected the packet or receive-buffer configuration.
    #[error(transparent)]
    Endpoint(#[from] HighSpeedBulkOutError),
    /// A DATA packet arrived without a matching OUT token.
    #[error("received a DATA packet without a preceding OUT token")]
    DataWithoutOutToken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingTransaction {
    Idle,
    OutData,
}

/// Models one address and one High-Speed bulk OUT endpoint at packet level.
///
/// An addressed OUT token is paired with the next DATA packet; the endpoint then returns its
/// handshake. An addressed PING token returns the endpoint's current readiness handshake. Packets
/// for other addresses or endpoints receive no response. This type does not model enumeration,
/// descriptors, host retries, packet timing, or the electrical bus.
#[derive(Debug)]
pub struct HighSpeedBulkOutDevice {
    address: Address,
    endpoint_number: Endpoint,
    endpoint: HighSpeedBulkOutEndpoint,
    pending_transaction: PendingTransaction,
}

impl HighSpeedBulkOutDevice {
    /// Creates a device model for one address and one bulk OUT endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutDeviceError::Packet`] for an address above 127 or endpoint above
    /// 15, or [`HighSpeedBulkOutDeviceError::Endpoint`] when `buffer_capacity` is zero.
    pub const fn new(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
    ) -> Result<Self, HighSpeedBulkOutDeviceError> {
        Self::with_maximum_packet_size(
            address,
            endpoint_number,
            buffer_capacity,
            HIGH_SPEED_BULK_MAX_PACKET_SIZE,
        )
    }

    const fn with_maximum_packet_size(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
        maximum_packet_size: usize,
    ) -> Result<Self, HighSpeedBulkOutDeviceError> {
        let validated_address = match Address::new(address) {
            Ok(checked_address) => checked_address,
            Err(address_error) => {
                return Err(HighSpeedBulkOutDeviceError::Packet(address_error));
            }
        };
        let validated_endpoint_number = match Endpoint::new(endpoint_number) {
            Ok(checked_endpoint_number) => checked_endpoint_number,
            Err(endpoint_number_error) => {
                return Err(HighSpeedBulkOutDeviceError::Packet(endpoint_number_error));
            }
        };
        let validated_endpoint = match validate_buffer_capacity(buffer_capacity) {
            Ok(()) => HighSpeedBulkOutEndpoint::with_maximum_packet_size(
                buffer_capacity,
                maximum_packet_size,
            ),
            Err(buffer_error) => {
                return Err(HighSpeedBulkOutDeviceError::Endpoint(buffer_error));
            }
        };
        Ok(Self::with_validated_endpoint(
            validated_address,
            validated_endpoint_number,
            validated_endpoint,
        ))
    }

    const fn with_validated_endpoint(
        address: Address,
        endpoint_number: Endpoint,
        endpoint: HighSpeedBulkOutEndpoint,
    ) -> Self {
        Self {
            address,
            endpoint_number,
            endpoint,
            pending_transaction: PendingTransaction::Idle,
        }
    }

    /// Processes one packet and returns a device response, if this endpoint responds.
    ///
    /// An OUT token returns no packet until its DATA packet arrives. PING returns a handshake
    /// immediately. Tokens not addressed to this endpoint receive no response.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutDeviceError::DataWithoutOutToken`] when DATA arrives without a
    /// preceding OUT token, or [`HighSpeedBulkOutDeviceError::Endpoint`] for invalid bulk DATA.
    pub fn handle_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<Option<UsbPacket>, HighSpeedBulkOutDeviceError> {
        match &packet.kind {
            PacketKind::Token {
                pid,
                address,
                endpoint,
            } => {
                self.pending_transaction = PendingTransaction::Idle;
                if *address != self.address || *endpoint != self.endpoint_number {
                    return Ok(None);
                }
                match pid {
                    TokenPid::Out => {
                        self.pending_transaction = PendingTransaction::OutData;
                        Ok(None)
                    }
                    TokenPid::Ping => Ok(Some(UsbPacket::handshake(self.endpoint.ping_response()))),
                    TokenPid::In | TokenPid::Setup => Ok(None),
                }
            }
            PacketKind::Data { pid, payload } => {
                if self.pending_transaction != PendingTransaction::OutData {
                    return Err(HighSpeedBulkOutDeviceError::DataWithoutOutToken);
                }
                self.pending_transaction = PendingTransaction::Idle;
                Ok(Some(UsbPacket::handshake(
                    self.endpoint.receive_data(*pid, payload)?,
                )))
            }
            PacketKind::Sof(_) | PacketKind::Handshake(_) => {
                self.pending_transaction = PendingTransaction::Idle;
                Ok(None)
            }
        }
    }

    /// Removes and returns the oldest accepted payload, freeing one packet buffer slot.
    pub fn pop_received_payload(&mut self) -> Option<Vec<u8>> {
        self.endpoint.pop_received_payload()
    }

    /// Returns the number of accepted payloads waiting for the application.
    pub fn buffered_packet_count(&self) -> usize {
        self.endpoint.buffered_packet_count()
    }

    /// Sets the endpoint's halted state; clearing a halt resets its DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        self.endpoint.set_halted(halted);
    }
}

/// Reports errors from the High-Speed interrupt OUT endpoint API.
pub type HighSpeedInterruptOutError = HighSpeedBulkOutError;

/// Models a bounded High-Speed interrupt OUT endpoint receive queue.
///
/// Each accepted packet uses DATA0/DATA1 sequencing. Unlike bulk OUT, an accepted packet returns ACK
/// even when it fills the queue; a later packet receives NAK until the application frees a slot.
#[derive(Debug)]
pub struct HighSpeedInterruptOutEndpoint {
    endpoint: HighSpeedBulkOutEndpoint,
}

impl HighSpeedInterruptOutEndpoint {
    /// Creates an interrupt OUT endpoint with room for `buffer_capacity` packets.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptOutError::InvalidBufferCapacity`] when capacity is zero.
    pub const fn new(buffer_capacity: usize) -> Result<Self, HighSpeedInterruptOutError> {
        match validate_buffer_capacity(buffer_capacity) {
            Ok(()) => Ok(Self {
                endpoint: HighSpeedBulkOutEndpoint::with_maximum_packet_size(
                    buffer_capacity,
                    HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
                ),
            }),
            Err(error) => Err(error),
        }
    }

    /// Processes one DATA packet and returns ACK, NAK or STALL.
    ///
    /// # Errors
    /// Returns the underlying endpoint error for a non-DATA packet, unsupported PID or oversized
    /// payload.
    pub fn receive_data_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<HandshakePid, HighSpeedInterruptOutError> {
        self.endpoint.receive_data_packet(packet).map(|response| {
            if response == HandshakePid::Nyet {
                HandshakePid::Ack
            } else {
                response
            }
        })
    }

    /// Removes the oldest accepted payload and frees a receive slot.
    pub fn pop_received_payload(&mut self) -> Option<Vec<u8>> {
        self.endpoint.pop_received_payload()
    }

    /// Returns the number of accepted payloads waiting for the application.
    pub fn buffered_packet_count(&self) -> usize {
        self.endpoint.buffered_packet_count()
    }

    /// Returns the configured receive-buffer capacity in packets.
    pub const fn buffer_capacity(&self) -> usize {
        self.endpoint.buffer_capacity()
    }

    /// Returns the DATA PID expected for the next new packet.
    pub const fn expected_data_pid(&self) -> DataPid {
        self.endpoint.expected_data_pid()
    }

    /// Sets the halted state; clearing halt resets the DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        self.endpoint.set_halted(halted);
    }
}

/// Reports errors from the High-Speed interrupt OUT device API.
pub type HighSpeedInterruptOutDeviceError = HighSpeedBulkOutDeviceError;

/// Routes packet-level High-Speed interrupt OUT traffic for one configured endpoint.
///
/// The device accepts one DATA0/DATA1 packet after an addressed OUT token. One host scheduling
/// opportunity sends at most one packet; PING flow control and high-bandwidth transactions are not
/// modeled.
#[derive(Debug)]
pub struct HighSpeedInterruptOutDevice {
    device: HighSpeedBulkOutDevice,
}

impl HighSpeedInterruptOutDevice {
    /// Creates a device model for one address and interrupt OUT endpoint.
    ///
    /// # Errors
    /// Returns address or endpoint validation errors, or an endpoint error when the buffer capacity
    /// is zero.
    pub fn new(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
    ) -> Result<Self, HighSpeedInterruptOutDeviceError> {
        Self::with_maximum_packet_size(
            address,
            endpoint_number,
            buffer_capacity,
            HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
        )
    }

    fn with_maximum_packet_size(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
        maximum_packet_size: usize,
    ) -> Result<Self, HighSpeedInterruptOutDeviceError> {
        match HighSpeedBulkOutDevice::with_maximum_packet_size(
            address,
            endpoint_number,
            buffer_capacity,
            maximum_packet_size,
        ) {
            Ok(device) => Ok(Self { device }),
            Err(error) => Err(error),
        }
    }

    /// Processes one host packet and returns the endpoint response when one is due.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptOutDeviceError::DataWithoutOutToken`] if DATA arrives without a
    /// matching OUT token, or an endpoint error for invalid DATA.
    pub fn handle_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<Option<UsbPacket>, HighSpeedInterruptOutDeviceError> {
        let is_ping = matches!(
            &packet.kind,
            PacketKind::Token {
                pid: TokenPid::Ping,
                ..
            }
        );
        let response = self.device.handle_packet(packet)?;
        if is_ping {
            return Ok(None);
        }
        Ok(response.map(|response| {
            if matches!(&response.kind, PacketKind::Handshake(HandshakePid::Nyet)) {
                UsbPacket::handshake(HandshakePid::Ack)
            } else {
                response
            }
        }))
    }

    /// Removes the oldest accepted payload and frees a receive slot.
    pub fn pop_received_payload(&mut self) -> Option<Vec<u8>> {
        self.device.pop_received_payload()
    }

    /// Returns the number of accepted payloads waiting for the application.
    pub fn buffered_packet_count(&self) -> usize {
        self.device.buffered_packet_count()
    }

    /// Sets the endpoint's halt state; clearing halt resets its DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        self.device.set_halted(halted);
    }
}

/// Reports invalid configuration or packet data for a High-Speed isochronous endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedIsochronousEndpointError {
    /// Each endpoint needs at least one packet buffer slot.
    #[error("High-Speed isochronous buffer capacity must be nonzero")]
    InvalidBufferCapacity,
    /// The configured packet size must be in the range 1 through 1024 bytes.
    #[error("High-Speed isochronous maximum packet size {0} is outside 1..=1024")]
    InvalidMaximumPacketSize(usize),
    /// A queued or received payload exceeds the endpoint's configured maximum.
    #[error("payload length {length} exceeds High-Speed isochronous endpoint maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The OUT endpoint received a DATA PID that does not match the transaction sequence.
    #[error("unexpected High-Speed isochronous DATA PID {0:?}")]
    UnsupportedDataPid(DataPid),
    /// The endpoint received more transactions in one microframe than configured.
    #[error("High-Speed isochronous transaction limit reached for this microframe")]
    TooManyTransactions,
    /// The configured transaction count must be from one through three.
    #[error("High-Speed isochronous transactions per microframe {0} is outside 1..=3")]
    InvalidTransactionsPerMicroframe(u8),
    /// The OUT endpoint received a packet other than a DATA packet.
    #[error("expected a High-Speed isochronous DATA packet")]
    NotDataPacket,
    /// The IN transmit queue already contains its configured number of packets.
    #[error("High-Speed isochronous IN transmit buffer is full")]
    BufferFull,
}

/// Models the bounded receive queue of one High-Speed isochronous OUT endpoint.
///
/// The endpoint validates the DATA PID sequence for one to three transactions per microframe. The
/// caller closes the previous microframe and starts each new one with [`Self::begin_microframe`].
/// Only completed, valid bursts become observable at that boundary. There is no handshake, retry or
/// DATA toggle. Bursts that do not fit the software queue are dropped as a whole.
#[derive(Debug)]
pub struct HighSpeedIsochronousOutEndpoint {
    buffer_capacity: usize,
    maximum_packet_size: usize,
    maximum_transactions: u8,
    next_transaction: u8,
    complete: bool,
    pending_payloads: Vec<Vec<u8>>,
    burst_dropped: bool,
    received_payloads: VecDeque<Vec<u8>>,
}

impl HighSpeedIsochronousOutEndpoint {
    /// Creates an isochronous OUT endpoint with a bounded receive queue.
    ///
    /// # Errors
    /// Returns an error when the buffer capacity is zero or the packet size is outside `1..=1024`.
    pub fn new(
        buffer_capacity: usize,
        maximum_packet_size: usize,
    ) -> Result<Self, HighSpeedIsochronousEndpointError> {
        Self::new_with_transactions(buffer_capacity, maximum_packet_size, 1)
    }

    /// Creates an isochronous OUT endpoint with a high-bandwidth transaction limit.
    ///
    /// # Errors
    /// Returns an error for zero buffer capacity, packet sizes outside `1..=1024`, or transaction
    /// counts outside `1..=3`.
    pub fn new_with_transactions(
        buffer_capacity: usize,
        maximum_packet_size: usize,
        maximum_transactions: u8,
    ) -> Result<Self, HighSpeedIsochronousEndpointError> {
        validate_isochronous_endpoint(buffer_capacity, maximum_packet_size)?;
        validate_isochronous_transactions(maximum_transactions)?;
        Ok(Self::with_validated_configuration(
            buffer_capacity,
            maximum_packet_size,
            maximum_transactions,
        ))
    }

    const fn with_validated_configuration(
        buffer_capacity: usize,
        maximum_packet_size: usize,
        maximum_transactions: u8,
    ) -> Self {
        Self {
            buffer_capacity,
            maximum_packet_size,
            maximum_transactions,
            next_transaction: 0,
            complete: false,
            pending_payloads: Vec::new(),
            burst_dropped: false,
            received_payloads: VecDeque::new(),
        }
    }

    /// Closes the previous microframe and starts a new DATA PID sequence.
    ///
    /// A complete, valid burst becomes available to [`Self::pop_received_payload`] only now, so an
    /// extra transaction after its terminal PID can still invalidate the entire microframe.
    /// Incomplete, invalid and overflowed bursts are discarded. Call this only at a real boundary,
    /// after all transactions for the previous microframe have been supplied.
    pub fn begin_microframe(&mut self) {
        if self.complete && !self.burst_dropped {
            self.received_payloads
                .extend(self.pending_payloads.drain(..));
        }
        self.next_transaction = 0;
        self.complete = false;
        self.pending_payloads.clear();
        self.burst_dropped = false;
    }

    /// Stages a transaction until the next microframe boundary, without publishing any payload.
    ///
    /// DATA0 terminates one transaction, MDATA/DATA1 two, and MDATA/MDATA/DATA2 three.
    /// Invalid or incomplete bursts are discarded, never partially published. Returns `false`
    /// when the burst is dropped for lack of queue space; `true` means staged, not yet delivered.
    /// There is no handshake or back-pressure. Any invalid packet, including an extra transaction
    /// after the terminal PID, invalidates the entire burst until [`Self::begin_microframe`].
    ///
    /// # Errors
    /// Returns [`HighSpeedIsochronousEndpointError::NotDataPacket`],
    /// [`HighSpeedIsochronousEndpointError::UnsupportedDataPid`],
    /// [`HighSpeedIsochronousEndpointError::TooManyTransactions`], or
    /// [`HighSpeedIsochronousEndpointError::PayloadTooLarge`] for invalid packet data.
    pub fn receive_data_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<bool, HighSpeedIsochronousEndpointError> {
        let PacketKind::Data { pid, payload } = &packet.kind else {
            self.complete = true;
            self.pending_payloads.clear();
            return Err(HighSpeedIsochronousEndpointError::NotDataPacket);
        };
        if self.complete || self.next_transaction >= self.maximum_transactions {
            self.pending_payloads.clear();
            return Err(HighSpeedIsochronousEndpointError::TooManyTransactions);
        }
        let terminal = match (*pid, self.next_transaction) {
            (DataPid::Data0, 0) | (DataPid::Data1, 1) | (DataPid::Data2, 2) => true,
            (DataPid::Mdata, index) if index + 1 < self.maximum_transactions => false,
            _ => {
                self.complete = true;
                self.pending_payloads.clear();
                return Err(HighSpeedIsochronousEndpointError::UnsupportedDataPid(*pid));
            }
        };
        if let Err(error) = validate_isochronous_payload(payload, self.maximum_packet_size) {
            self.complete = true;
            self.pending_payloads.clear();
            return Err(error);
        }
        self.next_transaction += 1;
        self.complete = terminal;
        if self.received_payloads.len() + self.pending_payloads.len() == self.buffer_capacity {
            self.burst_dropped = true;
            self.pending_payloads.clear();
        }
        if self.burst_dropped {
            return Ok(false);
        }
        self.pending_payloads.push(payload.clone());
        Ok(true)
    }

    /// Removes the oldest payload published by a previous [`Self::begin_microframe`] boundary.
    /// Current-microframe payloads remain unobservable even after a valid terminal PID.
    pub fn pop_received_payload(&mut self) -> Option<Vec<u8>> {
        self.received_payloads.pop_front()
    }

    /// Returns the number of published payloads, excluding the staged current-microframe burst.
    pub fn buffered_packet_count(&self) -> usize {
        self.received_payloads.len()
    }
}

/// Models the bounded transmit queue of one High-Speed isochronous IN endpoint.
///
/// IN tokens return the DATA PID for the configured transaction sequence without awaiting ACK. An
/// empty queue produces no response; call [`Self::begin_microframe`] at each new microframe.
#[derive(Debug)]
pub struct HighSpeedIsochronousInEndpoint {
    buffer_capacity: usize,
    maximum_packet_size: usize,
    maximum_transactions: u8,
    remaining_transactions: Option<u8>,
    pending_payloads: VecDeque<Vec<u8>>,
}

impl HighSpeedIsochronousInEndpoint {
    /// Creates an isochronous IN endpoint with a bounded transmit queue.
    ///
    /// # Errors
    /// Returns an error when the buffer capacity is zero or the packet size is outside `1..=1024`.
    pub fn new(
        buffer_capacity: usize,
        maximum_packet_size: usize,
    ) -> Result<Self, HighSpeedIsochronousEndpointError> {
        Self::new_with_transactions(buffer_capacity, maximum_packet_size, 1)
    }

    /// Creates an isochronous IN endpoint with a high-bandwidth transaction limit.
    ///
    /// # Errors
    /// Returns an error for zero buffer capacity, packet sizes outside `1..=1024`, or transaction
    /// counts outside `1..=3`.
    pub fn new_with_transactions(
        buffer_capacity: usize,
        maximum_packet_size: usize,
        maximum_transactions: u8,
    ) -> Result<Self, HighSpeedIsochronousEndpointError> {
        validate_isochronous_endpoint(buffer_capacity, maximum_packet_size)?;
        validate_isochronous_transactions(maximum_transactions)?;
        Ok(Self::with_validated_configuration(
            buffer_capacity,
            maximum_packet_size,
            maximum_transactions,
        ))
    }

    const fn with_validated_configuration(
        buffer_capacity: usize,
        maximum_packet_size: usize,
        maximum_transactions: u8,
    ) -> Self {
        Self {
            buffer_capacity,
            maximum_packet_size,
            maximum_transactions,
            remaining_transactions: None,
            pending_payloads: VecDeque::new(),
        }
    }

    /// Resets the DATA PID sequence at the start of a new microframe.
    pub const fn begin_microframe(&mut self) {
        self.remaining_transactions = None;
    }

    /// Queues one packet for the next IN token.
    ///
    /// # Errors
    /// Returns [`HighSpeedIsochronousEndpointError::BufferFull`] when the queue is full or
    /// [`HighSpeedIsochronousEndpointError::PayloadTooLarge`] above the configured packet size.
    pub fn enqueue_payload(
        &mut self,
        payload: Vec<u8>,
    ) -> Result<(), HighSpeedIsochronousEndpointError> {
        validate_isochronous_payload(&payload, self.maximum_packet_size)?;
        if self.pending_payloads.len() == self.buffer_capacity {
            return Err(HighSpeedIsochronousEndpointError::BufferFull);
        }
        self.pending_payloads.push_back(payload);
        Ok(())
    }

    /// Returns the next correctly sequenced DATA packet, or `None` when unavailable.
    ///
    /// The first token snapshots up to the configured number of queued packets, stopping at a
    /// short packet. The initial DATA PID announces that actual count, not the descriptor ceiling.
    /// Later enqueues are deferred to the next microframe, including after an empty first poll.
    pub fn next_packet(&mut self) -> Option<UsbPacket> {
        if self.remaining_transactions == Some(0) {
            return None;
        }
        let remaining = *self.remaining_transactions.get_or_insert_with(|| {
            let mut count = 0;
            for payload in self
                .pending_payloads
                .iter()
                .take(usize::from(self.maximum_transactions))
            {
                count += 1;
                if payload.len() < self.maximum_packet_size {
                    break;
                }
            }
            count
        });
        // An empty first poll records a zero-length snapshot. Once a burst starts, its count
        // cannot exceed the queue length because later enqueues only append deferred payloads.
        let payload = self.pending_payloads.pop_front()?;
        self.remaining_transactions = Some(remaining - 1);
        Some(UsbPacket::data(isochronous_in_pid(remaining), payload))
    }

    /// Returns the number of payloads waiting to be transmitted.
    pub fn buffered_packet_count(&self) -> usize {
        self.pending_payloads.len()
    }
}

fn validate_isochronous_endpoint(
    buffer_capacity: usize,
    maximum_packet_size: usize,
) -> Result<(), HighSpeedIsochronousEndpointError> {
    if buffer_capacity == 0 {
        return Err(HighSpeedIsochronousEndpointError::InvalidBufferCapacity);
    }
    if !(1..=HIGH_SPEED_ISOCHRONOUS_MAX_PACKET_SIZE).contains(&maximum_packet_size) {
        return Err(HighSpeedIsochronousEndpointError::InvalidMaximumPacketSize(
            maximum_packet_size,
        ));
    }
    Ok(())
}

const fn validate_isochronous_transactions(
    maximum_transactions: u8,
) -> Result<(), HighSpeedIsochronousEndpointError> {
    if maximum_transactions == 0 || maximum_transactions > 3 {
        return Err(
            HighSpeedIsochronousEndpointError::InvalidTransactionsPerMicroframe(
                maximum_transactions,
            ),
        );
    }
    Ok(())
}

const fn isochronous_in_pid(remaining_transactions: u8) -> DataPid {
    // Constructors bound the burst to 1..=3; callers stop before the count reaches zero.
    [DataPid::Data0, DataPid::Data1, DataPid::Data2][(remaining_transactions - 1) as usize]
}

const fn isochronous_out_pid(maximum_transactions: u8, transaction: u8) -> DataPid {
    const SEQUENCES: [&[DataPid]; 3] = [
        &[DataPid::Data0],
        &[DataPid::Mdata, DataPid::Data1],
        &[DataPid::Mdata, DataPid::Mdata, DataPid::Data2],
    ];
    // Validated descriptors bound the count to 1..=3, and both callers bound the index by it.
    SEQUENCES[(maximum_transactions - 1) as usize][transaction as usize]
}

const fn validate_isochronous_payload(
    payload: &[u8],
    maximum_packet_size: usize,
) -> Result<(), HighSpeedIsochronousEndpointError> {
    if payload.len() > maximum_packet_size {
        return Err(HighSpeedIsochronousEndpointError::PayloadTooLarge {
            length: payload.len(),
            maximum: maximum_packet_size,
        });
    }
    Ok(())
}

/// Reports invalid configuration or an invalid response while managing a High-Speed bulk OUT transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedBulkOutHostError {
    /// The configured USB address or endpoint number is outside its token field width.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// A transfer was started while another transfer was waiting for a response.
    #[error("a High-Speed bulk OUT transfer is already active")]
    TransferInProgress,
    /// A response arrived when no transfer was active.
    #[error("no High-Speed bulk OUT transfer is active")]
    NoTransferInProgress,
    /// A non-handshake packet was supplied as the device response.
    #[error("expected a High-Speed handshake response")]
    UnexpectedPacket,
    /// The handshake is not valid in the current transfer phase.
    #[error("handshake {0:?} is not valid in the current High-Speed bulk OUT phase")]
    UnexpectedHandshake(HandshakePid),
    /// The endpoint halted the transfer.
    #[error("High-Speed bulk OUT endpoint stalled the transfer")]
    Stalled,
    /// The configured number of retransmissions was exceeded.
    #[error("High-Speed bulk OUT retry limit {limit} was exceeded")]
    RetryLimitExceeded { limit: usize },
}

/// The next action after a High-Speed bulk OUT device response.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HighSpeedBulkOutHostProgress {
    /// Transmit the listed packet or packets, in order, before waiting for another response.
    Transmit(Vec<UsbPacket>),
    /// All bytes in the current transfer were accepted.
    Complete,
}

#[derive(Debug)]
struct PendingOutTransfer {
    current_payload: Vec<u8>,
    remaining_payloads: VecDeque<Vec<u8>>,
    retries: usize,
}

impl PendingOutTransfer {
    fn new(mut payload: Vec<u8>) -> Self {
        let mut remaining_payload =
            payload.split_off(payload.len().min(HIGH_SPEED_BULK_MAX_PACKET_SIZE));
        let current_payload = payload;
        let mut remaining_payloads = VecDeque::new();
        while remaining_payload.len() > HIGH_SPEED_BULK_MAX_PACKET_SIZE {
            let next_payload = remaining_payload.split_off(HIGH_SPEED_BULK_MAX_PACKET_SIZE);
            remaining_payloads.push_back(remaining_payload);
            remaining_payload = next_payload;
        }
        if !remaining_payload.is_empty() {
            remaining_payloads.push_back(remaining_payload);
        }
        Self {
            current_payload,
            remaining_payloads,
            retries: 0,
        }
    }
}

#[derive(Debug)]
enum HostState {
    Idle,
    AwaitingOutHandshake(PendingOutTransfer),
    AwaitingPingHandshake(PendingOutTransfer),
}

/// Manages one packet-level USB 2.0 High-Speed bulk OUT transfer.
///
/// Payloads are split into packets of at most 512 bytes; an empty transfer sends one zero-length
/// DATA packet. ACK and NYET accept the current packet and advance the DATA toggle. NYET causes a
/// PING before the next packet; PING NAK is retried when the caller asks for the next action. OUT NAK
/// retransmits the same token and DATA packet. [`Self::with_retry_limit`] optionally bounds
/// retransmissions for NAK and PING NAK responses. The default constructor is unbounded, and neither
/// mode models retry timing or electrical behavior.
#[derive(Debug)]
pub struct HighSpeedBulkOutHost {
    address: Address,
    endpoint_number: Endpoint,
    expected_toggle: DataToggle,
    retry_limit: Option<usize>,
    state: HostState,
}

impl HighSpeedBulkOutHost {
    /// Creates a host transfer manager for one device address and bulk OUT endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutHostError::Packet`] for an address above 127 or endpoint above 15.
    pub fn new(address: u8, endpoint_number: u8) -> Result<Self, HighSpeedBulkOutHostError> {
        Self::create(address, endpoint_number, None)
    }

    /// Creates a host manager that stops after `retry_limit` retransmissions for a packet.
    ///
    /// NAK responses to OUT and PING transactions count toward the limit. Accepted packets reset
    /// the count before the next packet. A limit of zero disables retransmission.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutHostError::Packet`] for an address above 127 or endpoint above 15.
    pub fn with_retry_limit(
        address: u8,
        endpoint_number: u8,
        retry_limit: usize,
    ) -> Result<Self, HighSpeedBulkOutHostError> {
        Self::create(address, endpoint_number, Some(retry_limit))
    }

    fn create(
        address: u8,
        endpoint_number: u8,
        retry_limit: Option<usize>,
    ) -> Result<Self, HighSpeedBulkOutHostError> {
        Ok(Self {
            address: Address::new(address)?,
            endpoint_number: Endpoint::new(endpoint_number)?,
            expected_toggle: DataToggle::Zero,
            retry_limit,
            state: HostState::Idle,
        })
    }

    /// Starts a transfer and returns its first OUT token and DATA packet.
    ///
    /// The DATA toggle continues across transfers on this host instance.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutHostError::TransferInProgress`] when an earlier transfer has not
    /// completed or stalled.
    pub fn start_transfer(
        &mut self,
        payload: Vec<u8>,
    ) -> Result<Vec<UsbPacket>, HighSpeedBulkOutHostError> {
        if !matches!(self.state, HostState::Idle) {
            return Err(HighSpeedBulkOutHostError::TransferInProgress);
        }
        let pending_transfer = PendingOutTransfer::new(payload);
        let packets = self.out_transaction(&pending_transfer.current_payload);
        self.state = HostState::AwaitingOutHandshake(pending_transfer);
        Ok(packets)
    }

    /// Processes a device response and returns the packets to transmit next, or completion.
    ///
    /// On NAK, return the retransmission action to the bus without changing the DATA toggle. After
    /// NYET, the returned PING must be sent before another OUT transaction. PING NAK returns another
    /// PING action; callers control retry timing and limits.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkOutHostError::NoTransferInProgress`] without an active transfer,
    /// [`HighSpeedBulkOutHostError::UnexpectedPacket`] for a non-handshake response,
    /// [`HighSpeedBulkOutHostError::UnexpectedHandshake`] for a handshake invalid in the current
    /// phase, or [`HighSpeedBulkOutHostError::Stalled`] when the device stalls.
    pub fn handle_response(
        &mut self,
        response: &UsbPacket,
    ) -> Result<HighSpeedBulkOutHostProgress, HighSpeedBulkOutHostError> {
        let PacketKind::Handshake(handshake) = &response.kind else {
            return Err(HighSpeedBulkOutHostError::UnexpectedPacket);
        };
        let current_state = std::mem::replace(&mut self.state, HostState::Idle);
        match (current_state, handshake) {
            (HostState::Idle, _) => Err(HighSpeedBulkOutHostError::NoTransferInProgress),
            (HostState::AwaitingOutHandshake(pending_transfer), HandshakePid::Ack) => {
                self.accept_current_packet(pending_transfer, false)
            }
            (HostState::AwaitingOutHandshake(pending_transfer), HandshakePid::Nyet) => {
                self.accept_current_packet(pending_transfer, true)
            }
            (HostState::AwaitingOutHandshake(mut pending_transfer), HandshakePid::Nak) => {
                if let Some(retry_limit) = self.retry_limit {
                    if pending_transfer.retries >= retry_limit {
                        return Err(HighSpeedBulkOutHostError::RetryLimitExceeded {
                            limit: retry_limit,
                        });
                    }
                }
                pending_transfer.retries = pending_transfer.retries.saturating_add(1);
                let packets = self.out_transaction(&pending_transfer.current_payload);
                self.state = HostState::AwaitingOutHandshake(pending_transfer);
                Ok(HighSpeedBulkOutHostProgress::Transmit(packets))
            }
            (HostState::AwaitingOutHandshake(_), HandshakePid::Stall) => {
                Err(HighSpeedBulkOutHostError::Stalled)
            }
            (HostState::AwaitingPingHandshake(pending_transfer), HandshakePid::Ack) => {
                let packets = self.out_transaction(&pending_transfer.current_payload);
                self.state = HostState::AwaitingOutHandshake(pending_transfer);
                Ok(HighSpeedBulkOutHostProgress::Transmit(packets))
            }
            (HostState::AwaitingPingHandshake(mut pending_transfer), HandshakePid::Nak) => {
                if let Some(retry_limit) = self.retry_limit {
                    if pending_transfer.retries >= retry_limit {
                        return Err(HighSpeedBulkOutHostError::RetryLimitExceeded {
                            limit: retry_limit,
                        });
                    }
                }
                pending_transfer.retries = pending_transfer.retries.saturating_add(1);
                self.state = HostState::AwaitingPingHandshake(pending_transfer);
                Ok(HighSpeedBulkOutHostProgress::Transmit(vec![
                    self.ping_token(),
                ]))
            }
            (HostState::AwaitingPingHandshake(_), HandshakePid::Stall) => {
                Err(HighSpeedBulkOutHostError::Stalled)
            }
            (HostState::AwaitingPingHandshake(pending_transfer), HandshakePid::Nyet) => {
                self.state = HostState::AwaitingPingHandshake(pending_transfer);
                Err(HighSpeedBulkOutHostError::UnexpectedHandshake(*handshake))
            }
        }
    }

    fn accept_current_packet(
        &mut self,
        mut pending_transfer: PendingOutTransfer,
        wait_for_ping: bool,
    ) -> Result<HighSpeedBulkOutHostProgress, HighSpeedBulkOutHostError> {
        self.expected_toggle = self.expected_toggle.next();
        match pending_transfer.remaining_payloads.pop_front() {
            Some(next_payload) => {
                pending_transfer.current_payload = next_payload;
                pending_transfer.retries = 0;
                if wait_for_ping {
                    self.state = HostState::AwaitingPingHandshake(pending_transfer);
                    Ok(HighSpeedBulkOutHostProgress::Transmit(vec![
                        self.ping_token(),
                    ]))
                } else {
                    let packets = self.out_transaction(&pending_transfer.current_payload);
                    self.state = HostState::AwaitingOutHandshake(pending_transfer);
                    Ok(HighSpeedBulkOutHostProgress::Transmit(packets))
                }
            }
            None => {
                self.state = HostState::Idle;
                Ok(HighSpeedBulkOutHostProgress::Complete)
            }
        }
    }

    fn out_transaction(&self, payload: &[u8]) -> Vec<UsbPacket> {
        vec![
            UsbPacket {
                kind: PacketKind::Token {
                    pid: TokenPid::Out,
                    address: self.address,
                    endpoint: self.endpoint_number,
                },
            },
            UsbPacket::data(self.expected_toggle.pid(), payload.to_vec()),
        ]
    }

    const fn ping_token(&self) -> UsbPacket {
        UsbPacket {
            kind: PacketKind::Token {
                pid: TokenPid::Ping,
                address: self.address,
                endpoint: self.endpoint_number,
            },
        }
    }
}

/// Reports invalid configuration, transmit buffering, or packet order for a High-Speed IN endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedInEndpointError {
    /// The transmit buffer must hold at least one packet.
    #[error("High-Speed IN buffer capacity must be nonzero")]
    InvalidBufferCapacity,
    /// The endpoint transmit buffer already contains its configured number of packets.
    #[error("High-Speed IN transmit buffer is full")]
    BufferFull,
    /// A queued payload exceeds the endpoint's maximum packet size.
    #[error("payload length {length} exceeds High-Speed endpoint maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The endpoint received a packet other than an IN token.
    #[error("expected a High-Speed IN token")]
    NotInToken,
    /// The endpoint received a packet other than a handshake.
    #[error("expected a host handshake")]
    NotHandshake,
    /// The host handshake is not ACK.
    #[error("expected an ACK handshake, received {0:?}")]
    UnexpectedHandshake(HandshakePid),
    /// No DATA packet is waiting for host acknowledgement.
    #[error("no High-Speed IN DATA packet is awaiting acknowledgement")]
    AckWithoutPendingData,
}

/// Reports errors from the High-Speed bulk IN API.
///
/// This alias preserves the bulk-specific public name while sharing the endpoint mechanics with
/// High-Speed interrupt IN.
pub type HighSpeedBulkInError = HighSpeedInEndpointError;

const fn validate_in_buffer_capacity(buffer_capacity: usize) -> Result<(), HighSpeedBulkInError> {
    if buffer_capacity == 0 {
        Err(HighSpeedBulkInError::InvalidBufferCapacity)
    } else {
        Ok(())
    }
}

/// Models a bounded High-Speed bulk IN transmit queue.
///
/// IN tokens return the queue head as DATA0/DATA1, NAK when the queue is empty, or STALL while
/// halted. Repeated IN tokens before host ACK return the same packet. The DATA toggle advances and
/// the queue head is removed only after ACK.
#[derive(Debug)]
pub struct HighSpeedBulkInEndpoint {
    buffer_capacity: usize,
    maximum_packet_size: usize,
    expected_toggle: DataToggle,
    halted: bool,
    awaiting_ack: bool,
    pending_payloads: VecDeque<Vec<u8>>,
}

impl HighSpeedBulkInEndpoint {
    /// Creates an endpoint with room for `buffer_capacity` queued packets.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInError::InvalidBufferCapacity`] when the capacity is zero.
    pub const fn new(buffer_capacity: usize) -> Result<Self, HighSpeedBulkInError> {
        Self::with_maximum_packet_size(buffer_capacity, HIGH_SPEED_BULK_MAX_PACKET_SIZE)
    }

    const fn with_maximum_packet_size(
        buffer_capacity: usize,
        maximum_packet_size: usize,
    ) -> Result<Self, HighSpeedInEndpointError> {
        match validate_in_buffer_capacity(buffer_capacity) {
            Ok(()) => Ok(Self::with_validated_capacity(
                buffer_capacity,
                maximum_packet_size,
            )),
            Err(error) => Err(error),
        }
    }

    const fn with_validated_capacity(buffer_capacity: usize, maximum_packet_size: usize) -> Self {
        Self {
            buffer_capacity,
            maximum_packet_size,
            expected_toggle: DataToggle::Zero,
            halted: false,
            awaiting_ack: false,
            pending_payloads: VecDeque::new(),
        }
    }

    /// Adds one packet to the transmit queue.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInError::BufferFull`] when the queue has no free slot, or
    /// [`HighSpeedBulkInError::PayloadTooLarge`] when `payload` exceeds the endpoint maximum.
    pub fn enqueue_payload(&mut self, payload: &[u8]) -> Result<(), HighSpeedBulkInError> {
        if payload.len() > self.maximum_packet_size {
            return Err(HighSpeedBulkInError::PayloadTooLarge {
                length: payload.len(),
                maximum: self.maximum_packet_size,
            });
        }
        if self.pending_payloads.len() == self.buffer_capacity {
            return Err(HighSpeedBulkInError::BufferFull);
        }
        self.pending_payloads.push_back(payload.to_vec());
        Ok(())
    }

    /// Processes an IN token and returns DATA, NAK, or STALL.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInError::NotInToken`] unless `packet` is an IN token.
    pub fn receive_in_token(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<UsbPacket, HighSpeedBulkInError> {
        if !matches!(
            &packet.kind,
            PacketKind::Token {
                pid: TokenPid::In,
                ..
            }
        ) {
            return Err(HighSpeedBulkInError::NotInToken);
        }
        Ok(self.in_response())
    }

    fn in_response(&mut self) -> UsbPacket {
        if self.halted {
            return UsbPacket::handshake(HandshakePid::Stall);
        }
        match self.pending_payloads.front() {
            Some(payload) => {
                self.awaiting_ack = true;
                UsbPacket::data(self.expected_toggle.pid(), payload.clone())
            }
            None => UsbPacket::handshake(HandshakePid::Nak),
        }
    }

    /// Processes a host ACK and advances the DATA toggle.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInError::NotHandshake`] for a non-handshake packet,
    /// [`HighSpeedBulkInError::UnexpectedHandshake`] for NAK, STALL or NYET, or
    /// [`HighSpeedBulkInError::AckWithoutPendingData`] when no DATA packet awaits acknowledgement.
    pub fn receive_ack(&mut self, packet: &UsbPacket) -> Result<(), HighSpeedBulkInError> {
        let PacketKind::Handshake(pid) = &packet.kind else {
            return Err(HighSpeedBulkInError::NotHandshake);
        };
        if *pid != HandshakePid::Ack {
            return Err(HighSpeedBulkInError::UnexpectedHandshake(*pid));
        }
        if !self.awaiting_ack || self.pending_payloads.is_empty() {
            return Err(HighSpeedBulkInError::AckWithoutPendingData);
        }
        self.acknowledge_pending_data();
        Ok(())
    }

    fn acknowledge_pending_data(&mut self) {
        drop(self.pending_payloads.pop_front());
        self.awaiting_ack = false;
        self.expected_toggle = self.expected_toggle.next();
    }

    /// Returns the number of packets waiting to be acknowledged.
    pub fn buffered_packet_count(&self) -> usize {
        self.pending_payloads.len()
    }

    /// Returns the configured transmit-buffer capacity in packets.
    pub const fn buffer_capacity(&self) -> usize {
        self.buffer_capacity
    }

    /// Returns the maximum payload size of one packet.
    pub const fn maximum_packet_size(&self) -> usize {
        self.maximum_packet_size
    }

    /// Returns the DATA PID used for the next newly transmitted packet.
    pub const fn expected_data_pid(&self) -> DataPid {
        self.expected_toggle.pid()
    }

    /// Sets the halted state; clearing a halt resets the DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        if self.halted && !halted {
            self.expected_toggle = DataToggle::Zero;
            self.awaiting_ack = false;
        }
        if halted {
            self.awaiting_ack = false;
        }
        self.halted = halted;
    }
}

/// Reports invalid configuration or packet flow in a High-Speed bulk IN device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedBulkInDeviceError {
    /// The configured USB address or endpoint number is outside its token field width.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// The endpoint rejected its configuration, payload, or packet sequence.
    #[error(transparent)]
    Endpoint(#[from] HighSpeedBulkInError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingInTransaction {
    Idle,
    AwaitingAck,
}

/// Models one address and one High-Speed bulk IN endpoint at packet level.
///
/// The device returns queued DATA for matching IN tokens and removes it only when the host ACKs.
/// Other addresses and endpoint numbers receive no response. This model does not implement
/// enumeration, descriptors, packet timing, or the High-Speed PHY.
#[derive(Debug)]
pub struct HighSpeedBulkInDevice {
    address: Address,
    endpoint_number: Endpoint,
    endpoint: HighSpeedBulkInEndpoint,
    pending_transaction: PendingInTransaction,
}

impl HighSpeedBulkInDevice {
    /// Creates a device model for one address and one bulk IN endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInDeviceError::Packet`] for an address above 127 or endpoint above 15,
    /// or [`HighSpeedBulkInDeviceError::Endpoint`] when `buffer_capacity` is zero.
    pub const fn new(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
    ) -> Result<Self, HighSpeedBulkInDeviceError> {
        Self::with_maximum_packet_size(
            address,
            endpoint_number,
            buffer_capacity,
            HIGH_SPEED_BULK_MAX_PACKET_SIZE,
        )
    }

    const fn with_maximum_packet_size(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
        maximum_packet_size: usize,
    ) -> Result<Self, HighSpeedBulkInDeviceError> {
        let validated_address = match Address::new(address) {
            Ok(checked_address) => checked_address,
            Err(address_error) => {
                return Err(HighSpeedBulkInDeviceError::Packet(address_error));
            }
        };
        let validated_endpoint_number = match Endpoint::new(endpoint_number) {
            Ok(checked_endpoint_number) => checked_endpoint_number,
            Err(endpoint_number_error) => {
                return Err(HighSpeedBulkInDeviceError::Packet(endpoint_number_error));
            }
        };
        let validated_endpoint = match validate_in_buffer_capacity(buffer_capacity) {
            Ok(()) => HighSpeedBulkInEndpoint::with_validated_capacity(
                buffer_capacity,
                maximum_packet_size,
            ),
            Err(endpoint_error) => {
                return Err(HighSpeedBulkInDeviceError::Endpoint(endpoint_error));
            }
        };
        Ok(Self::with_validated_endpoint(
            validated_address,
            validated_endpoint_number,
            validated_endpoint,
        ))
    }

    const fn with_validated_endpoint(
        address: Address,
        endpoint_number: Endpoint,
        endpoint: HighSpeedBulkInEndpoint,
    ) -> Self {
        Self {
            address,
            endpoint_number,
            endpoint,
            pending_transaction: PendingInTransaction::Idle,
        }
    }

    /// Adds one payload to the configured endpoint's transmit queue.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInDeviceError::Endpoint`] when the queue is full or the payload is
    /// larger than 512 bytes.
    pub fn enqueue_payload(&mut self, payload: &[u8]) -> Result<(), HighSpeedBulkInDeviceError> {
        self.endpoint.enqueue_payload(payload)?;
        Ok(())
    }

    /// Processes one host packet and returns a device packet when this endpoint responds.
    ///
    /// Matching IN tokens return DATA, NAK, or STALL. A host ACK retires the outstanding DATA packet.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInDeviceError::Endpoint`] if endpoint packet processing fails.
    pub fn handle_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<Option<UsbPacket>, HighSpeedBulkInDeviceError> {
        match &packet.kind {
            PacketKind::Token {
                pid,
                address,
                endpoint,
            } => {
                self.pending_transaction = PendingInTransaction::Idle;
                if *address != self.address || *endpoint != self.endpoint_number {
                    return Ok(None);
                }
                if *pid == TokenPid::In {
                    let response = self.endpoint.in_response();
                    if matches!(&response.kind, PacketKind::Data { .. }) {
                        self.pending_transaction = PendingInTransaction::AwaitingAck;
                    }
                    Ok(Some(response))
                } else {
                    Ok(None)
                }
            }
            PacketKind::Handshake(HandshakePid::Ack)
                if self.pending_transaction == PendingInTransaction::AwaitingAck =>
            {
                self.pending_transaction = PendingInTransaction::Idle;
                // AwaitingAck is set only by a DATA response and is cleared by halt changes.
                self.endpoint.acknowledge_pending_data();
                Ok(None)
            }
            PacketKind::Sof(_) | PacketKind::Data { .. } | PacketKind::Handshake(_) => {
                self.pending_transaction = PendingInTransaction::Idle;
                Ok(None)
            }
        }
    }

    /// Returns the number of queued packets waiting for host acknowledgement.
    pub fn buffered_packet_count(&self) -> usize {
        self.endpoint.buffered_packet_count()
    }

    /// Sets the halted state; clearing a halt resets the DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        self.pending_transaction = PendingInTransaction::Idle;
        self.endpoint.set_halted(halted);
    }
}

/// Reports errors from the High-Speed interrupt IN device API.
///
/// This alias shares address, endpoint and queue errors with the bulk IN device implementation.
pub type HighSpeedInterruptInDeviceError = HighSpeedBulkInDeviceError;

/// Routes packet-level High-Speed interrupt IN traffic for one configured endpoint.
///
/// Matching IN tokens return queued DATA0/DATA1, NAK when the queue is empty, or STALL while halted.
/// DATA remains queued until the host ACKs it. This wrapper uses the shared IN device transaction
/// implementation and permits one transaction payload up to 1024 bytes. Microframe scheduling and
/// high-bandwidth multiple transactions are not modeled.
#[derive(Debug)]
pub struct HighSpeedInterruptInDevice {
    device: HighSpeedBulkInDevice,
}

impl HighSpeedInterruptInDevice {
    /// Creates a device model for one address and interrupt IN endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptInDeviceError::Packet`] when the address or endpoint number is
    /// out of range, or [`HighSpeedInterruptInDeviceError::Endpoint`] when the buffer capacity is
    /// zero.
    pub fn new(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
    ) -> Result<Self, HighSpeedInterruptInDeviceError> {
        Self::with_maximum_packet_size(
            address,
            endpoint_number,
            buffer_capacity,
            HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
        )
    }

    fn with_maximum_packet_size(
        address: u8,
        endpoint_number: u8,
        buffer_capacity: usize,
        maximum_packet_size: usize,
    ) -> Result<Self, HighSpeedInterruptInDeviceError> {
        Ok(Self {
            device: HighSpeedBulkInDevice::with_maximum_packet_size(
                address,
                endpoint_number,
                buffer_capacity,
                maximum_packet_size,
            )?,
        })
    }

    /// Adds one payload to the endpoint transmit queue.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptInDeviceError::Endpoint`] when the queue is full or the payload
    /// exceeds 1024 bytes.
    pub fn enqueue_payload(
        &mut self,
        payload: &[u8],
    ) -> Result<(), HighSpeedInterruptInDeviceError> {
        self.device.enqueue_payload(payload)
    }

    /// Processes one host packet and returns a device packet when the endpoint responds.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptInDeviceError::Endpoint`] if endpoint packet processing fails.
    pub fn handle_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<Option<UsbPacket>, HighSpeedInterruptInDeviceError> {
        self.device.handle_packet(packet)
    }

    /// Returns the number of queued packets waiting for host acknowledgement.
    pub fn buffered_packet_count(&self) -> usize {
        self.device.buffered_packet_count()
    }

    /// Sets the halted state; clearing a halt resets the DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        self.device.set_halted(halted);
    }
}

/// Models a bounded High-Speed interrupt IN endpoint at packet level.
///
/// The endpoint queues one transaction per packet, returns DATA0/DATA1 to matching IN tokens, and
/// retains the head packet until ACK. An empty queue returns NAK. The endpoint supports up to 1024
/// payload bytes in one transaction; microframe scheduling and high-bandwidth multiple transactions
/// are not modeled.
#[derive(Debug)]
pub struct HighSpeedInterruptInEndpoint {
    endpoint: HighSpeedBulkInEndpoint,
}

impl HighSpeedInterruptInEndpoint {
    /// Creates an endpoint with room for `buffer_capacity` packets.
    ///
    /// # Errors
    /// Returns [`HighSpeedInEndpointError::InvalidBufferCapacity`] when the capacity is zero.
    pub const fn new(buffer_capacity: usize) -> Result<Self, HighSpeedInEndpointError> {
        match validate_in_buffer_capacity(buffer_capacity) {
            Ok(()) => Ok(Self {
                endpoint: HighSpeedBulkInEndpoint::with_validated_capacity(
                    buffer_capacity,
                    HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
                ),
            }),
            Err(error) => Err(error),
        }
    }

    /// Adds one payload to the transmit queue.
    ///
    /// # Errors
    /// Returns [`HighSpeedInEndpointError::BufferFull`] when the queue is full or
    /// [`HighSpeedInEndpointError::PayloadTooLarge`] when `payload` exceeds 1024 bytes.
    pub fn enqueue_payload(&mut self, payload: &[u8]) -> Result<(), HighSpeedInEndpointError> {
        self.endpoint.enqueue_payload(payload)
    }

    /// Processes an IN token and returns DATA, NAK, or STALL.
    ///
    /// # Errors
    /// Returns [`HighSpeedInEndpointError::NotInToken`] unless `packet` is an IN token.
    pub fn receive_in_token(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<UsbPacket, HighSpeedInEndpointError> {
        self.endpoint.receive_in_token(packet)
    }

    /// Processes a host ACK and advances the DATA toggle.
    ///
    /// # Errors
    /// Returns [`HighSpeedInEndpointError::NotHandshake`] for a non-handshake packet,
    /// [`HighSpeedInEndpointError::UnexpectedHandshake`] for a non-ACK handshake, or
    /// [`HighSpeedInEndpointError::AckWithoutPendingData`] when no DATA packet awaits ACK.
    pub fn receive_ack(&mut self, packet: &UsbPacket) -> Result<(), HighSpeedInEndpointError> {
        self.endpoint.receive_ack(packet)
    }

    /// Returns the number of queued packets.
    pub fn buffered_packet_count(&self) -> usize {
        self.endpoint.buffered_packet_count()
    }

    /// Returns the configured transmit-buffer capacity in packets.
    pub const fn buffer_capacity(&self) -> usize {
        self.endpoint.buffer_capacity()
    }

    /// Returns the DATA PID used for the next newly transmitted packet.
    pub const fn expected_data_pid(&self) -> DataPid {
        self.endpoint.expected_data_pid()
    }

    /// Sets the halted state; clearing a halt resets the DATA toggle to DATA0.
    pub const fn set_halted(&mut self, halted: bool) {
        self.endpoint.set_halted(halted);
    }
}

/// Reports invalid configuration, packet order, or data in a High-Speed bulk IN host transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedBulkInHostError {
    /// The configured USB address or endpoint number is outside its token field width.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// A transfer was started while another transfer was active.
    #[error("a High-Speed bulk IN transfer is already active")]
    TransferInProgress,
    /// A response arrived without an active transfer.
    #[error("no High-Speed bulk IN transfer is active")]
    NoTransferInProgress,
    /// A packet other than DATA or a supported handshake was supplied as the response.
    #[error("expected High-Speed DATA or a handshake response")]
    UnexpectedPacket,
    /// DATA2 and MDATA are not valid for this bulk IN endpoint model.
    #[error("data PID {0:?} is not valid for High-Speed bulk IN")]
    UnsupportedDataPid(DataPid),
    /// The device sent a packet larger than the High-Speed bulk packet limit.
    #[error("payload length {length} exceeds High-Speed bulk maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The handshake is not valid in the current IN transaction.
    #[error("handshake {0:?} is not valid in a High-Speed bulk IN transaction")]
    UnexpectedHandshake(HandshakePid),
    /// The endpoint halted the transfer.
    #[error("High-Speed bulk IN endpoint stalled the transfer")]
    Stalled,
    /// The configured number of retransmissions was exceeded.
    #[error("High-Speed bulk IN retry limit {limit} was exceeded")]
    RetryLimitExceeded { limit: usize },
}

/// The next packet or completion result of a High-Speed bulk IN host transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HighSpeedBulkInHostProgress {
    /// Transmit the listed packets in order before waiting for another response.
    Transmit(Vec<UsbPacket>),
    /// The transfer is complete; transmit `acknowledgement` before releasing the bus.
    ///
    /// The complete final DATA packet is retained in `payload`. `overflow` is true when the packet
    /// boundary caused more bytes to be received than the requested length.
    Complete {
        /// ACK for the final DATA packet.
        acknowledgement: UsbPacket,
        /// All newly accepted payload bytes, including any bytes beyond the requested length.
        payload: Vec<u8>,
        /// Whether the received payload exceeded the requested byte count.
        overflow: bool,
    },
}

#[derive(Debug)]
struct PendingInHostTransfer {
    requested_length: NonZeroUsize,
    received_payload: Vec<u8>,
    retries: usize,
}

#[derive(Debug)]
enum InHostState {
    Idle,
    AwaitingData(PendingInHostTransfer),
}

/// Manages packet-level USB 2.0 High-Speed bulk IN transfers for one endpoint.
///
/// DATA0/DATA1 toggles advance only for newly accepted packets. Duplicate packets are ACKed but not
/// delivered twice. A transfer completes when its requested byte count is reached or the device
/// sends a short packet (including a zero-length packet). Packet boundaries are preserved, so the
/// returned payload may exceed the requested length by the remainder of its last packet; the result
/// marks this with `overflow`. NAK causes another IN token. Use [`Self::with_retry_limit`] to bound
/// NAK retries; the default constructor is unbounded. Bus timing is not modeled.
#[derive(Debug)]
pub struct HighSpeedBulkInHost {
    address: Address,
    endpoint_number: Endpoint,
    expected_toggle: DataToggle,
    retry_limit: Option<usize>,
    state: InHostState,
}

impl HighSpeedBulkInHost {
    /// Creates a host transfer manager for one device address and bulk IN endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInHostError::Packet`] for an address above 127 or endpoint above 15.
    pub fn new(address: u8, endpoint_number: u8) -> Result<Self, HighSpeedBulkInHostError> {
        Self::create(address, endpoint_number, None)
    }

    /// Creates a host manager that stops after `retry_limit` NAK retransmissions.
    ///
    /// A limit of zero disables retransmission.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInHostError::Packet`] for an address above 127 or endpoint above 15.
    pub fn with_retry_limit(
        address: u8,
        endpoint_number: u8,
        retry_limit: usize,
    ) -> Result<Self, HighSpeedBulkInHostError> {
        Self::create(address, endpoint_number, Some(retry_limit))
    }

    fn create(
        address: u8,
        endpoint_number: u8,
        retry_limit: Option<usize>,
    ) -> Result<Self, HighSpeedBulkInHostError> {
        Ok(Self {
            address: Address::new(address)?,
            endpoint_number: Endpoint::new(endpoint_number)?,
            expected_toggle: DataToggle::Zero,
            retry_limit,
            state: InHostState::Idle,
        })
    }

    /// Starts a read for a nonzero requested byte count and returns its first IN token.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInHostError::TransferInProgress`] when an earlier transfer is active.
    pub fn start_transfer(
        &mut self,
        requested_length: NonZeroUsize,
    ) -> Result<Vec<UsbPacket>, HighSpeedBulkInHostError> {
        if !matches!(self.state, InHostState::Idle) {
            return Err(HighSpeedBulkInHostError::TransferInProgress);
        }
        self.state = InHostState::AwaitingData(PendingInHostTransfer {
            requested_length,
            received_payload: Vec::new(),
            retries: 0,
        });
        Ok(vec![self.in_token()])
    }

    /// Processes DATA, NAK, or STALL from the device and returns the host's next action.
    ///
    /// A DATA response is ACKed. If the transfer continues, the host immediately requests the next
    /// packet after that ACK. NAK retries the same IN token. Invalid responses leave the transfer
    /// active so the caller can report or correct the packet source.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkInHostError::NoTransferInProgress`] without an active request,
    /// [`HighSpeedBulkInHostError::UnexpectedPacket`] for unsupported packet kinds,
    /// [`HighSpeedBulkInHostError::UnsupportedDataPid`] for DATA2/MDATA,
    /// [`HighSpeedBulkInHostError::PayloadTooLarge`] above 512 bytes,
    /// [`HighSpeedBulkInHostError::UnexpectedHandshake`] for ACK/NYET, or
    /// [`HighSpeedBulkInHostError::Stalled`] when the device stalls.
    pub fn handle_response(
        &mut self,
        response: &UsbPacket,
    ) -> Result<HighSpeedBulkInHostProgress, HighSpeedBulkInHostError> {
        let current_state = std::mem::replace(&mut self.state, InHostState::Idle);
        let InHostState::AwaitingData(mut pending_transfer) = current_state else {
            return Err(HighSpeedBulkInHostError::NoTransferInProgress);
        };
        match &response.kind {
            PacketKind::Handshake(HandshakePid::Nak) => {
                if let Some(retry_limit) = self.retry_limit {
                    if pending_transfer.retries >= retry_limit {
                        return Err(HighSpeedBulkInHostError::RetryLimitExceeded {
                            limit: retry_limit,
                        });
                    }
                }
                pending_transfer.retries = pending_transfer.retries.saturating_add(1);
                self.state = InHostState::AwaitingData(pending_transfer);
                Ok(HighSpeedBulkInHostProgress::Transmit(vec![self.in_token()]))
            }
            PacketKind::Handshake(HandshakePid::Stall) => Err(HighSpeedBulkInHostError::Stalled),
            PacketKind::Handshake(handshake) => {
                self.state = InHostState::AwaitingData(pending_transfer);
                Err(HighSpeedBulkInHostError::UnexpectedHandshake(*handshake))
            }
            PacketKind::Data { pid, payload } => {
                if !matches!(pid, DataPid::Data0 | DataPid::Data1) {
                    self.state = InHostState::AwaitingData(pending_transfer);
                    return Err(HighSpeedBulkInHostError::UnsupportedDataPid(*pid));
                }
                if payload.len() > HIGH_SPEED_BULK_MAX_PACKET_SIZE {
                    self.state = InHostState::AwaitingData(pending_transfer);
                    return Err(HighSpeedBulkInHostError::PayloadTooLarge {
                        length: payload.len(),
                        maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
                    });
                }
                let accepted = *pid == self.expected_toggle.pid();
                if accepted {
                    pending_transfer.received_payload.extend_from_slice(payload);
                    pending_transfer.retries = 0;
                    self.expected_toggle = self.expected_toggle.next();
                }
                let transfer_complete = accepted
                    && (payload.len() < HIGH_SPEED_BULK_MAX_PACKET_SIZE
                        || pending_transfer.received_payload.len()
                            >= pending_transfer.requested_length.get());
                let acknowledgement = UsbPacket::handshake(HandshakePid::Ack);
                if transfer_complete {
                    let overflow = pending_transfer.received_payload.len()
                        > pending_transfer.requested_length.get();
                    Ok(HighSpeedBulkInHostProgress::Complete {
                        acknowledgement,
                        payload: pending_transfer.received_payload,
                        overflow,
                    })
                } else {
                    self.state = InHostState::AwaitingData(pending_transfer);
                    Ok(HighSpeedBulkInHostProgress::Transmit(vec![
                        acknowledgement,
                        self.in_token(),
                    ]))
                }
            }
            _ => {
                self.state = InHostState::AwaitingData(pending_transfer);
                Err(HighSpeedBulkInHostError::UnexpectedPacket)
            }
        }
    }

    const fn in_token(&self) -> UsbPacket {
        UsbPacket {
            kind: PacketKind::Token {
                pid: TokenPid::In,
                address: self.address,
                endpoint: self.endpoint_number,
            },
        }
    }
}

/// Reports invalid configuration or packet flow in a High-Speed interrupt IN host poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedInterruptInHostError {
    /// The configured USB address or endpoint number is outside its token field width.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// A poll was started while a prior poll awaited a response.
    #[error("a High-Speed interrupt IN poll is already active")]
    PollInProgress,
    /// A response arrived without an active poll.
    #[error("no High-Speed interrupt IN poll is active")]
    NoPollInProgress,
    /// A packet other than DATA or a handshake was supplied as the response.
    #[error("expected High-Speed interrupt DATA or a handshake response")]
    UnexpectedPacket,
    /// DATA2 and MDATA are not valid for this interrupt endpoint model.
    #[error("data PID {0:?} is not valid for High-Speed interrupt IN")]
    UnsupportedDataPid(DataPid),
    /// The device sent a packet larger than the High-Speed interrupt packet limit.
    #[error("payload length {length} exceeds High-Speed interrupt maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The handshake is not valid in the current interrupt IN poll.
    #[error("handshake {0:?} is not valid in a High-Speed interrupt IN poll")]
    UnexpectedHandshake(HandshakePid),
    /// The endpoint halted the poll.
    #[error("High-Speed interrupt IN endpoint stalled the poll")]
    Stalled,
}

/// The result of a scheduled High-Speed interrupt IN polling opportunity.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HighSpeedInterruptInHostProgress {
    /// The endpoint returned NAK; schedule the next poll at the descriptor's interval.
    NoData,
    /// The DATA packet is new and must be ACKed before releasing the bus.
    Data {
        /// ACK for the received DATA packet.
        acknowledgement: UsbPacket,
        /// Newly accepted endpoint payload.
        payload: Vec<u8>,
    },
    /// The DATA packet repeats a previously accepted toggle and must be ACKed but not delivered.
    Duplicate {
        /// ACK for the duplicate DATA packet.
        acknowledgement: UsbPacket,
    },
}

/// Manages packet-level polling for one USB 2.0 High-Speed interrupt IN endpoint.
///
/// Each call to [`Self::poll`] represents a polling opportunity selected by the caller. The host
/// does not enforce the descriptor interval or model microframe timing. DATA0/DATA1 toggles advance
/// only for new packets; duplicates are ACKed without redelivery. NAK ends the current poll without
/// retry so the caller can wait for the next scheduled opportunity. This model handles one transaction
/// per poll and does not model high-bandwidth endpoints.
#[derive(Debug)]
pub struct HighSpeedInterruptInHost {
    address: Address,
    endpoint_number: Endpoint,
    expected_toggle: DataToggle,
    awaiting_response: bool,
}

impl HighSpeedInterruptInHost {
    /// Creates a host poll manager for one device address and interrupt IN endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptInHostError::Packet`] for an address above 127 or endpoint above 15.
    pub fn new(address: u8, endpoint_number: u8) -> Result<Self, HighSpeedInterruptInHostError> {
        Ok(Self {
            address: Address::new(address)?,
            endpoint_number: Endpoint::new(endpoint_number)?,
            expected_toggle: DataToggle::Zero,
            awaiting_response: false,
        })
    }

    /// Starts one polling opportunity and returns its IN token.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptInHostError::PollInProgress`] if a response is still pending.
    pub const fn poll(&mut self) -> Result<UsbPacket, HighSpeedInterruptInHostError> {
        if self.awaiting_response {
            return Err(HighSpeedInterruptInHostError::PollInProgress);
        }
        self.awaiting_response = true;
        Ok(UsbPacket {
            kind: PacketKind::Token {
                pid: TokenPid::In,
                address: self.address,
                endpoint: self.endpoint_number,
            },
        })
    }

    /// Handles the response to the active polling opportunity.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptInHostError::NoPollInProgress`] without an active poll,
    /// [`HighSpeedInterruptInHostError::UnexpectedPacket`] for unsupported packet kinds,
    /// [`HighSpeedInterruptInHostError::UnsupportedDataPid`] for DATA2/MDATA,
    /// [`HighSpeedInterruptInHostError::PayloadTooLarge`] above 1024 bytes,
    /// [`HighSpeedInterruptInHostError::UnexpectedHandshake`] for an invalid handshake, or
    /// [`HighSpeedInterruptInHostError::Stalled`] when the endpoint stalls.
    pub fn handle_response(
        &mut self,
        response: &UsbPacket,
    ) -> Result<HighSpeedInterruptInHostProgress, HighSpeedInterruptInHostError> {
        if !self.awaiting_response {
            return Err(HighSpeedInterruptInHostError::NoPollInProgress);
        }
        match &response.kind {
            PacketKind::Handshake(HandshakePid::Nak) => {
                self.awaiting_response = false;
                Ok(HighSpeedInterruptInHostProgress::NoData)
            }
            PacketKind::Handshake(HandshakePid::Stall) => {
                self.awaiting_response = false;
                Err(HighSpeedInterruptInHostError::Stalled)
            }
            PacketKind::Handshake(handshake) => Err(
                HighSpeedInterruptInHostError::UnexpectedHandshake(*handshake),
            ),
            PacketKind::Data { pid, payload } => {
                if !matches!(pid, DataPid::Data0 | DataPid::Data1) {
                    return Err(HighSpeedInterruptInHostError::UnsupportedDataPid(*pid));
                }
                if payload.len() > HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE {
                    return Err(HighSpeedInterruptInHostError::PayloadTooLarge {
                        length: payload.len(),
                        maximum: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
                    });
                }
                self.awaiting_response = false;
                if *pid == self.expected_toggle.pid() {
                    self.expected_toggle = self.expected_toggle.next();
                    Ok(HighSpeedInterruptInHostProgress::Data {
                        acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
                        payload: payload.clone(),
                    })
                } else {
                    Ok(HighSpeedInterruptInHostProgress::Duplicate {
                        acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
                    })
                }
            }
            _ => Err(HighSpeedInterruptInHostError::UnexpectedPacket),
        }
    }

    /// Returns the DATA PID expected for the next new packet.
    pub const fn expected_data_pid(&self) -> DataPid {
        self.expected_toggle.pid()
    }

    /// Resets the endpoint DATA toggle and cancels any active poll after clearing endpoint halt.
    pub const fn reset_data_toggle(&mut self) {
        self.expected_toggle = DataToggle::Zero;
        self.awaiting_response = false;
    }
}

/// Reports invalid configuration or packet flow in a High-Speed interrupt OUT host transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedInterruptOutHostError {
    /// The configured USB address or endpoint number is outside its token field width.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// A transfer was started while a prior response is still pending.
    #[error("a High-Speed interrupt OUT transaction is already active")]
    TransferInProgress,
    /// A response arrived without an active transaction.
    #[error("no High-Speed interrupt OUT transaction is active")]
    NoTransferInProgress,
    /// The payload exceeds the High-Speed interrupt packet limit.
    #[error("payload length {length} exceeds High-Speed interrupt maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// A response other than a handshake was received.
    #[error("expected a High-Speed interrupt OUT handshake response")]
    UnexpectedPacket,
    /// The handshake is invalid in the current interrupt OUT transaction.
    #[error("handshake {0:?} is not valid in a High-Speed interrupt OUT transaction")]
    UnexpectedHandshake(HandshakePid),
    /// The endpoint halted the transfer.
    #[error("High-Speed interrupt OUT endpoint stalled the transfer")]
    Stalled,
}

/// The outcome of one High-Speed interrupt OUT transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HighSpeedInterruptOutHostProgress {
    /// The device ACKed the packet and the host DATA toggle advanced.
    Accepted,
    /// The device NAKed the packet; retry at a later caller-scheduled opportunity.
    NoBuffer,
}

/// Manages single-packet transactions for one High-Speed interrupt OUT endpoint.
///
/// Each [`Self::start_transfer`] call represents one host scheduling opportunity. The caller is
/// responsible for descriptor interval and microframe timing. A NAK ends the opportunity without
/// advancing the DATA toggle; this host does not retry or model high-bandwidth transactions.
#[derive(Debug)]
pub struct HighSpeedInterruptOutHost {
    address: Address,
    endpoint_number: Endpoint,
    expected_toggle: DataToggle,
    awaiting_response: bool,
}

impl HighSpeedInterruptOutHost {
    /// Creates a host transfer manager for one device address and interrupt OUT endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptOutHostError::Packet`] for an address above 127 or endpoint above
    /// 15.
    pub fn new(address: u8, endpoint_number: u8) -> Result<Self, HighSpeedInterruptOutHostError> {
        Ok(Self {
            address: Address::new(address)?,
            endpoint_number: Endpoint::new(endpoint_number)?,
            expected_toggle: DataToggle::Zero,
            awaiting_response: false,
        })
    }

    /// Starts one scheduled transaction and returns its OUT token and DATA packet.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptOutHostError::TransferInProgress`] if a prior transaction still
    /// awaits a handshake, or [`HighSpeedInterruptOutHostError::PayloadTooLarge`] above 1024 bytes.
    pub fn start_transfer(
        &mut self,
        payload: Vec<u8>,
    ) -> Result<Vec<UsbPacket>, HighSpeedInterruptOutHostError> {
        if self.awaiting_response {
            return Err(HighSpeedInterruptOutHostError::TransferInProgress);
        }
        if payload.len() > HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE {
            return Err(HighSpeedInterruptOutHostError::PayloadTooLarge {
                length: payload.len(),
                maximum: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
            });
        }
        self.awaiting_response = true;
        Ok(vec![
            UsbPacket {
                kind: PacketKind::Token {
                    pid: TokenPid::Out,
                    address: self.address,
                    endpoint: self.endpoint_number,
                },
            },
            UsbPacket::data(self.expected_toggle.pid(), payload),
        ])
    }

    /// Handles the handshake for the active transaction.
    ///
    /// # Errors
    /// Returns [`HighSpeedInterruptOutHostError::NoTransferInProgress`] without a pending packet,
    /// [`HighSpeedInterruptOutHostError::UnexpectedPacket`] for a non-handshake, or
    /// [`HighSpeedInterruptOutHostError::Stalled`] when the endpoint stalls.
    pub const fn handle_response(
        &mut self,
        response: &UsbPacket,
    ) -> Result<HighSpeedInterruptOutHostProgress, HighSpeedInterruptOutHostError> {
        if !self.awaiting_response {
            return Err(HighSpeedInterruptOutHostError::NoTransferInProgress);
        }
        match &response.kind {
            PacketKind::Handshake(HandshakePid::Ack) => {
                self.awaiting_response = false;
                self.expected_toggle = self.expected_toggle.next();
                Ok(HighSpeedInterruptOutHostProgress::Accepted)
            }
            PacketKind::Handshake(HandshakePid::Nak) => {
                self.awaiting_response = false;
                Ok(HighSpeedInterruptOutHostProgress::NoBuffer)
            }
            PacketKind::Handshake(HandshakePid::Stall) => {
                self.awaiting_response = false;
                Err(HighSpeedInterruptOutHostError::Stalled)
            }
            PacketKind::Handshake(handshake) => Err(
                HighSpeedInterruptOutHostError::UnexpectedHandshake(*handshake),
            ),
            _ => Err(HighSpeedInterruptOutHostError::UnexpectedPacket),
        }
    }

    /// Returns the DATA PID for the next new interrupt OUT packet.
    pub const fn expected_data_pid(&self) -> DataPid {
        self.expected_toggle.pid()
    }

    /// Resets the DATA toggle and cancels pending work after clearing endpoint halt.
    pub const fn reset_data_toggle(&mut self) {
        self.expected_toggle = DataToggle::Zero;
        self.awaiting_response = false;
    }
}

/// Reports invalid endpoint configuration or packet routing in the High-Speed endpoint runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedBulkDeviceError {
    /// The configured USB address or endpoint number is outside its token field width.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// Endpoint zero is reserved for control transfers.
    #[error("endpoint zero cannot be configured as a bulk endpoint")]
    EndpointZero,
    /// The supplied configuration descriptor is malformed or has invalid endpoint topology.
    #[error("USB High-Speed configuration descriptor is invalid")]
    InvalidConfigurationDescriptor,
    /// Each configured endpoint requires at least one packet buffer slot.
    #[error("High-Speed endpoint buffer capacity must be nonzero")]
    InvalidBufferCapacity,
    /// An endpoint with this number and direction already exists.
    #[error("High-Speed bulk endpoint {endpoint} {direction:?} is already configured")]
    EndpointAlreadyConfigured {
        endpoint: u8,
        direction: EndpointDirection,
    },
    /// No endpoint with this number and direction is configured.
    #[error("High-Speed endpoint {endpoint} {direction:?} is not configured")]
    EndpointNotConfigured {
        endpoint: u8,
        direction: EndpointDirection,
    },

    /// Isochronous endpoints do not support the endpoint halt feature.
    #[error("High-Speed isochronous endpoint {endpoint} {direction:?} cannot be halted")]
    IsochronousEndpointCannotHalt {
        endpoint: u8,
        direction: EndpointDirection,
    },
    /// An isochronous endpoint rejected its configuration or packet data.
    #[error(transparent)]
    IsochronousEndpoint(#[from] HighSpeedIsochronousEndpointError),
    /// An OUT endpoint rejected its configuration or packet sequence.
    #[error(transparent)]
    OutEndpoint(#[from] HighSpeedBulkOutDeviceError),
    /// An IN endpoint rejected its configuration or packet sequence.
    #[error(transparent)]
    InEndpoint(#[from] HighSpeedBulkInDeviceError),
}

const fn descriptor_interrupt_packet_size(encoded_packet_size: u16) -> usize {
    (encoded_packet_size & 0x07ff) as usize
}

const fn descriptor_interrupt_transactions(encoded_packet_size: u16) -> u8 {
    (((encoded_packet_size >> 11) & 0x03) as u8) + 1
}

const fn descriptor_isochronous_packet_size(encoded_packet_size: u16) -> usize {
    (encoded_packet_size & 0x07ff) as usize
}

const fn descriptor_isochronous_transactions(encoded_packet_size: u16) -> u8 {
    (((encoded_packet_size >> 11) & 0x03) as u8) + 1
}

#[derive(Debug)]
enum ConfiguredHighSpeedBulkEndpoint {
    Out {
        number: Endpoint,
        device: HighSpeedBulkOutDevice,
    },
    InterruptOut {
        number: Endpoint,
        device: HighSpeedInterruptOutDevice,
    },
    In {
        number: Endpoint,
        device: HighSpeedBulkInDevice,
    },
    InterruptIn {
        number: Endpoint,
        device: HighSpeedInterruptInDevice,
    },
    IsochronousOut {
        number: Endpoint,
        device: HighSpeedIsochronousOutEndpoint,
    },
    IsochronousIn {
        number: Endpoint,
        device: HighSpeedIsochronousInEndpoint,
    },
}

impl ConfiguredHighSpeedBulkEndpoint {
    fn matches(&self, endpoint: Endpoint, direction: EndpointDirection) -> bool {
        match self {
            Self::Out { number, .. }
            | Self::InterruptOut { number, .. }
            | Self::IsochronousOut { number, .. } => {
                *number == endpoint && direction == EndpointDirection::Out
            }
            Self::In { number, .. }
            | Self::InterruptIn { number, .. }
            | Self::IsochronousIn { number, .. } => {
                *number == endpoint && direction == EndpointDirection::In
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingBulkDeviceTransaction {
    Idle,
    Out(usize),
    In(usize),
}

/// Routes packet-level High-Speed bulk, interrupt and isochronous traffic for one device.
///
/// Each endpoint owns its queue. Bulk and interrupt endpoints use DATA toggles and handshakes;
/// isochronous endpoints use DATA0 without handshakes or duplicate suppression. Endpoints can be
/// configured from active alternate settings of a High-Speed configuration descriptor. Enumeration
/// and control transfers are outside this model.
#[derive(Debug)]
pub struct HighSpeedBulkDevice {
    address: Address,
    endpoints: Vec<ConfiguredHighSpeedBulkEndpoint>,
    pending_transaction: PendingBulkDeviceTransaction,
    current_microframe: Option<u64>,
}

impl HighSpeedBulkDevice {
    /// Creates an unconfigured bulk device at `address`.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::Packet`] for an address above 127.
    pub fn new(address: u8) -> Result<Self, HighSpeedBulkDeviceError> {
        Ok(Self::with_address(Address::new(address)?))
    }

    const fn with_address(address: Address) -> Self {
        Self {
            address,
            endpoints: Vec::new(),
            pending_transaction: PendingBulkDeviceTransaction::Idle,
            current_microframe: None,
        }
    }

    /// Configures supported endpoints declared by a selected High-Speed configuration descriptor.
    ///
    /// Only alternate setting zero is active after configuration. Bulk, interrupt and isochronous
    /// IN/OUT endpoints are modeled. Bulk endpoints require a 512-byte maximum packet size. This
    /// replaces all configured endpoints and resets their queues, toggles and halt states.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::InvalidConfigurationDescriptor`] for a malformed
    /// descriptor, [`HighSpeedBulkDeviceError::InvalidBufferCapacity`] when `buffer_capacity` is
    /// zero, or an endpoint construction error if the endpoint setup cannot be represented.
    pub fn configure_from_configuration_descriptor(
        &mut self,
        descriptor: &[u8],
        buffer_capacity: usize,
    ) -> Result<(), HighSpeedBulkDeviceError> {
        self.configure_from_configuration_descriptor_with_alternates(
            descriptor,
            buffer_capacity,
            &[],
        )
    }

    /// Configures supported endpoints from a descriptor and selected interface alternate settings.
    ///
    /// Each pair is `(interface_number, alternate_setting)`. Interfaces omitted from the slice use
    /// alternate setting zero. Bulk, interrupt and isochronous IN/OUT endpoints are modeled. Bulk
    /// endpoints require 512-byte packets. High-bandwidth interrupt and isochronous transaction
    /// counts are retained from their descriptors. This replaces all configured endpoints and resets
    /// their queues, toggles and halt states.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::InvalidConfigurationDescriptor`] for malformed
    /// descriptors, duplicate or undeclared interface settings, or a missing alternate setting;
    /// [`HighSpeedBulkDeviceError::InvalidBufferCapacity`] when `buffer_capacity` is zero; or an
    /// endpoint construction error if the endpoint setup cannot be represented.
    pub fn configure_from_configuration_descriptor_with_alternates(
        &mut self,
        descriptor: &[u8],
        buffer_capacity: usize,
        alternate_settings: &[(u8, u8)],
    ) -> Result<(), HighSpeedBulkDeviceError> {
        if buffer_capacity == 0 {
            return Err(HighSpeedBulkDeviceError::InvalidBufferCapacity);
        }
        let interfaces =
            super::parse_configuration_interfaces(descriptor, super::DescriptorSpeed::High)
                .map_err(|_| HighSpeedBulkDeviceError::InvalidConfigurationDescriptor)?;
        for (index, (interface_number, alternate_setting)) in alternate_settings.iter().enumerate()
        {
            if alternate_settings[..index]
                .iter()
                .any(|(previous_interface, _)| previous_interface == interface_number)
                || !interfaces.iter().any(|interface| {
                    interface.number() == *interface_number
                        && interface.alternate_setting() == *alternate_setting
                })
            {
                return Err(HighSpeedBulkDeviceError::InvalidConfigurationDescriptor);
            }
        }
        self.configure_interfaces(&interfaces, buffer_capacity, alternate_settings);
        Ok(())
    }

    // The parser validates endpoint fields and packet/transaction limits; the public caller checks
    // capacity and alternate selections before replacing any state.
    fn configure_interfaces(
        &mut self,
        interfaces: &[super::UsbInterfaceDescriptor],
        buffer_capacity: usize,
        alternate_settings: &[(u8, u8)],
    ) {
        let mut endpoints = Vec::new();
        for interface in interfaces.iter().filter(|interface| {
            let selected_alternate = alternate_settings
                .iter()
                .find(|(number, _)| *number == interface.number())
                .map_or(0, |(_, alternate)| *alternate);
            interface.alternate_setting() == selected_alternate
        }) {
            for endpoint in interface.endpoints().iter().filter(|endpoint| {
                matches!(
                    endpoint.transfer_type(),
                    EndpointTransferType::Bulk
                        | EndpointTransferType::Interrupt
                        | EndpointTransferType::Isochronous
                )
            }) {
                let number = endpoint.endpoint();
                let configured = match (endpoint.transfer_type(), endpoint.direction()) {
                    (EndpointTransferType::Bulk, EndpointDirection::Out) => {
                        ConfiguredHighSpeedBulkEndpoint::Out {
                            number,
                            device: HighSpeedBulkOutDevice::with_validated_endpoint(
                                self.address,
                                number,
                                HighSpeedBulkOutEndpoint::with_maximum_packet_size(
                                    buffer_capacity,
                                    HIGH_SPEED_BULK_MAX_PACKET_SIZE,
                                ),
                            ),
                        }
                    }
                    (EndpointTransferType::Bulk, EndpointDirection::In) => {
                        ConfiguredHighSpeedBulkEndpoint::In {
                            number,
                            device: HighSpeedBulkInDevice::with_validated_endpoint(
                                self.address,
                                number,
                                HighSpeedBulkInEndpoint::with_validated_capacity(
                                    buffer_capacity,
                                    HIGH_SPEED_BULK_MAX_PACKET_SIZE,
                                ),
                            ),
                        }
                    }
                    (EndpointTransferType::Interrupt, EndpointDirection::In) => {
                        let maximum_packet_size =
                            descriptor_interrupt_packet_size(endpoint.maximum_packet_size());
                        ConfiguredHighSpeedBulkEndpoint::InterruptIn {
                            number,
                            device: HighSpeedInterruptInDevice {
                                device: HighSpeedBulkInDevice::with_validated_endpoint(
                                    self.address,
                                    number,
                                    HighSpeedBulkInEndpoint::with_validated_capacity(
                                        buffer_capacity,
                                        maximum_packet_size,
                                    ),
                                ),
                            },
                        }
                    }
                    (EndpointTransferType::Interrupt, EndpointDirection::Out) => {
                        let maximum_packet_size =
                            descriptor_interrupt_packet_size(endpoint.maximum_packet_size());
                        ConfiguredHighSpeedBulkEndpoint::InterruptOut {
                            number,
                            device: HighSpeedInterruptOutDevice {
                                device: HighSpeedBulkOutDevice::with_validated_endpoint(
                                    self.address,
                                    number,
                                    HighSpeedBulkOutEndpoint::with_maximum_packet_size(
                                        buffer_capacity,
                                        maximum_packet_size,
                                    ),
                                ),
                            },
                        }
                    }
                    (EndpointTransferType::Isochronous, EndpointDirection::In) => {
                        let encoded_packet_size = endpoint.maximum_packet_size();
                        let maximum_packet_size =
                            descriptor_isochronous_packet_size(encoded_packet_size);
                        let maximum_transactions =
                            descriptor_isochronous_transactions(encoded_packet_size);
                        ConfiguredHighSpeedBulkEndpoint::IsochronousIn {
                            number,
                            device: HighSpeedIsochronousInEndpoint::with_validated_configuration(
                                buffer_capacity,
                                maximum_packet_size,
                                maximum_transactions,
                            ),
                        }
                    }
                    (EndpointTransferType::Isochronous, EndpointDirection::Out) => {
                        let encoded_packet_size = endpoint.maximum_packet_size();
                        let maximum_packet_size =
                            descriptor_isochronous_packet_size(encoded_packet_size);
                        let maximum_transactions =
                            descriptor_isochronous_transactions(encoded_packet_size);
                        ConfiguredHighSpeedBulkEndpoint::IsochronousOut {
                            number,
                            device: HighSpeedIsochronousOutEndpoint::with_validated_configuration(
                                buffer_capacity,
                                maximum_packet_size,
                                maximum_transactions,
                            ),
                        }
                    }
                };
                endpoints.push(configured);
            }
        }
        self.endpoints = endpoints;
        self.pending_transaction = PendingBulkDeviceTransaction::Idle;
        self.current_microframe = None;
    }

    /// Closes the previous microframe and starts a newer one, aborting pending tokens.
    /// Completed valid isochronous OUT bursts become available; incomplete or invalid bursts are
    /// discarded. Repeated or older ordinals do nothing, including not publishing staged payloads.
    pub fn begin_microframe(&mut self, ordinal: u64) {
        if self
            .current_microframe
            .is_some_and(|current| ordinal <= current)
        {
            return;
        }
        self.pending_transaction = PendingBulkDeviceTransaction::Idle;
        for endpoint in &mut self.endpoints {
            match endpoint {
                ConfiguredHighSpeedBulkEndpoint::IsochronousIn { device, .. } => {
                    device.begin_microframe();
                }
                ConfiguredHighSpeedBulkEndpoint::IsochronousOut { device, .. } => {
                    device.begin_microframe();
                }
                ConfiguredHighSpeedBulkEndpoint::Out { .. }
                | ConfiguredHighSpeedBulkEndpoint::InterruptOut { .. }
                | ConfiguredHighSpeedBulkEndpoint::In { .. }
                | ConfiguredHighSpeedBulkEndpoint::InterruptIn { .. } => {}
            }
        }
        self.current_microframe = Some(ordinal);
    }

    /// Adds a bounded bulk OUT endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::Packet`] for an endpoint above 15,
    /// [`HighSpeedBulkDeviceError::EndpointZero`] for endpoint zero,
    /// [`HighSpeedBulkDeviceError::EndpointAlreadyConfigured`] for a duplicate OUT endpoint, or
    /// [`HighSpeedBulkDeviceError::OutEndpoint`] when `buffer_capacity` is zero.
    pub fn configure_bulk_out_endpoint(
        &mut self,
        endpoint_number: u8,
        buffer_capacity: usize,
    ) -> Result<(), HighSpeedBulkDeviceError> {
        let endpoint = Endpoint::new(endpoint_number)?;
        if endpoint_number == 0 {
            return Err(HighSpeedBulkDeviceError::EndpointZero);
        }
        if self.endpoint_is_configured(endpoint, EndpointDirection::Out) {
            return Err(HighSpeedBulkDeviceError::EndpointAlreadyConfigured {
                endpoint: endpoint_number,
                direction: EndpointDirection::Out,
            });
        }
        let device =
            HighSpeedBulkOutDevice::new(self.address.get(), endpoint_number, buffer_capacity)?;
        self.endpoints.push(ConfiguredHighSpeedBulkEndpoint::Out {
            number: endpoint,
            device,
        });
        Ok(())
    }

    /// Adds a bounded bulk IN endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::Packet`] for an endpoint above 15,
    /// [`HighSpeedBulkDeviceError::EndpointZero`] for endpoint zero,
    /// [`HighSpeedBulkDeviceError::EndpointAlreadyConfigured`] for a duplicate IN endpoint, or
    /// [`HighSpeedBulkDeviceError::InEndpoint`] when `buffer_capacity` is zero.
    pub fn configure_bulk_in_endpoint(
        &mut self,
        endpoint_number: u8,
        buffer_capacity: usize,
    ) -> Result<(), HighSpeedBulkDeviceError> {
        let endpoint = Endpoint::new(endpoint_number)?;
        if endpoint_number == 0 {
            return Err(HighSpeedBulkDeviceError::EndpointZero);
        }
        if self.endpoint_is_configured(endpoint, EndpointDirection::In) {
            return Err(HighSpeedBulkDeviceError::EndpointAlreadyConfigured {
                endpoint: endpoint_number,
                direction: EndpointDirection::In,
            });
        }
        let device =
            HighSpeedBulkInDevice::new(self.address.get(), endpoint_number, buffer_capacity)?;
        self.endpoints.push(ConfiguredHighSpeedBulkEndpoint::In {
            number: endpoint,
            device,
        });
        Ok(())
    }

    /// Queues a payload for the selected bulk, interrupt or isochronous IN endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::Packet`] for an endpoint above 15,
    /// [`HighSpeedBulkDeviceError::EndpointNotConfigured`] when the IN endpoint is absent, or an
    /// endpoint error when its queue is full or the payload exceeds that endpoint's maximum packet
    /// size.
    pub fn enqueue_in_payload(
        &mut self,
        endpoint_number: u8,
        payload: &[u8],
    ) -> Result<(), HighSpeedBulkDeviceError> {
        let endpoint = Endpoint::new(endpoint_number)?;
        match self.endpoint_mut(endpoint, EndpointDirection::In) {
            Some(ConfiguredHighSpeedBulkEndpoint::In { device, .. }) => {
                device.enqueue_payload(payload)?;
                Ok(())
            }
            Some(ConfiguredHighSpeedBulkEndpoint::InterruptIn { device, .. }) => {
                device.enqueue_payload(payload)?;
                Ok(())
            }
            Some(ConfiguredHighSpeedBulkEndpoint::IsochronousIn { device, .. }) => {
                device.enqueue_payload(payload.to_vec())?;
                Ok(())
            }
            _ => Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
                endpoint: endpoint_number,
                direction: EndpointDirection::In,
            }),
        }
    }

    /// Removes the oldest payload accepted by the selected bulk, interrupt or isochronous OUT endpoint.
    ///
    /// Isochronous payloads become available only after a newer [`Self::begin_microframe`] closes
    /// their microframe, allowing any invalid transaction to discard the entire burst first.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::Packet`] for an endpoint above 15 or
    /// [`HighSpeedBulkDeviceError::EndpointNotConfigured`] when the OUT endpoint is absent.
    pub fn pop_received_payload(
        &mut self,
        endpoint_number: u8,
    ) -> Result<Option<Vec<u8>>, HighSpeedBulkDeviceError> {
        let endpoint = Endpoint::new(endpoint_number)?;
        match self.endpoint_mut(endpoint, EndpointDirection::Out) {
            Some(ConfiguredHighSpeedBulkEndpoint::Out { device, .. }) => {
                Ok(device.pop_received_payload())
            }
            Some(ConfiguredHighSpeedBulkEndpoint::InterruptOut { device, .. }) => {
                Ok(device.pop_received_payload())
            }
            Some(ConfiguredHighSpeedBulkEndpoint::IsochronousOut { device, .. }) => {
                Ok(device.pop_received_payload())
            }
            _ => Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
                endpoint: endpoint_number,
                direction: EndpointDirection::Out,
            }),
        }
    }

    /// Sets a bulk or interrupt endpoint's halt state; isochronous endpoints cannot be halted.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::Packet`] for an endpoint above 15,
    /// [`HighSpeedBulkDeviceError::EndpointNotConfigured`] when the endpoint is absent, or
    /// [`HighSpeedBulkDeviceError::IsochronousEndpointCannotHalt`] for an isochronous endpoint.
    pub fn set_halted(
        &mut self,
        endpoint_number: u8,
        direction: EndpointDirection,
        halted: bool,
    ) -> Result<(), HighSpeedBulkDeviceError> {
        let endpoint = Endpoint::new(endpoint_number)?;
        let clear_pending_transaction = match (direction, self.pending_transaction) {
            (EndpointDirection::Out, PendingBulkDeviceTransaction::Out(index))
            | (EndpointDirection::In, PendingBulkDeviceTransaction::In(index)) => {
                self.endpoints[index].matches(endpoint, direction)
            }
            _ => false,
        };
        match self.endpoint_mut(endpoint, direction) {
            Some(ConfiguredHighSpeedBulkEndpoint::Out { device, .. }) => {
                device.set_halted(halted);
            }
            Some(ConfiguredHighSpeedBulkEndpoint::InterruptOut { device, .. }) => {
                device.set_halted(halted);
            }
            Some(ConfiguredHighSpeedBulkEndpoint::In { device, .. }) => {
                device.set_halted(halted);
            }
            Some(ConfiguredHighSpeedBulkEndpoint::InterruptIn { device, .. }) => {
                device.set_halted(halted);
            }
            Some(ConfiguredHighSpeedBulkEndpoint::IsochronousIn { .. })
            | Some(ConfiguredHighSpeedBulkEndpoint::IsochronousOut { .. }) => {
                return Err(HighSpeedBulkDeviceError::IsochronousEndpointCannotHalt {
                    endpoint: endpoint_number,
                    direction,
                });
            }
            None => {
                return Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
                    endpoint: endpoint_number,
                    direction,
                });
            }
        }
        if clear_pending_transaction {
            self.pending_transaction = PendingBulkDeviceTransaction::Idle;
        }
        Ok(())
    }

    /// Returns the number of configured bulk, interrupt and isochronous endpoint directions.
    pub fn endpoint_count(&self) -> usize {
        self.endpoints.len()
    }

    /// Processes a packet and returns a response when a configured endpoint responds.
    ///
    /// A DATA packet is paired only with a matching OUT token. An ACK retires DATA only for the
    /// endpoint whose IN transaction is pending; a new token cancels the prior transaction context.
    ///
    /// # Errors
    /// Returns [`HighSpeedBulkDeviceError::OutEndpoint`],
    /// [`HighSpeedBulkDeviceError::InEndpoint`] or
    /// [`HighSpeedBulkDeviceError::IsochronousEndpoint`] when endpoint packet processing fails.
    pub fn handle_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<Option<UsbPacket>, HighSpeedBulkDeviceError> {
        let previous = std::mem::replace(
            &mut self.pending_transaction,
            PendingBulkDeviceTransaction::Idle,
        );
        let index = match &packet.kind {
            PacketKind::Token {
                pid,
                address,
                endpoint,
            } => {
                if *address != self.address {
                    return Ok(None);
                }
                let direction = match pid {
                    TokenPid::Out | TokenPid::Ping => EndpointDirection::Out,
                    TokenPid::In => EndpointDirection::In,
                    TokenPid::Setup => return Ok(None),
                };
                let Some(index) = self.endpoints.iter().position(|configured| {
                    configured.matches(*endpoint, direction)
                        && (*pid != TokenPid::Ping
                            || matches!(configured, ConfiguredHighSpeedBulkEndpoint::Out { .. }))
                }) else {
                    return Ok(None);
                };
                if *pid == TokenPid::Out {
                    self.pending_transaction = PendingBulkDeviceTransaction::Out(index);
                }
                index
            }
            PacketKind::Data { .. } => match previous {
                PendingBulkDeviceTransaction::Out(index) => index,
                PendingBulkDeviceTransaction::Idle | PendingBulkDeviceTransaction::In(_) => {
                    return Ok(None);
                }
            },
            PacketKind::Handshake(HandshakePid::Ack) => match previous {
                PendingBulkDeviceTransaction::In(index) => index,
                PendingBulkDeviceTransaction::Idle | PendingBulkDeviceTransaction::Out(_) => {
                    return Ok(None);
                }
            },
            PacketKind::Sof(_) | PacketKind::Handshake(_) => return Ok(None),
        };
        // Endpoint storage is append-only between configurations. Replacement and microframe
        // boundaries clear pending state, so DATA/ACK retain the exact endpoint selected by a token.
        let configured = &mut self.endpoints[index];
        let is_isochronous = matches!(
            configured,
            ConfiguredHighSpeedBulkEndpoint::IsochronousIn { .. }
        );
        let response = match configured {
            ConfiguredHighSpeedBulkEndpoint::Out { device, .. } => device
                .handle_packet(packet)
                .map_err(HighSpeedBulkDeviceError::from),
            ConfiguredHighSpeedBulkEndpoint::InterruptOut { device, .. } => device
                .handle_packet(packet)
                .map_err(HighSpeedBulkDeviceError::from),
            ConfiguredHighSpeedBulkEndpoint::In { device, .. } => device
                .handle_packet(packet)
                .map_err(HighSpeedBulkDeviceError::from),
            ConfiguredHighSpeedBulkEndpoint::InterruptIn { device, .. } => device
                .handle_packet(packet)
                .map_err(HighSpeedBulkDeviceError::from),
            ConfiguredHighSpeedBulkEndpoint::IsochronousOut { device, .. } => {
                if matches!(packet.kind, PacketKind::Data { .. }) {
                    device.receive_data_packet(packet)?;
                }
                Ok(None)
            }
            ConfiguredHighSpeedBulkEndpoint::IsochronousIn { device, .. } => {
                Ok(device.next_packet())
            }
        }?;
        if !is_isochronous
            && matches!(
                packet.kind,
                PacketKind::Token {
                    pid: TokenPid::In,
                    ..
                }
            )
            && matches!(
                response.as_ref().map(|response| &response.kind),
                Some(PacketKind::Data { .. })
            )
        {
            self.pending_transaction = PendingBulkDeviceTransaction::In(index);
        }
        Ok(response)
    }

    fn endpoint_is_configured(&self, endpoint: Endpoint, direction: EndpointDirection) -> bool {
        self.endpoints
            .iter()
            .any(|configured| configured.matches(endpoint, direction))
    }

    fn endpoint_mut(
        &mut self,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Option<&mut ConfiguredHighSpeedBulkEndpoint> {
        self.endpoints
            .iter_mut()
            .find(|configured| configured.matches(endpoint, direction))
    }
}

/// Reports an invalid High-Speed control-device descriptor or endpoint setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedControlDeviceError {
    /// The address or endpoint number is outside its USB token field.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// A device descriptor does not advertise USB 2.0 or a 64-byte endpoint zero.
    #[error("invalid USB High-Speed device descriptor")]
    InvalidDeviceDescriptor,
    /// The underlying endpoint-zero or standard request model rejected the setup.
    #[error(transparent)]
    Device(#[from] super::DeviceError),
}

/// Reports invalid configuration or packet processing in a complete High-Speed device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedDeviceError {
    /// The endpoint-zero control model rejected a descriptor or request.
    #[error(transparent)]
    Control(#[from] HighSpeedControlDeviceError),
    /// The non-control endpoint runtime rejected a descriptor or packet.
    #[error(transparent)]
    Bulk(#[from] HighSpeedBulkDeviceError),
    /// The shared USB device model rejected a control packet.
    #[error(transparent)]
    Device(#[from] super::DeviceError),
}

/// Models USB 2.0 High-Speed endpoint zero and standard control requests.
///
/// Control packets use the same packet-level request engine as the full-speed model. This type
/// validates High-Speed configuration descriptors, including 512-byte bulk endpoints; it does not
/// model the reset/chirp sequence or physical High-Speed signaling.
pub struct HighSpeedControlDevice {
    device: super::FullSpeedDevice,
}

impl std::fmt::Debug for HighSpeedControlDevice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HighSpeedControlDevice")
            .field("address", &self.address())
            .finish_non_exhaustive()
    }
}

impl HighSpeedControlDevice {
    /// Creates a control device with a 64-byte endpoint zero at `address`.
    ///
    /// # Errors
    /// Returns [`HighSpeedControlDeviceError::Packet`] for an address outside `0..=127`.
    pub fn new(address: u8) -> Result<Self, HighSpeedControlDeviceError> {
        let address = Address::new(address)?;
        let mut device = super::FullSpeedDevice::new(address);
        // A fresh device has no duplicates, and High-Speed endpoint zero always uses 64 bytes.
        for direction in [EndpointDirection::Out, EndpointDirection::In] {
            device.endpoints.push(super::ConfiguredEndpoint {
                number: super::CONTROL_ENDPOINT,
                endpoint: super::FullSpeedEndpoint {
                    direction,
                    maximum_packet_size: 64,
                    next_pid: super::DataToggle::Zero,
                    halted: false,
                    transmit_queue: VecDeque::new(),
                    pending_in: None,
                    received_out: Vec::new(),
                },
            });
        }
        Ok(Self { device })
    }

    /// Configures the device and its indexed High-Speed configuration descriptors.
    ///
    /// The descriptor must advertise USB 2.0 or newer and a 64-byte endpoint-zero maximum packet
    /// size. Configuration indices follow the supplied order. Successful installation unconfigures
    /// the device, clears selected alternates and cancels pending packet routing and control transfers,
    /// including queued status actions and endpoint-zero data. The address is retained. Failed
    /// validation leaves descriptors and pending transfers unchanged.
    ///
    /// # Errors
    /// Returns [`HighSpeedControlDeviceError::InvalidDeviceDescriptor`] for a pre-USB-2.0 device or
    /// a non-64-byte endpoint zero, or [`HighSpeedControlDeviceError::Device`] for malformed
    /// descriptors or invalid configuration topology.
    pub fn configure_configuration_descriptors(
        &mut self,
        device_descriptor: [u8; 18],
        configuration_descriptors: Vec<Vec<u8>>,
    ) -> Result<(), HighSpeedControlDeviceError> {
        let usb_version = u16::from_le_bytes([device_descriptor[2], device_descriptor[3]]);
        if usb_version < 0x0200 || device_descriptor[7] != 64 {
            return Err(HighSpeedControlDeviceError::InvalidDeviceDescriptor);
        }
        self.device.configure_high_speed_configuration_descriptors(
            device_descriptor,
            configuration_descriptors,
        )?;
        Ok(())
    }

    /// Configures one High-Speed configuration descriptor.
    ///
    /// Replacement has the same cancellation behavior as [`Self::configure_configuration_descriptors`].
    ///
    /// # Errors
    /// Returns the same descriptor errors as
    /// [`Self::configure_configuration_descriptors`].
    pub fn configure_descriptors(
        &mut self,
        device_descriptor: [u8; 18],
        configuration_descriptor: Vec<u8>,
    ) -> Result<(), HighSpeedControlDeviceError> {
        self.configure_configuration_descriptors(device_descriptor, vec![configuration_descriptor])
    }

    /// Configures language IDs and indexed string descriptors served by endpoint zero.
    ///
    /// # Errors
    /// Returns the string-descriptor validation errors from [`super::DeviceError`].
    pub fn configure_string_descriptor_languages(
        &mut self,
        language_sets: Vec<(u16, Vec<String>)>,
    ) -> Result<(), super::DeviceError> {
        self.device
            .configure_string_descriptor_languages(language_sets)
    }

    /// Returns the address currently used to match token packets.
    pub const fn address(&self) -> Address {
        self.device.address()
    }

    /// Returns the currently selected configuration value, or zero when unconfigured.
    pub const fn selected_configuration(&self) -> u8 {
        self.device.configuration
    }

    /// Returns the current alternate setting for each configured interface.
    pub fn interface_alternate_settings(&self) -> &[(u8, u8)] {
        &self.device.interface_alternates
    }

    /// Resets endpoint-zero protocol state and returns the device to address zero.
    pub fn bus_reset(&mut self) {
        self.device.bus_reset();
    }

    /// Processes one decoded host packet on the control endpoint.
    ///
    /// # Errors
    /// Returns [`super::DeviceError`] for a malformed control-transfer sequence or request.
    pub fn handle_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<Option<UsbPacket>, super::DeviceError> {
        self.device.handle_packet(packet)
    }
}

impl super::UsbPacketBus for HighSpeedControlDevice {
    type Error = HighSpeedControlDeviceError;

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.handle_packet(packet).map_err(Into::into)
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        HighSpeedControlDevice::bus_reset(self);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingHighSpeedDeviceTransaction {
    Control,
    Endpoint,
}

#[derive(Debug, PartialEq, Eq)]
struct ActiveHighSpeedConfiguration {
    address: Address,
    configuration: u8,
    interface_alternates: Vec<(u8, u8)>,
}

/// Models a High-Speed control endpoint and descriptor-selected non-control endpoints as one USB device.
///
/// Standard configuration and interface requests activate the matching bulk, interrupt and
/// isochronous endpoints. A configuration or alternate-setting change recreates the endpoint runtime,
/// clearing its queues and DATA toggles. Microframe scheduling, reset/chirp signaling and the physical
/// High-Speed link are outside this packet-level model.
#[derive(Debug)]
pub struct HighSpeedDevice {
    control: HighSpeedControlDevice,
    endpoint_runtime: HighSpeedBulkDevice,
    configuration_descriptors: Vec<(u8, Vec<super::UsbInterfaceDescriptor>)>,
    endpoint_buffer_capacity: usize,
    active_configuration: Option<ActiveHighSpeedConfiguration>,
    pending_transaction: Option<PendingHighSpeedDeviceTransaction>,
}

impl HighSpeedDevice {
    /// Creates an unconfigured High-Speed device with bounded non-control endpoint queues.
    ///
    /// # Errors
    /// Returns the address validation error or [`HighSpeedDeviceError::Bulk`] when the queue capacity
    /// is zero.
    pub fn new(address: u8, endpoint_buffer_capacity: usize) -> Result<Self, HighSpeedDeviceError> {
        let control = HighSpeedControlDevice::new(address)?;
        if endpoint_buffer_capacity == 0 {
            return Err(HighSpeedBulkDeviceError::InvalidBufferCapacity.into());
        }
        let endpoint_runtime = HighSpeedBulkDevice::with_address(control.address());
        Ok(Self {
            control,
            endpoint_runtime,
            configuration_descriptors: Vec::new(),
            endpoint_buffer_capacity,
            active_configuration: None,
            pending_transaction: None,
        })
    }

    /// Configures the device descriptor and indexed High-Speed configuration descriptors.
    ///
    /// Successful installation unconfigures the device, clears selected alternates, discards the
    /// non-control endpoint runtime and cancels pending packet routing and control transfers. Queued
    /// or in-flight endpoint-zero data and status actions are discarded, so stale DATA/ACK packets
    /// cannot apply requests validated against the old descriptors. The address is retained. Failed
    /// validation leaves descriptors, endpoint runtime and all pending transfers unchanged.
    ///
    /// # Errors
    /// Returns descriptor validation errors from [`HighSpeedDeviceError`].
    pub fn configure_configuration_descriptors(
        &mut self,
        device_descriptor: [u8; 18],
        configuration_descriptors: Vec<Vec<u8>>,
    ) -> Result<(), HighSpeedDeviceError> {
        let mut parsed_configurations = Vec::with_capacity(configuration_descriptors.len());
        for descriptor in &configuration_descriptors {
            let interfaces =
                super::parse_configuration_interfaces(descriptor, super::DescriptorSpeed::High)
                    .map_err(|_| HighSpeedBulkDeviceError::InvalidConfigurationDescriptor)?;
            parsed_configurations.push((descriptor[5], interfaces));
        }
        self.control
            .configure_configuration_descriptors(device_descriptor, configuration_descriptors)?;
        self.pending_transaction = None;
        self.configuration_descriptors = parsed_configurations;
        self.active_configuration = None;
        self.refresh_active_endpoints();
        Ok(())
    }

    /// Configures one High-Speed configuration descriptor.
    ///
    /// Replacement has the same cancellation behavior as [`Self::configure_configuration_descriptors`].
    ///
    /// # Errors
    /// Returns the same descriptor errors as [`Self::configure_configuration_descriptors`].
    pub fn configure_descriptors(
        &mut self,
        device_descriptor: [u8; 18],
        configuration_descriptor: Vec<u8>,
    ) -> Result<(), HighSpeedDeviceError> {
        self.configure_configuration_descriptors(device_descriptor, vec![configuration_descriptor])
    }

    /// Configures language IDs and indexed string descriptors served by endpoint zero.
    ///
    /// # Errors
    /// Returns string-descriptor validation errors from [`super::DeviceError`].
    pub fn configure_string_descriptor_languages(
        &mut self,
        language_sets: Vec<(u16, Vec<String>)>,
    ) -> Result<(), HighSpeedDeviceError> {
        self.control
            .configure_string_descriptor_languages(language_sets)
            .map_err(Into::into)
    }

    /// Returns the address currently used to match token packets.
    pub const fn address(&self) -> Address {
        self.control.address()
    }

    /// Returns the number of currently active non-control endpoint directions.
    pub fn endpoint_count(&self) -> usize {
        self.endpoint_runtime.endpoint_count()
    }

    /// Queues a payload for an active bulk, interrupt or isochronous IN endpoint.
    ///
    /// # Errors
    /// Returns [`HighSpeedDeviceError::Bulk`] when the endpoint is inactive or the queue rejects the
    /// payload.
    pub fn enqueue_in_payload(
        &mut self,
        endpoint_number: u8,
        payload: &[u8],
    ) -> Result<(), HighSpeedDeviceError> {
        self.endpoint_runtime
            .enqueue_in_payload(endpoint_number, payload)
            .map_err(Into::into)
    }

    /// Removes the oldest payload received by an active bulk, interrupt or isochronous OUT endpoint.
    ///
    /// Isochronous payloads are published only when [`super::UsbPacketBus::set_high_speed_microframe`]
    /// advances to a newer ordinal, closing their microframe. Before that boundary they remain staged.
    ///
    /// # Errors
    /// Returns [`HighSpeedDeviceError::Bulk`] when the endpoint is inactive.
    pub fn pop_received_payload(
        &mut self,
        endpoint_number: u8,
    ) -> Result<Option<Vec<u8>>, HighSpeedDeviceError> {
        self.endpoint_runtime
            .pop_received_payload(endpoint_number)
            .map_err(Into::into)
    }

    /// Sets the halt state of an active bulk or interrupt endpoint.
    ///
    /// Isochronous endpoints cannot be halted.
    ///
    /// # Errors
    /// Returns [`HighSpeedDeviceError::Bulk`] when the endpoint is inactive or cannot be halted.
    pub fn set_halted(
        &mut self,
        endpoint_number: u8,
        direction: EndpointDirection,
        halted: bool,
    ) -> Result<(), HighSpeedDeviceError> {
        let endpoint = Endpoint::new(endpoint_number).map_err(HighSpeedBulkDeviceError::from)?;
        self.endpoint_runtime
            .set_halted(endpoint_number, direction, halted)?;
        // Both runtimes derive these entries from the same validated active descriptors.
        // The runtime call above retains all public missing-endpoint/isochronous validation.
        for status in self
            .control
            .device
            .descriptor_endpoint_status
            .iter_mut()
            .filter(|status| status.number == endpoint && status.direction == direction)
        {
            status.halted = halted;
        }
        Ok(())
    }

    /// Asserts a packet-level bus reset and clears the active configuration.
    ///
    /// # Errors
    /// This operation is infallible; the result is retained for packet-bus compatibility.
    pub fn bus_reset(&mut self) -> Result<(), HighSpeedDeviceError> {
        self.control.bus_reset();
        self.pending_transaction = None;
        self.refresh_active_endpoints();
        Ok(())
    }

    /// Processes one decoded host packet on endpoint zero or an active non-control endpoint.
    ///
    /// # Errors
    /// Returns a control-device or endpoint-runtime processing error.
    pub fn handle_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<Option<UsbPacket>, HighSpeedDeviceError> {
        let transaction = match &packet.kind {
            PacketKind::Token {
                address, endpoint, ..
            } => {
                self.pending_transaction = None;
                if *address != self.address() {
                    return Ok(None);
                }
                let selected = if endpoint.get() == 0 {
                    PendingHighSpeedDeviceTransaction::Control
                } else {
                    PendingHighSpeedDeviceTransaction::Endpoint
                };
                self.pending_transaction = Some(selected);
                selected
            }
            PacketKind::Data { .. } | PacketKind::Handshake(HandshakePid::Ack) => {
                let Some(pending) = self.pending_transaction.take() else {
                    return Ok(None);
                };
                pending
            }
            PacketKind::Sof(_) | PacketKind::Handshake(_) => {
                self.pending_transaction = None;
                return Ok(None);
            }
        };
        match transaction {
            PendingHighSpeedDeviceTransaction::Control => {
                let response = self.control.handle_packet(packet)?;
                self.refresh_active_endpoints();
                self.sync_endpoint_halts();
                Ok(response)
            }
            PendingHighSpeedDeviceTransaction::Endpoint => self
                .endpoint_runtime
                .handle_packet(packet)
                .map_err(Into::into),
        }
    }

    fn sync_endpoint_halts(&mut self) {
        // Status entries and runtime endpoints come from the same active configuration/alternates.
        for status in &self.control.device.descriptor_endpoint_status {
            for configured in self
                .endpoint_runtime
                .endpoints
                .iter_mut()
                .filter(|configured| configured.matches(status.number, status.direction))
            {
                match configured {
                    ConfiguredHighSpeedBulkEndpoint::Out { device, .. } => {
                        device.set_halted(status.halted)
                    }
                    ConfiguredHighSpeedBulkEndpoint::InterruptOut { device, .. } => {
                        device.set_halted(status.halted)
                    }
                    ConfiguredHighSpeedBulkEndpoint::In { device, .. } => {
                        device.set_halted(status.halted)
                    }
                    ConfiguredHighSpeedBulkEndpoint::InterruptIn { device, .. } => {
                        device.set_halted(status.halted)
                    }
                    ConfiguredHighSpeedBulkEndpoint::IsochronousOut { .. }
                    | ConfiguredHighSpeedBulkEndpoint::IsochronousIn { .. } => {}
                }
            }
        }
    }

    fn refresh_active_endpoints(&mut self) {
        let state = ActiveHighSpeedConfiguration {
            address: self.control.address(),
            configuration: self.control.selected_configuration(),
            interface_alternates: self.control.interface_alternate_settings().to_vec(),
        };
        if self.active_configuration.as_ref() == Some(&state) {
            return;
        }
        let mut endpoint_runtime = HighSpeedBulkDevice::with_address(state.address);
        // Control requests select only configurations and alternates validated at installation.
        // Configuration zero has no matching descriptor and therefore leaves the runtime empty.
        for (_, interfaces) in self
            .configuration_descriptors
            .iter()
            .filter(|(value, _)| *value == state.configuration)
        {
            endpoint_runtime.configure_interfaces(
                interfaces,
                self.endpoint_buffer_capacity,
                &state.interface_alternates,
            );
        }
        self.endpoint_runtime = endpoint_runtime;
        self.active_configuration = Some(state);
    }
}

impl super::UsbPacketBus for HighSpeedDevice {
    type Error = HighSpeedDeviceError;

    fn set_high_speed_microframe(&mut self, ordinal: u64) {
        self.endpoint_runtime.begin_microframe(ordinal);
    }

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.handle_packet(packet)
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        HighSpeedDevice::bus_reset(self)
    }
}

/// Identifies a monotonically increasing USB 2.0 High-Speed microframe position.
///
/// This is an absolute ordinal supplied by the caller, not the wrapping 11-bit SOF frame number.
/// Consecutive microframes are 125 microseconds apart on a real High-Speed bus; this type does not
/// enforce wall-clock timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HighSpeedMicroframe(u64);

impl HighSpeedMicroframe {
    /// Creates a microframe position from its monotonic ordinal.
    pub const fn new(ordinal: u64) -> Self {
        Self(ordinal)
    }

    /// Returns the absolute microframe ordinal.
    pub const fn ordinal(self) -> u64 {
        self.0
    }
}

/// Reports an invalid High-Speed periodic endpoint, timepoint, payload, or transport operation.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HighSpeedPeriodicTransferError<E: std::error::Error + 'static> {
    /// The endpoint is not active in the selected configuration and alternate setting.
    #[error("USB endpoint {endpoint:?} {direction:?} is not active")]
    EndpointNotActive {
        endpoint: super::Endpoint,
        direction: super::EndpointDirection,
    },
    /// The active endpoint is not an interrupt endpoint.
    #[error("USB endpoint {endpoint:?} {direction:?} is not an interrupt endpoint")]
    NotInterruptEndpoint {
        endpoint: super::Endpoint,
        direction: super::EndpointDirection,
    },
    /// The active endpoint is not an isochronous endpoint.
    #[error("USB endpoint {endpoint:?} {direction:?} is not an isochronous endpoint")]
    NotIsochronousEndpoint {
        endpoint: super::Endpoint,
        direction: super::EndpointDirection,
    },
    /// A packet payload exceeds the endpoint's advertised maximum packet size.
    #[error("USB periodic payload length {length} exceeds endpoint maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The caller supplied a position earlier than a previously observed microframe.
    #[error("microframe ordinal {current} precedes previously observed ordinal {previous}")]
    NonMonotonicMicroframe { previous: u64, current: u64 },
    /// The packet transport failed.
    #[error(transparent)]
    Bus(#[from] E),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PeriodicTransferType {
    Interrupt,
    Isochronous,
}

enum PeriodicTransfer {
    In,
    Out(Vec<u8>),
}

type PeriodicEndpointKey = (super::Address, super::Endpoint, super::EndpointDirection);

#[derive(Clone, Copy)]
struct PeriodicTransferSchedule {
    microframe: HighSpeedMicroframe,
    transactions: u8,
    next_in_pid: Option<DataPid>,
}

const fn periodic_interval_microframes(b_interval: u8) -> u64 {
    1_u64 << (b_interval - 1)
}

fn periodic_response_payload_length(response: &super::HostTransactionResponse) -> Option<usize> {
    match response {
        super::HostTransactionResponse::Data(payload)
        | super::HostTransactionResponse::IsochronousData(payload) => Some(payload.len()),
        _ => None,
    }
}

/// Enumerates USB 2.0 High-Speed devices using packet-level endpoint-zero transfers.
///
/// Enumeration reads the device descriptor and all configuration descriptors, assigns the requested
/// address, and selects the first configuration. Periodic transfers are scheduled against caller-
/// supplied microframe ordinals. The host does not model reset timing, chirp negotiation, or a
/// High-Speed PHY.
#[derive(Default)]
pub struct HighSpeedHost {
    host: super::FullSpeedHost,
    periodic_transfers: HashMap<PeriodicEndpointKey, PeriodicTransferSchedule>,
    last_microframe: Option<HighSpeedMicroframe>,
}

impl HighSpeedHost {
    /// Creates a host with DATA0 as the initial control-endpoint toggle.
    pub fn new() -> Self {
        Self::default()
    }

    fn microframe_regresses(&self, microframe: HighSpeedMicroframe) -> Option<u64> {
        self.last_microframe
            .filter(|previous| microframe < *previous)
            .map(HighSpeedMicroframe::ordinal)
    }

    fn periodic_transfer_is_due(
        &self,
        key: PeriodicEndpointKey,
        microframe: HighSpeedMicroframe,
        interval_microframes: u64,
        maximum_transactions: u8,
    ) -> bool {
        self.periodic_transfers.get(&key).is_none_or(|schedule| {
            if schedule.microframe == microframe {
                schedule.transactions < maximum_transactions
            } else {
                microframe.ordinal() - schedule.microframe.ordinal() >= interval_microframes
            }
        })
    }

    fn record_periodic_transfer(
        &mut self,
        key: PeriodicEndpointKey,
        microframe: HighSpeedMicroframe,
    ) {
        let transactions = self
            .periodic_transfers
            .get(&key)
            .filter(|schedule| schedule.microframe == microframe)
            .map_or(1, |schedule| schedule.transactions + 1);
        self.periodic_transfers.insert(
            key,
            PeriodicTransferSchedule {
                microframe,
                transactions,
                next_in_pid: None,
            },
        );
        self.last_microframe = Some(microframe);
    }

    const fn record_microframe(&mut self, microframe: HighSpeedMicroframe) {
        self.last_microframe = Some(microframe);
    }

    fn reset_periodic_transfers(&mut self, address: super::Address) {
        self.periodic_transfers
            .retain(|(candidate_address, _, _), _| *candidate_address != address);
    }

    fn transact_periodic<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: super::Address,
        endpoint: super::Endpoint,
        microframe: HighSpeedMicroframe,
        transfer_type: PeriodicTransferType,
        transfer: PeriodicTransfer,
    ) -> Result<Option<super::HostTransactionResponse>, HighSpeedPeriodicTransferError<B::Error>>
    {
        let direction = match &transfer {
            PeriodicTransfer::In => super::EndpointDirection::In,
            PeriodicTransfer::Out(_) => super::EndpointDirection::Out,
        };
        let Some(descriptor) = self.host.endpoint_descriptor(address, endpoint, direction) else {
            return Err(HighSpeedPeriodicTransferError::EndpointNotActive {
                endpoint,
                direction,
            });
        };
        let descriptor_type = descriptor.transfer_type();
        let expected_type = match transfer_type {
            PeriodicTransferType::Interrupt => super::EndpointTransferType::Interrupt,
            PeriodicTransferType::Isochronous => super::EndpointTransferType::Isochronous,
        };
        if descriptor_type != expected_type {
            return Err(match transfer_type {
                PeriodicTransferType::Interrupt => {
                    HighSpeedPeriodicTransferError::NotInterruptEndpoint {
                        endpoint,
                        direction,
                    }
                }
                PeriodicTransferType::Isochronous => {
                    HighSpeedPeriodicTransferError::NotIsochronousEndpoint {
                        endpoint,
                        direction,
                    }
                }
            });
        }
        let maximum_packet_size = usize::from(descriptor.maximum_packet_size() & 0x07ff);
        let maximum_transactions = match transfer_type {
            PeriodicTransferType::Interrupt => {
                descriptor_interrupt_transactions(descriptor.maximum_packet_size())
            }
            PeriodicTransferType::Isochronous => {
                descriptor_isochronous_transactions(descriptor.maximum_packet_size())
            }
        };
        let interval_microframes = periodic_interval_microframes(descriptor.interval());
        if let PeriodicTransfer::Out(payload) = &transfer {
            if payload.len() > maximum_packet_size {
                return Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
                    length: payload.len(),
                    maximum: maximum_packet_size,
                });
            }
        }
        if let Some(previous) = self.microframe_regresses(microframe) {
            return Err(HighSpeedPeriodicTransferError::NonMonotonicMicroframe {
                previous,
                current: microframe.ordinal(),
            });
        }
        let key = (address, endpoint, direction);
        if !self.periodic_transfer_is_due(
            key,
            microframe,
            interval_microframes,
            maximum_transactions,
        ) {
            self.record_microframe(microframe);
            return Ok(None);
        }
        let transaction_index = self
            .periodic_transfers
            .get(&key)
            .filter(|schedule| schedule.microframe == microframe)
            .map_or(0, |schedule| schedule.transactions);
        let expected_in_pid = self
            .periodic_transfers
            .get(&key)
            .filter(|schedule| schedule.microframe == microframe)
            .and_then(|schedule| schedule.next_in_pid);
        if transfer_type == PeriodicTransferType::Isochronous {
            // A failed isochronous exchange must not become an implicit retry in this microframe.
            self.periodic_transfers.insert(
                key,
                PeriodicTransferSchedule {
                    microframe,
                    transactions: maximum_transactions,
                    next_in_pid: None,
                },
            );
            self.record_microframe(microframe);
        }
        bus.set_high_speed_microframe(microframe.ordinal());
        let response = match (transfer_type, transfer) {
            (PeriodicTransferType::Interrupt, PeriodicTransfer::In) => {
                self.host.receive_in(bus, address, endpoint)?
            }
            (PeriodicTransferType::Interrupt, PeriodicTransfer::Out(payload)) => {
                self.host.send_out(bus, address, endpoint, payload)?
            }
            (PeriodicTransferType::Isochronous, PeriodicTransfer::In) => {
                let token = super::token_packet(TokenPid::In, address, endpoint);
                match bus.exchange(&token)? {
                    None => super::HostTransactionResponse::NoResponse,
                    Some(packet) => {
                        let valid_pid = match &packet.kind {
                            PacketKind::Data { pid, .. } => expected_in_pid.map_or_else(
                                || match pid {
                                    DataPid::Data0 => true,
                                    DataPid::Data1 => maximum_transactions >= 2,
                                    DataPid::Data2 => maximum_transactions == 3,
                                    DataPid::Mdata => false,
                                },
                                |expected| *pid == expected,
                            ),
                            _ => false,
                        };
                        match packet.kind {
                            PacketKind::Data { pid, payload } if valid_pid => {
                                if pid != DataPid::Data0 && payload.len() == maximum_packet_size {
                                    self.periodic_transfers.insert(
                                        key,
                                        PeriodicTransferSchedule {
                                            microframe,
                                            transactions: transaction_index + 1,
                                            next_in_pid: Some(match pid {
                                                DataPid::Data2 => DataPid::Data1,
                                                _ => DataPid::Data0,
                                            }),
                                        },
                                    );
                                }
                                super::HostTransactionResponse::IsochronousData(payload)
                            }
                            kind => super::HostTransactionResponse::Unexpected(UsbPacket { kind }),
                        }
                    }
                }
            }
            (PeriodicTransferType::Isochronous, PeriodicTransfer::Out(payload)) => {
                let pid = isochronous_out_pid(maximum_transactions, transaction_index);
                self.host
                    .send_isochronous_out_with_pid(bus, address, endpoint, pid, payload)?
            }
        };
        if transfer_type == PeriodicTransferType::Interrupt {
            self.record_periodic_transfer(key, microframe);
        } else if direction == super::EndpointDirection::Out
            && response == super::HostTransactionResponse::IsochronousOut
        {
            self.periodic_transfers.insert(
                key,
                PeriodicTransferSchedule {
                    microframe,
                    transactions: transaction_index + 1,
                    next_in_pid: None,
                },
            );
        }
        if direction == super::EndpointDirection::In {
            if let Some(length) = periodic_response_payload_length(&response)
                .filter(|length| *length > maximum_packet_size)
            {
                return Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
                    length,
                    maximum: maximum_packet_size,
                });
            }
        }
        Ok(Some(response))
    }

    /// Issues a packet-level bus reset and clears endpoint schedules.
    ///
    /// The absolute microframe clock remains monotonic across reset. Reset timing and electrical
    /// signaling are not modeled.
    ///
    /// # Errors
    /// Returns the packet-bus error if the reset cannot be issued.
    pub fn bus_reset<B: super::UsbPacketBus>(&mut self, bus: &mut B) -> Result<(), B::Error> {
        self.host.bus_reset(bus)?;
        self.periodic_transfers.clear();
        Ok(())
    }

    /// Enumerates a High-Speed device and selects its first configuration.
    ///
    /// # Errors
    /// Returns the descriptor, response and transport errors from [`super::EnumerationError`].
    pub fn enumerate<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        assigned_address: Address,
    ) -> Result<super::EnumeratedDevice, super::EnumerationError<B::Error>> {
        self.enumerate_with_retries(bus, assigned_address, NonZeroUsize::MIN)
    }

    /// Enumerates a High-Speed device with bounded retries for unanswered control transactions.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::enumerate`].
    pub fn enumerate_with_retries<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        assigned_address: Address,
        attempts: NonZeroUsize,
    ) -> Result<super::EnumeratedDevice, super::EnumerationError<B::Error>> {
        self.host.enumerate_with_retries_at_speed(
            bus,
            assigned_address,
            attempts,
            super::DescriptorSpeed::High,
        )
    }

    /// Reads the device's two-byte status over endpoint zero.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn get_device_status<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
    ) -> Result<u16, super::StandardRequestError<B::Error>> {
        self.host.get_device_status(bus, address)
    }

    /// Reads the device's selected configuration value over endpoint zero.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn get_configuration<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
    ) -> Result<u8, super::StandardRequestError<B::Error>> {
        self.host.get_configuration(bus, address)
    }

    /// Selects a configuration value, or zero to unconfigure the device.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn set_configuration<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        configuration: u8,
    ) -> Result<(), super::StandardRequestError<B::Error>> {
        self.host.set_configuration(bus, address, configuration)?;
        self.reset_periodic_transfers(address);
        Ok(())
    }

    /// Reads an interface's two-byte status over endpoint zero.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn get_interface_status<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        interface_number: u8,
    ) -> Result<u16, super::StandardRequestError<B::Error>> {
        self.host
            .get_interface_status(bus, address, interface_number)
    }

    /// Reads the two-byte status of an endpoint over endpoint zero.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn get_endpoint_status<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Result<u16, super::StandardRequestError<B::Error>> {
        self.host
            .get_endpoint_status(bus, address, endpoint, direction)
    }

    /// Sets the endpoint halt feature over endpoint zero.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn set_endpoint_halt<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Result<(), super::StandardRequestError<B::Error>> {
        self.host
            .set_endpoint_halt(bus, address, endpoint, direction)
    }

    /// Clears the endpoint halt feature and restarts its data toggle at DATA0.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn clear_endpoint_halt<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Result<(), super::StandardRequestError<B::Error>> {
        self.host
            .clear_endpoint_halt(bus, address, endpoint, direction)
    }

    /// Enables or disables the configured device's remote-wakeup feature.
    ///
    /// This models Chapter 9 feature state; it does not generate electrical wakeup signaling.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn set_remote_wakeup<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        enabled: bool,
    ) -> Result<(), super::StandardRequestError<B::Error>> {
        self.host.set_remote_wakeup(bus, address, enabled)
    }

    /// Reads an interface's current alternate setting over endpoint zero.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn get_interface<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        interface_number: u8,
    ) -> Result<u8, super::StandardRequestError<B::Error>> {
        self.host.get_interface(bus, address, interface_number)
    }

    /// Selects an alternate setting for an interface over endpoint zero.
    ///
    /// # Errors
    /// Returns the standard-request response or packet-bus error from
    /// [`super::StandardRequestError`].
    pub fn set_interface<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        interface_number: u8,
        alternate_setting: u8,
    ) -> Result<(), super::StandardRequestError<B::Error>> {
        self.host
            .set_interface(bus, address, interface_number, alternate_setting)?;
        self.reset_periodic_transfers(address);
        Ok(())
    }

    /// Polls an active interrupt IN endpoint when its descriptor interval is due.
    ///
    /// The first poll is immediately due. Later poll opportunities use `2^(bInterval - 1)` microframes.
    /// A high-bandwidth interrupt descriptor permits up to its advertised one to three transactions
    /// in the same microframe; repeat the call with the same ordinal to use those opportunities. A
    /// due opportunity is consumed even when the device returns no data. `microframe` must not precede
    /// any microframe previously supplied to this host. Returns `None` without bus traffic when not
    /// due.
    ///
    /// # Errors
    /// Returns [`HighSpeedPeriodicTransferError::EndpointNotActive`] for an inactive endpoint,
    /// [`HighSpeedPeriodicTransferError::NotInterruptEndpoint`] for another transfer type,
    /// [`HighSpeedPeriodicTransferError::NonMonotonicMicroframe`] for a regressing timepoint,
    /// [`HighSpeedPeriodicTransferError::PayloadTooLarge`] for oversized IN data, or
    /// [`HighSpeedPeriodicTransferError::Bus`] if the packet transport fails.
    pub fn poll_interrupt_in<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: super::Address,
        endpoint: super::Endpoint,
        microframe: HighSpeedMicroframe,
    ) -> Result<Option<super::HostTransactionResponse>, HighSpeedPeriodicTransferError<B::Error>>
    {
        self.transact_periodic(
            bus,
            address,
            endpoint,
            microframe,
            PeriodicTransferType::Interrupt,
            PeriodicTransfer::In,
        )
    }

    /// Sends an interrupt OUT payload when its descriptor interval is due.
    ///
    /// The first transfer is immediately due. Later opportunities use `2^(bInterval - 1)` microframes.
    /// A high-bandwidth interrupt descriptor permits up to its advertised one to three transactions
    /// in the same microframe; repeat the call with the same ordinal to use those opportunities. A
    /// due opportunity is consumed after a successful packet exchange. The host applies the endpoint
    /// DATA toggle and ACK handling; `microframe` must not regress. Returns `None` without bus traffic
    /// when not due.
    ///
    /// # Errors
    /// Returns [`HighSpeedPeriodicTransferError::EndpointNotActive`] for an inactive endpoint,
    /// [`HighSpeedPeriodicTransferError::NotInterruptEndpoint`] for another transfer type,
    /// [`HighSpeedPeriodicTransferError::PayloadTooLarge`] above the descriptor limit,
    /// [`HighSpeedPeriodicTransferError::NonMonotonicMicroframe`] for a regressing timepoint, or
    /// [`HighSpeedPeriodicTransferError::Bus`] if the packet transport fails.
    pub fn send_interrupt_out<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: super::Address,
        endpoint: super::Endpoint,
        microframe: HighSpeedMicroframe,
        payload: Vec<u8>,
    ) -> Result<Option<super::HostTransactionResponse>, HighSpeedPeriodicTransferError<B::Error>>
    {
        self.transact_periodic(
            bus,
            address,
            endpoint,
            microframe,
            PeriodicTransferType::Interrupt,
            PeriodicTransfer::Out(payload),
        )
    }

    /// Polls an active isochronous IN endpoint when its descriptor interval is due.
    ///
    /// The first poll is immediately due. Later polls use `2^(bInterval - 1)` microframes. Up to
    /// the descriptor's one-to-three transactions may be polled in one microframe. The first DATA
    /// PID announces the actual count; subsequent PIDs must count down to DATA0. DATA0, a short
    /// packet, no response, an invalid response or a transport error ends that endpoint's IN
    /// transactions for the microframe. No ACK, retry or duplicate suppression is used.
    /// `microframe` must not precede a previously supplied timepoint.
    /// Returns `None` without bus traffic when not due.
    ///
    /// # Errors
    /// Returns [`HighSpeedPeriodicTransferError::EndpointNotActive`] for an inactive endpoint,
    /// [`HighSpeedPeriodicTransferError::NotIsochronousEndpoint`] for another transfer type,
    /// [`HighSpeedPeriodicTransferError::NonMonotonicMicroframe`] for a regressing timepoint,
    /// [`HighSpeedPeriodicTransferError::PayloadTooLarge`] for oversized IN data, or
    /// [`HighSpeedPeriodicTransferError::Bus`] if the packet transport fails.
    pub fn poll_isochronous_in<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: super::Address,
        endpoint: super::Endpoint,
        microframe: HighSpeedMicroframe,
    ) -> Result<Option<super::HostTransactionResponse>, HighSpeedPeriodicTransferError<B::Error>>
    {
        self.transact_periodic(
            bus,
            address,
            endpoint,
            microframe,
            PeriodicTransferType::Isochronous,
            PeriodicTransfer::In,
        )
    }

    /// Sends an entire isochronous OUT microframe burst, split at the descriptor's packet size.
    ///
    /// The actual payload length selects one to three transactions and their terminal DATA PID.
    /// An empty payload sends one DATA0 zero-length packet. The entire service opportunity is
    /// consumed before bus I/O, including on errors; no retry or later continuation is scheduled.
    /// Returns `None` without traffic when not due or when this endpoint was already used in the
    /// supplied microframe. An unexpected response stops the burst and is included in the result.
    /// Model-device payload delivery remains staged until the caller advances the bus to a newer
    /// microframe via [`super::UsbPacketBus::set_high_speed_microframe`].
    ///
    /// # Errors
    /// Returns a periodic endpoint/type/timepoint error, [`HighSpeedPeriodicTransferError::PayloadTooLarge`]
    /// if the payload exceeds the descriptor's total microframe capacity, or the transport error.
    pub fn send_isochronous_out_burst<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: super::Address,
        endpoint: super::Endpoint,
        microframe: HighSpeedMicroframe,
        payload: &[u8],
    ) -> Result<Option<Vec<super::HostTransactionResponse>>, HighSpeedPeriodicTransferError<B::Error>>
    {
        let direction = super::EndpointDirection::Out;
        let descriptor = self
            .host
            .endpoint_descriptor(address, endpoint, direction)
            .ok_or(HighSpeedPeriodicTransferError::EndpointNotActive {
                endpoint,
                direction,
            })?;
        if descriptor.transfer_type() != super::EndpointTransferType::Isochronous {
            return Err(HighSpeedPeriodicTransferError::NotIsochronousEndpoint {
                endpoint,
                direction,
            });
        }
        let packet_size = descriptor_isochronous_packet_size(descriptor.maximum_packet_size());
        let maximum_transactions =
            descriptor_isochronous_transactions(descriptor.maximum_packet_size());
        let maximum = packet_size * usize::from(maximum_transactions);
        if payload.len() > maximum {
            return Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
                length: payload.len(),
                maximum,
            });
        }
        if let Some(previous) = self.microframe_regresses(microframe) {
            return Err(HighSpeedPeriodicTransferError::NonMonotonicMicroframe {
                previous,
                current: microframe.ordinal(),
            });
        }
        let key = (address, endpoint, direction);
        if self
            .periodic_transfers
            .get(&key)
            .is_some_and(|schedule| schedule.microframe == microframe)
            || !self.periodic_transfer_is_due(
                key,
                microframe,
                periodic_interval_microframes(descriptor.interval()),
                maximum_transactions,
            )
        {
            self.record_microframe(microframe);
            return Ok(None);
        }
        // Descriptor validation bounds this conversion to 1..=3, even for a zero-length burst.
        let count = if payload.len() > packet_size * 2 {
            3
        } else if payload.len() > packet_size {
            2
        } else {
            1
        };
        self.periodic_transfers.insert(
            key,
            PeriodicTransferSchedule {
                microframe,
                transactions: maximum_transactions,
                next_in_pid: None,
            },
        );
        self.record_microframe(microframe);
        bus.set_high_speed_microframe(microframe.ordinal());
        let mut responses = Vec::with_capacity(usize::from(count));
        for index in 0..count {
            let start = usize::from(index) * packet_size;
            let end = (start + packet_size).min(payload.len());
            let response = self.host.send_isochronous_out_with_pid(
                bus,
                address,
                endpoint,
                isochronous_out_pid(count, index),
                payload[start..end].to_vec(),
            )?;
            let complete = response == super::HostTransactionResponse::IsochronousOut;
            responses.push(response);
            if !complete {
                break;
            }
        }
        Ok(Some(responses))
    }

    /// Sends one transaction of a descriptor-maximum isochronous OUT burst when its interval is due.
    ///
    /// Call this exactly the descriptor's transaction count in the same microframe to complete the
    /// burst. Use [`Self::send_isochronous_out_burst`] when the actual count varies.
    ///
    /// The first transfer is immediately due. Later transfers use `2^(bInterval - 1)` microframes.
    /// Up to the descriptor's one-to-three transactions may be sent in one microframe, using the
    /// High-Speed isochronous OUT PID sequence. Transactions complete without ACK or retry.
    /// `microframe` must not precede a previously supplied timepoint. Returns `None` without bus
    /// traffic when not due.
    ///
    /// # Errors
    /// Returns [`HighSpeedPeriodicTransferError::EndpointNotActive`] for an inactive endpoint,
    /// [`HighSpeedPeriodicTransferError::NotIsochronousEndpoint`] for another transfer type,
    /// [`HighSpeedPeriodicTransferError::PayloadTooLarge`] above the descriptor limit,
    /// [`HighSpeedPeriodicTransferError::NonMonotonicMicroframe`] for a regressing timepoint, or
    /// [`HighSpeedPeriodicTransferError::Bus`] if the packet transport fails.
    pub fn send_isochronous_out<B: super::UsbPacketBus>(
        &mut self,
        bus: &mut B,
        address: super::Address,
        endpoint: super::Endpoint,
        microframe: HighSpeedMicroframe,
        payload: Vec<u8>,
    ) -> Result<Option<super::HostTransactionResponse>, HighSpeedPeriodicTransferError<B::Error>>
    {
        self.transact_periodic(
            bus,
            address,
            endpoint,
            microframe,
            PeriodicTransferType::Isochronous,
            PeriodicTransfer::Out(payload),
        )
    }
}
