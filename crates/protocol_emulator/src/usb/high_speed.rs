// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Packet-level USB 2.0 High-Speed bulk OUT endpoint flow control.
//!
//! This module models the endpoint's DATA toggle and finite receive buffer. It does not model a
//! host controller, packet timing, retries, address/configuration state, or the High-Speed PHY.

use std::collections::VecDeque;

use super::{DataPid, HandshakePid, PacketKind, TokenPid, UsbPacket};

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
        if buffer_capacity == 0 {
            return Err(HighSpeedBulkOutError::InvalidBufferCapacity);
        }
        Ok(Self {
            buffer_capacity,
            expected_toggle: DataToggle::Zero,
            halted: false,
            received_payloads: VecDeque::new(),
        })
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
        if self.halted {
            return Ok(HandshakePid::Stall);
        }
        if self.has_buffer_space() {
            Ok(HandshakePid::Ack)
        } else {
            Ok(HandshakePid::Nak)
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
        if payload.len() > HIGH_SPEED_BULK_MAX_PACKET_SIZE {
            return Err(HighSpeedBulkOutError::PayloadTooLarge {
                length: payload.len(),
                maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
            });
        }
        if !matches!(pid, DataPid::Data0 | DataPid::Data1) {
            return Err(HighSpeedBulkOutError::UnsupportedDataPid(*pid));
        }
        if *pid != self.expected_toggle.pid() {
            return Ok(HandshakePid::Ack);
        }
        if !self.has_buffer_space() {
            return Ok(HandshakePid::Nak);
        }

        self.received_payloads.push_back(payload.clone());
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
