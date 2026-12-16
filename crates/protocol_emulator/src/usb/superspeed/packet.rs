// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Gen1 packet symbols, USB 3.2 Rev 1.1 §§7.2.1.1–7.2.1.2, Tables 7-1/7-2.
//!
//! Inputs are aligned, decoded and descrambled symbols, not electrical samples.
//! The header's twelve information bytes are opaque protocol-layer data. DPP decoding
//! requires the caller to have accepted its immediately preceding DPH (§7.2.4.1.9).
//! No DPH/DPP scheduling, endpoint semantics, babble timer or PHY is implied.

use super::Symbol;
use super::framing::{Gen1Framing, Gen1FramingError};
use super::link_commands::{Gen1HeaderSequenceNumber, Gen1LinkError, validate_crc5, with_crc5};

/// Packet validation failure; a failed decode never delivers partial payload data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PacketError {
    /// The complete packet has an invalid symbol count.
    #[error("invalid packet symbol count: {0}")]
    Length(usize),
    /// An information or CRC byte was a control symbol.
    #[error("expected data at symbol {0}")]
    ExpectedData(usize),
    /// An ordered set was unrecognizable.
    #[error("packet framing: {0}")]
    Framing(#[from] Gen1FramingError),
    /// A recognizable ordered set is not valid in this position.
    #[error("unexpected packet framing: {0:?}")]
    UnexpectedFraming(Gen1Framing),
    /// The link control word failed its CRC or range check.
    #[error("link control word: {0}")]
    Link(#[from] Gen1LinkError),
    /// The header CRC16 is incorrect.
    #[error("header CRC16 mismatch")]
    HeaderCrc,
    /// The data CRC32 is incorrect.
    #[error("payload CRC32 mismatch")]
    PayloadCrc,
    /// DPPABORT explicitly nullified the received payload.
    #[error("payload was aborted")]
    Aborted,
    /// The three-bit hub depth cannot represent the requested value.
    #[error("hub depth {0} exceeds seven")]
    HubDepth(u8),
}

/// Gen1 link control word, retaining received reserved bits covered by its CRC5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkControl(u16);

impl LinkControl {
    /// Creates a control word with reserved bits zero.
    ///
    /// # Errors
    /// Returns `HubDepth` if `hub_depth` exceeds seven.
    pub fn new(
        sequence: Gen1HeaderSequenceNumber,
        hub_depth: u8,
        delayed: bool,
        deferred: bool,
    ) -> Result<Self, PacketError> {
        if hub_depth > 7 {
            return Err(PacketError::HubDepth(hub_depth));
        }
        Ok(Self(with_crc5(
            u16::from(sequence.get())
                | (u16::from(hub_depth) << 6)
                | (u16::from(delayed) << 9)
                | (u16::from(deferred) << 10),
        )))
    }

    /// Validates all eleven information bits, including reserved bits.
    ///
    /// # Errors
    /// Returns `Link` if the CRC5 fails.
    pub fn decode(word: u16) -> Result<Self, PacketError> {
        validate_crc5(word)?;
        Ok(Self(word))
    }

    /// Returns the full word, least significant byte transmitted first.
    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Returns the three-bit sequence number.
    #[must_use]
    pub const fn sequence(self) -> u8 {
        self.0.to_le_bytes()[0] & 7
    }

    /// Returns the delay flag used on retries.
    #[must_use]
    pub const fn delayed(self) -> bool {
        self.0 & 0x200 != 0
    }

    /// Returns the deferred flag, which forbids an accompanying DPP.
    #[must_use]
    pub const fn deferred(self) -> bool {
        self.0 & 0x400 != 0
    }

    pub(super) fn endpoint() -> Self {
        Self(with_crc5(0))
    }

    pub(super) fn sequenced(self, sequence: u8, delayed: bool) -> Self {
        Self(with_crc5(
            (self.0 & 0x05f8) | u16::from(sequence) | (u16::from(delayed) << 9),
        ))
    }
}

/// One complete Gen1 header: HPSTART, twelve information bytes, CRC16 and link control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderPacket {
    information: [u8; 12],
    control: LinkControl,
}

impl HeaderPacket {
    /// Creates a header. Protocol-layer information is not interpreted here.
    #[must_use]
    pub const fn new(information: [u8; 12], control: LinkControl) -> Self {
        Self {
            information,
            control,
        }
    }

    /// Returns the protocol-layer header bytes in transmission order.
    #[must_use]
    pub const fn information(&self) -> &[u8; 12] {
        &self.information
    }

    /// Returns the link-layer fields.
    #[must_use]
    pub const fn control(self) -> LinkControl {
        self.control
    }

    /// Returns the exact twenty decoded symbols, including the two independent CRCs.
    #[must_use]
    pub fn symbols(self) -> Vec<Symbol> {
        let mut result = Gen1Framing::HeaderPacketStart.symbols().to_vec();
        result.extend(self.information.map(Symbol::Data));
        result.extend(
            header_crc(&self.information)
                .to_le_bytes()
                .map(Symbol::Data),
        );
        result.extend(self.control.raw().to_le_bytes().map(Symbol::Data));
        result
    }

    /// Checks framing, CRC5 and CRC16, without modifying the received header information.
    ///
    /// # Errors
    /// Returns `Length`, `Framing`, `UnexpectedFraming`, `ExpectedData`, `Link` or `HeaderCrc`.
    pub fn decode(symbols: &[Symbol]) -> Result<Self, PacketError> {
        if symbols.len() != 20 {
            return Err(PacketError::Length(symbols.len()));
        }
        require_framing(&symbols[..4], Gen1Framing::HeaderPacketStart)?;
        let bytes = data_bytes(&symbols[4..], 4)?;
        let control = LinkControl::decode(u16::from_le_bytes([bytes[14], bytes[15]]))?;
        let mut information = [0; 12];
        information.copy_from_slice(&bytes[..12]);
        if header_crc(&information) != u16::from_le_bytes([bytes[12], bytes[13]]) {
            return Err(PacketError::HeaderCrc);
        }
        Ok(Self {
            information,
            control,
        })
    }

    pub(super) fn sequenced(self, sequence: u8, delayed: bool) -> Self {
        Self {
            control: self.control.sequenced(sequence, delayed),
            ..self
        }
    }
}

/// A complete, CRC32-validated normal DPP containing zero through 1024 data bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPayload(Vec<u8>);

impl DataPayload {
    /// Copies bounded payload bytes, not including the CRC or ordered sets.
    ///
    /// # Errors
    /// Returns `Length` if the payload exceeds 1024 bytes.
    pub fn new(bytes: &[u8]) -> Result<Self, PacketError> {
        if bytes.len() > 1024 {
            return Err(PacketError::Length(bytes.len()));
        }
        Ok(Self(bytes.to_vec()))
    }

    /// Borrows the validated payload, excluding its CRC.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Encodes DPPSTART, payload, CRC32 and DPPEND in transmission order.
    #[must_use]
    pub fn symbols(&self) -> Vec<Symbol> {
        let mut result = Gen1Framing::DataPacketStart.symbols().to_vec();
        result.extend(self.0.iter().copied().map(Symbol::Data));
        result.extend(payload_crc(&self.0).to_le_bytes().map(Symbol::Data));
        result.extend(Gen1Framing::DataPacketEnd.symbols());
        result
    }

    /// Validates one aligned DPP; DPPABORT never returns a usable payload.
    ///
    /// # Errors
    /// Returns `Length`, framing errors, `ExpectedData`, `Aborted` or `PayloadCrc`.
    pub fn decode(symbols: &[Symbol]) -> Result<Self, PacketError> {
        if !(8..=1036).contains(&symbols.len()) {
            return Err(PacketError::Length(symbols.len()));
        }
        require_framing(&symbols[..4], Gen1Framing::DataPacketStart)?;
        let end = symbols.len() - 4;
        let ending = Gen1Framing::decode(&symbols[end..])?;
        if ending == Gen1Framing::DataPacketAbort {
            return Err(PacketError::Aborted);
        }
        if ending != Gen1Framing::DataPacketEnd {
            return Err(PacketError::UnexpectedFraming(ending));
        }
        if symbols.len() < 12 {
            return Err(PacketError::Length(symbols.len()));
        }
        let bytes = data_bytes(&symbols[4..end], 4)?;
        let split = bytes.len() - 4;
        let crc = u32::from_le_bytes([
            bytes[split],
            bytes[split + 1],
            bytes[split + 2],
            bytes[split + 3],
        ]);
        if payload_crc(&bytes[..split]) != crc {
            return Err(PacketError::PayloadCrc);
        }
        Self::new(&bytes[..split])
    }
}

fn data_bytes(symbols: &[Symbol], offset: usize) -> Result<Vec<u8>, PacketError> {
    symbols
        .iter()
        .enumerate()
        .map(|(index, symbol)| match symbol {
            Symbol::Data(byte) => Ok(*byte),
            Symbol::Control(_) => Err(PacketError::ExpectedData(index + offset)),
        })
        .collect()
}

fn require_framing(symbols: &[Symbol], expected: Gen1Framing) -> Result<(), PacketError> {
    let actual = Gen1Framing::decode(symbols)?;
    if actual != expected {
        return Err(PacketError::UnexpectedFraming(actual));
    }
    Ok(())
}

fn header_crc(bytes: &[u8]) -> u16 {
    let mut remainder = 0xffff_u16;
    for byte in bytes {
        for bit in 0..8 {
            let feedback = ((remainder >> 15) ^ u16::from(byte >> bit)) & 1;
            remainder <<= 1;
            if feedback != 0 {
                remainder ^= 0x100b;
            }
        }
    }
    (!remainder).reverse_bits()
}

fn payload_crc(bytes: &[u8]) -> u32 {
    let mut remainder = 0xffff_ffff_u32;
    for byte in bytes {
        for bit in 0..8 {
            let feedback = ((remainder >> 31) ^ u32::from(byte >> bit)) & 1;
            remainder <<= 1;
            if feedback != 0 {
                remainder ^= 0x04c1_1db7;
            }
        }
    }
    (!remainder).reverse_bits()
}
