// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Gen1 DPH/DPP association: USB 3.2 Rev 1.1 §§7.2.4.1.9, 7.2.4.1.12, 8.6.
use super::Symbol;
use super::packet::{DataPayload, HeaderPacket, LinkControl, PacketError};

/// A complete link transfer, before endpoint/burst processing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gen1Transfer {
    header: HeaderPacket,
    payload: Option<DataPayload>,
}

/// Packet association or integrity failure.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TransferError {
    /// Header or payload wire integrity failed.
    #[error("packet integrity: {0}")]
    Packet(#[from] PacketError),
    /// An ordinary DPH was not immediately followed by its DPP.
    #[error("non-delayed data header requires its immediate payload")]
    MissingPayload,
    /// Header type or Deferred flag does not permit an accompanying DPP.
    #[error("payload follows a non-data or deferred header")]
    UnexpectedPayload,
    /// Header's Data Length differs from the actual DPP size or exceeds 1024.
    #[error("DPH length {declared} differs from DPP length {actual}")]
    DataLength { declared: usize, actual: usize },
}

impl Gen1Transfer {
    /// Associates a DPH with its DPP. DL permits omission on replay but does not forbid
    /// an accompanying DPP; DF denotes a header-only deferred packet. Other types remain opaque.
    ///
    /// # Errors
    /// Returns missing/unexpected payload or a DPH Data Length violation.
    pub fn new(header: HeaderPacket, payload: Option<DataPayload>) -> Result<Self, TransferError> {
        let permits_payload = header.information()[0] & 31 == 8 && !header.control().deferred();
        let info = header.information();
        let declared = usize::from(u16::from_le_bytes([info[6], info[7]]));
        if info[0] & 31 == 8 && declared > 1024 {
            return Err(TransferError::DataLength {
                declared,
                actual: payload.as_ref().map_or(0, |data| data.bytes().len()),
            });
        }
        match &payload {
            None if permits_payload && !header.control().delayed() => {
                return Err(TransferError::MissingPayload);
            }
            Some(_) if !permits_payload => return Err(TransferError::UnexpectedPayload),
            Some(data) if declared != data.bytes().len() => {
                return Err(TransferError::DataLength {
                    declared,
                    actual: data.bytes().len(),
                });
            }
            _ => {}
        }
        Ok(Self { header, payload })
    }

    /// Returns the link header, including its actual sequence number.
    #[must_use]
    pub const fn header(&self) -> HeaderPacket {
        self.header
    }

    /// Borrows the associated, CRC-validated DPP if this transfer has one.
    #[must_use]
    pub const fn payload(&self) -> Option<&DataPayload> {
        self.payload.as_ref()
    }

    /// Returns contiguous header/DPP symbols; no command can be inserted between them.
    #[must_use]
    pub fn symbols(&self) -> Vec<Symbol> {
        let mut symbols = self.header.symbols();
        if let Some(payload) = &self.payload {
            symbols.extend(payload.symbols());
        }
        symbols
    }

    // Internal endpoint builders own type, length and link flags by construction;
    // unlike the opaque public constructor, they cannot express an invalid association.
    pub(super) fn endpoint(mut information: [u8; 12], payload: Option<DataPayload>) -> Self {
        let kind = if let Some(data) = &payload {
            // DataPayload is bounded to 1024 bytes, so the wire length is lossless.
            let length = data.bytes().len() as u16;
            information[6..8].copy_from_slice(&length.to_le_bytes());
            8
        } else {
            4
        };
        information[0] = (information[0] & 0xe0) | kind;
        Self {
            header: HeaderPacket::new(information, LinkControl::endpoint()),
            payload,
        }
    }

    pub(super) fn decode_payload(
        header: HeaderPacket,
        symbols: &[Symbol],
    ) -> Result<Self, TransferError> {
        let payload = if symbols.is_empty() {
            None
        } else {
            Some(DataPayload::decode(symbols)?)
        };
        Self::new(header, payload)
    }

    pub(super) const fn with_header(mut self, header: HeaderPacket) -> Self {
        self.header = header;
        self
    }
}
