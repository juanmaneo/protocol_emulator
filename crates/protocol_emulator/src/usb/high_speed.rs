// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Packet-level USB 2.0 High-Speed bulk OUT endpoint flow control.
//!
//! The endpoint model tracks DATA toggles and a finite receive buffer; the device model routes one
//! configured address/endpoint and pairs OUT tokens with DATA packets. This module does not model
//! enumeration, endpoint descriptors, host retries, packet timing, or the High-Speed PHY.

use std::collections::VecDeque;

use super::{
    Address, DataPid, Endpoint, HandshakePid, PacketError, PacketKind, TokenPid, UsbPacket,
};

/// Maximum packet size for a USB 2.0 High-Speed bulk endpoint, in bytes.
pub const HIGH_SPEED_BULK_MAX_PACKET_SIZE: usize = 512;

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
pub struct HighSpeedBulkOutEndpoint {
    buffer_capacity: usize,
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
            Ok(()) => Ok(Self::with_validated_capacity(buffer_capacity)),
            Err(error) => Err(error),
        }
    }

    const fn with_validated_capacity(buffer_capacity: usize) -> Self {
        Self {
            buffer_capacity,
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
        if payload.len() > HIGH_SPEED_BULK_MAX_PACKET_SIZE {
            return Err(HighSpeedBulkOutError::PayloadTooLarge {
                length: payload.len(),
                maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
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
            Ok(()) => HighSpeedBulkOutEndpoint::with_validated_capacity(buffer_capacity),
            Err(buffer_error) => {
                return Err(HighSpeedBulkOutDeviceError::Endpoint(buffer_error));
            }
        };
        Ok(Self {
            address: validated_address,
            endpoint_number: validated_endpoint_number,
            endpoint: validated_endpoint,
            pending_transaction: PendingTransaction::Idle,
        })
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
