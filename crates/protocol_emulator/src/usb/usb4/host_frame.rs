// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Host Interface Frame Mode packetization and CRC, USB4 v2.0 November 2025
//! §§12.1.3, 12.3.2.1, Table 12-1, Table 6-1 and Appendix A.7.
//!
//! This is the frame-format boundary, not a descriptor-ring or PCIe implementation.
//! Receive decoding accepts a complete frame's ordered packets; it does not implement
//! §12.4.2.1 descriptor posting/overflow policies. End-to-end flow control, descriptor
//! DMA, interrupts, ring ownership and scheduling remain external.

use super::packet::TunneledPacket;
use super::{HopId, TunneledHeader, Usb4Error};

/// Invalid frame format, segmentation or end-to-end integrity.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FrameError {
    /// SOF and EOF must be different and both in 1..=14; zero denotes middle.
    #[error("invalid SOF/EOF PDF pair ({start}, {end})")]
    Pdf { start: u8, end: u8 },
    /// A frame must contain 1..=4096 bytes, excluding its four CRC bytes.
    #[error("invalid frame byte count {0}")]
    Length(usize),
    /// A frame requires at least an EOF packet.
    #[error("frame has no packets")]
    Empty,
    /// Packet HopID or SOF/middle/EOF classification is inconsistent.
    #[error("invalid frame packet at index {0}")]
    PacketOrder(usize),
    /// Final packet must contain all four CRC bytes.
    #[error("EOF packet has fewer than four CRC bytes")]
    ShortCrc,
    /// Frame data failed its CRC32C check.
    #[error("frame CRC32C mismatch")]
    Crc,
    /// Header fields cannot describe a tunneled packet.
    #[error("frame transport header: {0}")]
    Header(#[from] Usb4Error),
}

/// PDF values configured by the host for this frame format, not invented constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramePdfs {
    start: u8,
    end: u8,
}

impl FramePdfs {
    /// Validates the descriptor's SOF/EOF PDF pair. The caller must additionally avoid
    /// PDF 14 if a PM-capable path shares a lane (§12.3.1 Connection Manager note).
    ///
    /// # Errors
    /// Returns `Pdf` for zero, values above 14, or identical SOF/EOF values.
    pub const fn new(start: u8, end: u8) -> Result<Self, FrameError> {
        if start == 0 || end == 0 || start > 14 || end > 14 || start == end {
            return Err(FrameError::Pdf { start, end });
        }
        Ok(Self { start, end })
    }

    /// Segments a frame into <=256-byte payloads, keeping the complete CRC in the EOF
    /// packet. EOF may contain only CRC. Padding is added later by the wire codec.
    ///
    /// # Errors
    /// Returns `Length` outside 1..=4096 bytes or `Header` for control HopID zero.
    pub fn segment(self, hop: HopId, frame: &[u8]) -> Result<Vec<TunneledPacket>, FrameError> {
        if frame.is_empty() || frame.len() > 4096 {
            return Err(FrameError::Length(frame.len()));
        }
        let mut packets = Vec::new();
        let mut remaining = frame;
        while remaining.len() > 252 {
            let length = remaining.len().min(256);
            let pdf = if packets.is_empty() { self.start } else { 0 };
            packets.push(make_packet(pdf, hop, &remaining[..length])?);
            remaining = &remaining[length..];
        }
        let mut final_payload = remaining.to_vec();
        final_payload.extend(crc32c(frame).to_le_bytes());
        packets.push(make_packet(self.end, hop, &final_payload)?);
        Ok(packets)
    }

    /// Validates one complete, ordered frame and removes its CRC. No partial data is
    /// returned on error. Routing may change HopIDs before arrival; all received packets
    /// must match the caller's local ring HopID.
    ///
    /// # Errors
    /// Returns `Empty`, `PacketOrder`, `ShortCrc`, `Length` or `Crc`.
    pub fn decode(self, hop: HopId, packets: &[TunneledPacket]) -> Result<Vec<u8>, FrameError> {
        if packets.is_empty() {
            return Err(FrameError::Empty);
        }
        let mut frame = Vec::new();
        for (index, packet) in packets.iter().enumerate() {
            let last = index == packets.len() - 1;
            let expected = if last {
                self.end
            } else if index == 0 {
                self.start
            } else {
                0
            };
            let pdf = packet.header().raw().to_be_bytes()[0] >> 4;
            if packet.header().hop_id() != hop || pdf != expected {
                return Err(FrameError::PacketOrder(index));
            }
            let payload = packet.payload();
            let count = if last {
                payload.len().checked_sub(4).ok_or(FrameError::ShortCrc)?
            } else {
                payload.len()
            };
            if frame.len() + count > 4096 {
                return Err(FrameError::Length(frame.len() + count));
            }
            frame.extend_from_slice(&payload[..count]);
            if last {
                let received = [
                    payload[count],
                    payload[count + 1],
                    payload[count + 2],
                    payload[count + 3],
                ];
                if crc32c(&frame).to_le_bytes() != received {
                    return Err(FrameError::Crc);
                }
            }
        }
        if frame.is_empty() {
            return Err(FrameError::Length(0));
        }
        Ok(frame)
    }
}

fn make_packet(pdf: u8, hop: HopId, payload: &[u8]) -> Result<TunneledPacket, FrameError> {
    // Segmentation above bounds this to 1..=256; fixed storage preserves that proof.
    let header = TunneledHeader::new(pdf, hop, payload.len() as u16)?;
    let mut storage = [0; 256];
    storage[..payload.len()].copy_from_slice(payload);
    Ok(TunneledPacket::from_storage(header, storage))
}

pub(super) fn crc32c(bytes: &[u8]) -> u32 {
    let mut remainder = u32::MAX;
    for byte in bytes {
        remainder ^= u32::from(*byte);
        for _ in 0..8 {
            remainder = if remainder & 1 == 0 {
                remainder >> 1
            } else {
                (remainder >> 1) ^ 0x82f6_3b78
            };
        }
    }
    !remainder
}
