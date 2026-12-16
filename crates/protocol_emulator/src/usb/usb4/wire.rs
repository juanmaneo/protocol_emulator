// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! USB4 v2.0 (November 2025) Transport Layer formats, §§5.1.2–5.1.3.3.
//!
//! DWs use the specification's numeric bit positions, header first. Payload bytes
//! map MSB first within a DW (also the host-buffer mapping in §12.1.1). These are
//! logical-layer inputs, not lane symbols: bit swap, scrambling, FEC and lane striping
//! are external. There is no invented transport-wide payload CRC: HEC covers only
//! the header, and ECC covers only the specified credit record/sync payload DWs.

use super::packet::TunneledPacket;
use super::{HopId, TunneledHeader, Usb4Error, correct_header, header_hec};

/// A logical transport format or integrity error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WireError {
    /// Header correction/classification failed.
    #[error("transport header: {0}")]
    Header(#[from] Usb4Error),

    /// Packet DW count or number of credit records is invalid.
    #[error("invalid transport length {0}")]
    Length(usize),
    /// The corrected header describes a different packet type.
    #[error("unexpected transport packet kind: {0:08x}")]
    Kind(u32),
    /// A record or sync payload cannot be corrected by a single-bit change.
    #[error("uncorrectable credit ECC: {0:08x}")]
    Ecc(u32),
}

/// Which credit counter is addressed. Shared credit ignores the HopID field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreditTarget {
    /// Dedicated/restricted path counter, including the control path (HopID zero).
    Path(HopId),
    /// Adapter-wide shared-buffer counter.
    Shared,
}

/// Absolute modulo-256 credits allocated, not a credit increment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreditGrantRecord {
    /// The path or shared pool addressed by this record.
    pub target: CreditTarget,
    /// PCA/SCA value since initialization.
    pub credits: u8,
}

impl CreditGrantRecord {
    /// Encodes Table 5-6, with reserved fields zero and ECC over bits 31 through 8.
    #[must_use]
    pub fn word(self) -> u32 {
        let target = match self.target {
            CreditTarget::Path(hop) => u32::from(hop.get()) << 16,
            CreditTarget::Shared => 1 << 31,
        };
        ecc_word(target | (u32::from(self.credits) << 8))
    }

    /// Corrects any single-bit record error and ignores reserved bits.
    ///
    /// # Errors
    /// Returns `Ecc` when no single-bit correction validates the record.
    pub fn decode(received: u32) -> Result<Self, WireError> {
        let corrected = correct_ecc(received)?;
        let target = if corrected & (1 << 31) != 0 {
            CreditTarget::Shared
        } else {
            CreditTarget::Path(HopId(corrected.to_be_bytes()[1] & 0x7f))
        };
        Ok(Self {
            target,
            credits: corrected.to_be_bytes()[2],
        })
    }
}

/// Tables 5-7 through 5-10: the number of packets actually transmitted before this sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreditSync {
    /// Path PCC or shared SCC selector.
    pub target: CreditTarget,
    /// Modulo-256 count; queued but unsent packets must not be included.
    pub consumed: u8,
}

impl CreditSync {
    /// Encodes the exact two-DW sync packet.
    #[must_use]
    pub fn dwords(self) -> [u32; 2] {
        let fields = match self.target {
            CreditTarget::Path(hop) => 0x0800_0400 | (u32::from(hop.get()) << 16),
            CreditTarget::Shared => 0x2001_0400,
        };
        [
            fields | u32::from(header_hec(fields)),
            ecc_word(u32::from(self.consumed) << 8),
        ]
    }

    /// Checks length, HEC, type and payload ECC, correcting single-bit errors independently.
    ///
    /// # Errors
    /// Returns `Length`, `Header`, `Kind` or `Ecc`.
    pub fn decode(dwords: &[u32]) -> Result<Self, WireError> {
        if dwords.len() != 2 {
            return Err(WireError::Length(dwords.len()));
        }
        let header = correct_header(dwords[0])?;
        let kind = header & 0xf87f_ff00;
        let target = if kind == 0x2001_0400 {
            CreditTarget::Shared
        } else if kind & 0xff80_ffff == 0x0800_0400 {
            CreditTarget::Path(HopId(header.to_be_bytes()[1] & 0x7f))
        } else {
            return Err(WireError::Kind(header));
        };
        let payload = correct_ecc(dwords[1])?;
        Ok(Self {
            target,
            consumed: payload.to_be_bytes()[2],
        })
    }
}

/// Encodes 1..=64 ordered records (Table 5-5); length zero encodes 64 records.
///
/// # Errors
/// Returns `Length` for zero or more than 64 records.
pub fn encode_grants(records: &[CreditGrantRecord]) -> Result<Vec<u32>, WireError> {
    if records.is_empty() || records.len() > 64 {
        return Err(WireError::Length(records.len()));
    }
    let length = records.len() * 4;
    let encoded_length = length.to_le_bytes()[0];
    let fields = 0x1001_0000 | (u32::from(encoded_length) << 8);
    let mut result = vec![fields | u32::from(header_hec(fields))];
    result.extend(records.iter().map(|record| record.word()));
    Ok(result)
}

/// Decodes a Credit Grant Packet. Per §5.3.2.1.3 a corrupt record is reported separately:
/// it must be dropped without discarding other valid records, preserving their order.
///
/// # Errors
/// The outer result is `Length`, `Header` or `Kind` for the packet; individual results
/// are `Ecc`. Multi-bit corruption can alias a valid codeword, as with any ECC.
pub fn decode_grants(
    dwords: &[u32],
) -> Result<Vec<Result<CreditGrantRecord, WireError>>, WireError> {
    let header = checked_length(dwords)?;
    if header & 0xf87f_0000 != 0x1001_0000 {
        return Err(WireError::Kind(header));
    }
    if header.to_be_bytes()[2] & 3 != 0 {
        return Err(WireError::Length(dwords.len()));
    }
    Ok(dwords[1..]
        .iter()
        .copied()
        .map(CreditGrantRecord::decode)
        .collect())
}

/// Encodes a complete tunneled transport packet with zero-filled alignment padding.
/// This does not add a protocol-specific payload CRC or frame boundary.
#[must_use]
pub fn encode_tunneled(packet: &TunneledPacket) -> Vec<u32> {
    let mut result = vec![packet.header().raw()];
    for chunk in packet.payload().chunks(4) {
        let mut bytes = [0; 4];
        bytes[..chunk.len()].copy_from_slice(chunk);
        result.push(u32::from_be_bytes(bytes));
    }
    result
}

/// Removes 0..=3 padding bytes, whose values are deliberately not checked (§5.1.2.2).
/// Header HEC is checked; payload integrity belongs to the relevant protocol adapter.
///
/// # Errors
/// Returns `Length` or `Header` when the complete aligned input is invalid.
pub fn decode_tunneled(dwords: &[u32]) -> Result<TunneledPacket, WireError> {
    let raw = checked_length(dwords)?;
    let header = TunneledHeader::decode(raw)?;
    let bytes: Vec<_> = dwords[1..]
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect();
    let mut storage = [0; 256];
    let length = usize::from(header.payload_length());
    storage[..length].copy_from_slice(&bytes[..length]);
    Ok(TunneledPacket::from_storage(header, storage))
}

fn checked_length(dwords: &[u32]) -> Result<u32, WireError> {
    let Some(raw) = dwords.first() else {
        return Err(WireError::Length(0));
    };
    let header = correct_header(*raw)?;
    let length = match header.to_be_bytes()[2] {
        0 => 256,
        value => usize::from(value),
    };
    if dwords.len() != 1 + length.div_ceil(4) {
        return Err(WireError::Length(dwords.len()));
    }
    Ok(header)
}

fn ecc_word(fields: u32) -> u32 {
    fields | u32::from(header_hec(fields) ^ 0x55)
}

fn correct_ecc(received: u32) -> Result<u32, WireError> {
    correct_header(received ^ 0x55)
        .map(|corrected| corrected ^ 0x55)
        .map_err(|_| WireError::Ecc(received))
}
