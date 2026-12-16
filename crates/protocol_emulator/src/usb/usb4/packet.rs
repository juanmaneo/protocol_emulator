// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded USB4 tunneled payloads at a lower-link packet boundary.
//!
//! Header integers use the existing Table 5-2 bit positions. Payload slices contain only
//! unpadded bytes. The lower link owns wire byte order, delimiters, padding, CRC verification
//! and abort detection; this module does not invent a USB4 wire envelope or validate a CRC.

use super::{TunneledHeader, Usb4Error};

/// Maximum unpadded tunneled payload represented by the transport header.
pub const MAX_PAYLOAD_BYTES: usize = 256;

/// Packet-boundary or payload validation failure. No partial packet is delivered on error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PacketError {
    /// Header HEC or tunneled classification failed.
    #[error("invalid tunneled header: {0}")]
    Header(#[from] Usb4Error),
    /// Unpadded payload bytes do not match the decoded header length.
    #[error("payload length {received} does not match header length {expected}")]
    LengthMismatch {
        /// Length decoded from the header.
        expected: usize,
        /// Number of supplied payload bytes.
        received: usize,
    },
    /// A second start arrived before the first frame ended or was aborted.
    #[error("a tunneled frame is already being assembled")]
    FrameInProgress,
    /// Data, end or abort arrived without a valid frame start.
    #[error("no tunneled frame is being assembled")]
    NoFrame,
    /// The lower link reported a failed payload integrity check.
    #[error("lower-link payload integrity check failed")]
    IntegrityFailure,
}

/// The lower link's payload integrity result; not a request to calculate a CRC here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PayloadIntegrity {
    /// The lower link verified this complete packet using its applicable integrity checks.
    Verified,
    /// The lower link detected corruption; discard the entire packet.
    Failed,
}

/// A validated header and exactly its unpadded payload, stored in bounded memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TunneledPacket {
    header: TunneledHeader,
    payload: [u8; MAX_PAYLOAD_BYTES],
}

impl TunneledPacket {
    /// Copies one complete unpadded payload, with no interpretation of protocol-defined bytes.
    ///
    /// # Errors
    /// Returns `LengthMismatch` unless the payload has exactly the header's 1..=256 bytes.
    pub fn new(header: TunneledHeader, payload: &[u8]) -> Result<Self, PacketError> {
        let expected = usize::from(header.payload_length());
        if payload.len() != expected {
            return Err(PacketError::LengthMismatch {
                expected,
                received: payload.len(),
            });
        }
        let mut storage = [0; MAX_PAYLOAD_BYTES];
        storage[..expected].copy_from_slice(payload);
        Ok(Self::from_storage(header, storage))
    }

    /// Returns the validated transport header.
    #[must_use]
    pub const fn header(&self) -> TunneledHeader {
        self.header
    }

    /// Borrows only the unpadded payload bytes.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload[..usize::from(self.header.payload_length())]
    }

    // The typed header always names 1..=256 bytes, all present in fixed-size storage.
    pub(super) const fn from_storage(
        header: TunneledHeader,
        payload: [u8; MAX_PAYLOAD_BYTES],
    ) -> Self {
        Self { header, payload }
    }

    pub(super) const fn rewrite_header(&mut self, header: TunneledHeader) {
        self.header = header;
    }
}

#[derive(Debug)]
struct PartialPacket {
    header: TunneledHeader,
    payload: [u8; MAX_PAYLOAD_BYTES],
    received: usize,
}

/// Assembles at most one packet from explicit lower-link start/data/end events.
///
/// Overrun, short end, failed integrity and explicit abort discard the partial frame.
/// A duplicate start is rejected without losing the original frame. After an overrun,
/// data/end events are rejected until a fresh start; errors never guess new boundaries.
#[derive(Debug, Default)]
pub struct PacketReceiver {
    partial: Option<PartialPacket>,
}

impl PacketReceiver {
    /// Creates an empty receiver with no dynamic payload allocation.
    #[must_use]
    pub const fn new() -> Self {
        Self { partial: None }
    }

    /// Starts a frame from a lower-link extracted header, correcting its HEC if possible.
    ///
    /// # Errors
    /// Returns `FrameInProgress` without replacing an active frame, or `Header` for invalid input.
    pub fn start(&mut self, raw_header: u32) -> Result<(), PacketError> {
        if self.partial.is_some() {
            return Err(PacketError::FrameInProgress);
        }
        self.partial = Some(PartialPacket {
            header: TunneledHeader::decode(raw_header)?,
            payload: [0; MAX_PAYLOAD_BYTES],
            received: 0,
        });
        Ok(())
    }

    /// Appends a chunk of unpadded payload; empty chunks have no effect inside a frame.
    ///
    /// # Errors
    /// Returns `NoFrame` outside a frame or `LengthMismatch` on overrun, discarding that frame.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), PacketError> {
        let partial = self.partial.as_mut().ok_or(PacketError::NoFrame)?;
        let received = partial.received.saturating_add(bytes.len());
        let expected = usize::from(partial.header.payload_length());
        if received > expected {
            self.partial = None;
            return Err(PacketError::LengthMismatch { expected, received });
        }
        partial.payload[partial.received..received].copy_from_slice(bytes);
        partial.received = received;
        Ok(())
    }

    /// Ends a frame and publishes it only after complete length and lower-link integrity checks.
    ///
    /// # Errors
    /// Returns `NoFrame`, `IntegrityFailure`, or `LengthMismatch` for a short packet.
    /// A frame, if present, is consumed on both success and failure.
    pub fn finish(&mut self, integrity: PayloadIntegrity) -> Result<TunneledPacket, PacketError> {
        let partial = self.partial.take().ok_or(PacketError::NoFrame)?;
        if integrity == PayloadIntegrity::Failed {
            return Err(PacketError::IntegrityFailure);
        }
        TunneledPacket::new(partial.header, &partial.payload[..partial.received])
    }

    /// Discards a frame after an explicit lower-link abort or loss of packet alignment.
    ///
    /// # Errors
    /// Returns `NoFrame` if there was no partial frame to discard.
    pub fn abort(&mut self) -> Result<(), PacketError> {
        self.partial.take().ok_or(PacketError::NoFrame)?;
        Ok(())
    }
}
