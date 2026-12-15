// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Builds USB 1.x and USB 2.0 packet waveforms and models packet-level USB transactions.
//! Full-Speed host/device transfers and packet-level High-Speed bulk and periodic endpoint behavior
//! are modeled, but electrical PHY behavior, receiver sampling tolerance, bus timing, and link
//! negotiation are not.

use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroUsize;

/// Compiles USB packets into programs for the 8-bit CPU.
pub mod firmware;
/// USB 2.0 High-Speed bulk OUT endpoint flow control.
pub mod high_speed;
/// USB 3.2 SuperSpeed symbol coding and link primitives.
pub mod superspeed;
/// Host-side USB4 tunneled-header routing and path allocation.
pub mod usb4;

/// CPU clocks per USB Low-Speed bit slot in the 96 MHz emulator model.
pub const LOW_SPEED_CLOCKS_PER_BIT: usize = 64;
/// CPU clocks per USB Full-Speed bit slot in the 96 MHz emulator model.
pub const FULL_SPEED_CLOCKS_PER_BIT: usize = 8;

/// Names the PID for a USB token packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenPid {
    /// Sends an OUT token.
    Out,
    /// Sends an IN token.
    In,
    /// Sends a SETUP token.
    Setup,
    /// Sends a High-Speed PING token.
    Ping,
}

/// Names the PID for a USB data packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataPid {
    /// Sends a DATA0 packet.
    Data0,
    /// Sends a DATA1 packet.
    Data1,
    /// Sends a High-Speed DATA2 packet.
    Data2,
    /// Sends a High-Speed MDATA packet.
    Mdata,
}

/// Names the PID for a USB handshake packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakePid {
    /// Sends an ACK handshake.
    Ack,
    /// Sends a NAK handshake.
    Nak,
    /// Sends a STALL handshake.
    Stall,
    /// Sends a High-Speed NYET handshake.
    Nyet,
}

/// Holds a validated USB device address in the range `0..=127`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Address(u8);

impl Address {
    /// Creates an address if it fits the seven-bit USB token field.
    ///
    /// # Errors
    /// Returns [`PacketError::AddressOutOfRange`] for values above 127.
    pub const fn new(value: u8) -> Result<Self, PacketError> {
        if value <= 127 {
            Ok(Self(value))
        } else {
            Err(PacketError::AddressOutOfRange(value))
        }
    }

    /// Returns the seven-bit address value.
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Holds a validated USB endpoint number in the range `0..=15`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Endpoint(u8);

impl Endpoint {
    /// Creates an endpoint if it fits the four-bit USB token field.
    ///
    /// # Errors
    /// Returns [`PacketError::EndpointOutOfRange`] for values above 15.
    pub const fn new(value: u8) -> Result<Self, PacketError> {
        if value <= 15 {
            Ok(Self(value))
        } else {
            Err(PacketError::EndpointOutOfRange(value))
        }
    }

    /// Returns the four-bit endpoint number.
    pub const fn get(self) -> u8 {
        self.0
    }
}

const FRAME_NUMBER_MAX: u16 = 2047;

/// Holds a validated USB frame number in the range `0..=2047`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameNumber(u16);

impl FrameNumber {
    /// Creates a frame number if it fits the eleven-bit SOF field.
    ///
    /// # Errors
    /// Returns [`PacketError::FrameOutOfRange`] for values above 2047.
    pub const fn new(value: u16) -> Result<Self, PacketError> {
        if value <= FRAME_NUMBER_MAX {
            Ok(Self(value))
        } else {
            Err(PacketError::FrameOutOfRange(value))
        }
    }

    /// Returns the eleven-bit frame number.
    pub const fn get(self) -> u16 {
        self.0
    }
}

const fn isochronous_interval_frames(b_interval: u8) -> u16 {
    1_u16 << (b_interval - 1)
}

/// Reports malformed USB setup-request payloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SetupPacketError {
    /// A setup request must contain exactly eight bytes.
    #[error("USB setup request has {0} bytes, expected eight")]
    InvalidLength(usize),
}

/// Holds the eight fields in a USB control-transfer SETUP data packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetupPacket {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
}

impl SetupPacket {
    /// Creates a setup request from its decoded fields.
    pub const fn new(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> Self {
        Self {
            request_type,
            request,
            value,
            index,
            length,
        }
    }

    /// Decodes the eight-byte, little-endian setup-request representation.
    ///
    /// # Errors
    /// Returns [`SetupPacketError::InvalidLength`] unless `bytes` has exactly eight elements.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SetupPacketError> {
        let bytes: [u8; 8] = bytes
            .try_into()
            .map_err(|_| SetupPacketError::InvalidLength(bytes.len()))?;
        Ok(Self::new(
            bytes[0],
            bytes[1],
            u16::from_le_bytes([bytes[2], bytes[3]]),
            u16::from_le_bytes([bytes[4], bytes[5]]),
            u16::from_le_bytes([bytes[6], bytes[7]]),
        ))
    }

    /// Encodes the request fields in USB wire byte order.
    pub const fn to_bytes(self) -> [u8; 8] {
        let value = self.value.to_le_bytes();
        let index = self.index.to_le_bytes();
        let length = self.length.to_le_bytes();
        [
            self.request_type,
            self.request,
            value[0],
            value[1],
            index[0],
            index[1],
            length[0],
            length[1],
        ]
    }

    /// Returns `bmRequestType`.
    pub const fn request_type(self) -> u8 {
        self.request_type
    }

    /// Returns `bRequest`.
    pub const fn request(self) -> u8 {
        self.request
    }

    /// Returns `wValue`.
    pub const fn value(self) -> u16 {
        self.value
    }

    /// Returns `wIndex`.
    pub const fn index(self) -> u16 {
        self.index
    }

    /// Returns `wLength`.
    pub const fn length(self) -> u16 {
        self.length
    }
}

/// Names one differential bus state at the packet-level logic interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineState {
    /// Differential J state: D+ high at full speed, D− high at low speed.
    J,
    /// Differential K state: D− high at full speed, D+ high at low speed.
    K,
    /// Single-ended zero: both data lines low.
    Se0,
}

/// Reports invalid USB packet fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PacketError {
    /// The device address does not fit the USB token field.
    #[error("USB address {0} is outside 0..=127")]
    AddressOutOfRange(u8),
    /// The endpoint number does not fit the USB token field.
    #[error("USB endpoint {0} is outside 0..=15")]
    EndpointOutOfRange(u8),
    /// The frame number does not fit the SOF field.
    #[error("USB frame number {0} is outside 0..=2047")]
    FrameOutOfRange(u16),
    /// The waveform has no idle J slot or has an invalid end-of-packet sequence.
    #[error("USB waveform has an invalid idle or EOP sequence")]
    InvalidFraming,
    /// The waveform contains SE0 before the end-of-packet sequence.
    #[error("USB waveform contains SE0 before EOP")]
    UnexpectedSe0,
    /// The decoded packet does not begin with the USB SYNC pattern.
    #[error("USB packet has an invalid SYNC field")]
    InvalidSync,
    /// A run of six one bits has no following stuffed bit.
    #[error("USB packet ends before a required stuffed bit")]
    MissingStuffedBit,
    /// The bit following six consecutive one bits is not zero.
    #[error("USB packet has a non-zero stuffed bit")]
    InvalidStuffedBit,
    /// The packet fields do not end on a byte boundary.
    #[error("USB packet fields do not form whole bytes")]
    IncompleteByte,
    /// A PID does not contain a nibble and its complement.
    #[error("USB PID byte 0x{0:02X} has an invalid complement")]
    InvalidPidComplement(u8),
    /// The PID nibble is not supported by the current USB speed or packet model.
    #[error("USB PID 0x{0:X} is not supported in this decoding context")]
    UnsupportedPid(u8),
    /// A packet has a field length that does not match its PID.
    #[error("USB packet has an invalid field length")]
    InvalidPacketLength,
    /// A DATA packet exceeds the maximum payload size for the decoding speed.
    #[error("USB data payload length {length} exceeds maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The token or SOF CRC5 did not match.
    #[error("USB CRC5 mismatch: received 0x{received:02X}, expected 0x{expected:02X}")]
    Crc5Mismatch { received: u8, expected: u8 },
    /// The data-packet CRC16 did not match.
    #[error("USB CRC16 mismatch: received 0x{received:04X}, expected 0x{expected:04X}")]
    Crc16Mismatch { received: u16, expected: u16 },
}

/// Holds a USB 2.0 token, SOF, data or handshake packet for software encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbPacket {
    kind: PacketKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PacketKind {
    Token {
        pid: TokenPid,
        address: Address,
        endpoint: Endpoint,
    },
    Sof(FrameNumber),
    Data {
        pid: DataPid,
        payload: Vec<u8>,
    },
    Handshake(HandshakePid),
}

impl UsbPacket {
    /// Creates an OUT, IN, SETUP or High-Speed PING token packet.
    ///
    /// # Errors
    /// Returns an error if `address` or `endpoint` is outside its USB field width.
    pub fn token(pid: TokenPid, address: u8, endpoint: u8) -> Result<Self, PacketError> {
        Ok(Self {
            kind: PacketKind::Token {
                pid,
                address: Address::new(address)?,
                endpoint: Endpoint::new(endpoint)?,
            },
        })
    }

    /// Creates a start-of-frame packet.
    ///
    /// # Errors
    /// Returns [`PacketError::FrameOutOfRange`] if `frame` exceeds 2047.
    pub fn sof(frame: u16) -> Result<Self, PacketError> {
        Ok(Self {
            kind: PacketKind::Sof(FrameNumber::new(frame)?),
        })
    }

    /// Creates a DATA0 or DATA1 packet with an owned payload.
    pub const fn data(pid: DataPid, payload: Vec<u8>) -> Self {
        Self {
            kind: PacketKind::Data { pid, payload },
        }
    }

    /// Creates an ACK, NAK or STALL handshake packet.
    pub const fn handshake(pid: HandshakePid) -> Self {
        Self {
            kind: PacketKind::Handshake(pid),
        }
    }

    /// Encodes this packet as full-speed J, K and SE0 line states, including idle J, SYNC and EOP.
    ///
    /// The returned samples are one per bit slot, not one per core clock. At 12 Mb/s, expand each
    /// state to eight 96 MHz clocks to create the nominal digital waveform.
    pub fn full_speed_line_states(&self) -> Vec<LineState> {
        let mut packet_bits = Vec::new();
        match &self.kind {
            PacketKind::Token {
                pid,
                address,
                endpoint,
            } => {
                packet_bits.extend(bits_lsb(pid_byte(token_pid(*pid)), 8));
                let mut fields: Vec<bool> = bits_lsb(address.get(), 7).collect();
                fields.extend(bits_lsb(endpoint.get(), 4));
                let crc = crc5(&fields);
                packet_bits.extend(fields);
                packet_bits.extend(bits_msb(crc, 5));
            }
            PacketKind::Sof(frame) => {
                packet_bits.extend(bits_lsb(pid_byte(0b0101), 8));
                let fields: Vec<bool> = bits_lsb_u16(frame.get(), 11).collect();
                let crc = crc5(&fields);
                packet_bits.extend(fields);
                packet_bits.extend(bits_msb(crc, 5));
            }
            PacketKind::Data { pid, payload } => {
                packet_bits.extend(bits_lsb(pid_byte(data_pid(*pid)), 8));
                for byte in payload {
                    packet_bits.extend(bits_lsb(*byte, 8));
                }
                let crc = crc16(payload);
                for byte in crc.to_le_bytes() {
                    packet_bits.extend(bits_lsb(byte, 8));
                }
            }
            PacketKind::Handshake(pid) => {
                packet_bits.extend(bits_lsb(pid_byte(handshake_pid(*pid)), 8));
            }
        }

        const SYNC: [bool; 8] = [false, false, false, false, false, false, false, true];
        let mut encoded = Vec::with_capacity(SYNC.len() + packet_bits.len() + 3);
        encoded.extend(SYNC);
        let mut ones = 0;
        for bit in packet_bits {
            encoded.push(bit);
            ones = if bit { ones + 1 } else { 0 };
            if ones == 6 {
                encoded.push(false);
                ones = 0;
            }
        }

        let mut line = LineState::J;
        let mut states = Vec::with_capacity(encoded.len() + 4);
        states.push(LineState::J);
        for bit in encoded {
            if !bit {
                line = if line == LineState::J {
                    LineState::K
                } else {
                    LineState::J
                };
            }
            states.push(line);
        }
        states.extend([LineState::Se0, LineState::Se0, LineState::J]);
        states
    }

    /// Encodes this packet using High-Speed framing: 32 SYNC bits and eight SE0 EOP slots.
    ///
    /// The returned states are one per bit slot, with no 480 Mb/s timing expansion. They model
    /// NRZI, bit stuffing and packet framing, not chirp negotiation or the electrical PHY.
    pub fn high_speed_line_states(&self) -> Vec<LineState> {
        const SYNC_BITS: usize = 32;
        const FULL_SPEED_SYNC_STATES: usize = 8;
        const FULL_SPEED_EOP_STATES: usize = 3;
        const HIGH_SPEED_EOP_SE0_STATES: usize = 8;

        let full_speed_states = self.full_speed_line_states();
        let body_end = full_speed_states.len() - FULL_SPEED_EOP_STATES;
        let packet_body = &full_speed_states[1 + FULL_SPEED_SYNC_STATES..body_end];
        let mut states = Vec::with_capacity(full_speed_states.len() + 30);
        states.push(LineState::J);
        states.extend(sync_line_states(SYNC_BITS));
        states.extend_from_slice(packet_body);
        states.extend([LineState::Se0; HIGH_SPEED_EOP_SE0_STATES]);
        states.push(LineState::J);
        states
    }

    /// Encodes the packet's low-speed J, K and SE0 bit-slot states.
    ///
    /// USB low speed uses the same NRZI packet fields, bit stuffing and two-bit EOP as full speed;
    /// only the differential polarity and bit period differ. The states are one per bit slot, so
    /// expand each to 64 clocks at 96 MHz and map J to D− high, K to D+ high, and SE0 to both low.
    pub fn low_speed_line_states(&self) -> Vec<LineState> {
        self.full_speed_line_states()
    }

    /// Decodes one High-Speed packet from sampled J, K and SE0 bit-slot states.
    ///
    /// The sequence must contain idle J, the 32-bit High-Speed SYNC field, packet fields and an
    /// eight-bit SE0 EOP followed by J. This parser validates packet fields using the shared USB
    /// decoder; it does not model 480 Mb/s sampling or PHY behavior.
    ///
    /// # Errors
    /// Returns a typed error for invalid framing, SYNC, stuffing, PID, packet length or CRC.
    pub fn decode_high_speed_line_states(states: &[LineState]) -> Result<Self, PacketError> {
        const SYNC_BITS: usize = 32;
        const EOP_SE0_STATES: usize = 8;
        const EOP_STATES: usize = EOP_SE0_STATES + 1;
        const MINIMUM_STATES: usize = 1 + SYNC_BITS + 8 + EOP_STATES;

        if states.len() < MINIMUM_STATES || states.first() != Some(&LineState::J) {
            return Err(PacketError::InvalidFraming);
        }
        let eop_start = states.len() - EOP_STATES;
        if states[eop_start..eop_start + EOP_SE0_STATES]
            .iter()
            .any(|state| *state != LineState::Se0)
            || states.last() != Some(&LineState::J)
        {
            return Err(PacketError::InvalidFraming);
        }
        if states[1..1 + SYNC_BITS] != sync_line_states(SYNC_BITS) {
            return Err(PacketError::InvalidSync);
        }

        const FULL_SPEED_SYNC_STATES: usize = 8;
        const FULL_SPEED_EOP_STATES: [LineState; 3] =
            [LineState::Se0, LineState::Se0, LineState::J];
        let mut full_speed_states = Vec::with_capacity(states.len() - 30);
        full_speed_states.push(LineState::J);
        full_speed_states.extend(sync_line_states(FULL_SPEED_SYNC_STATES));
        full_speed_states.extend_from_slice(&states[1 + SYNC_BITS..eop_start]);
        full_speed_states.extend(FULL_SPEED_EOP_STATES);
        Self::decode_packet_line_states(&full_speed_states, true)
    }

    /// Decodes one low-speed packet from sampled J, K and SE0 bit-slot states.
    ///
    /// The state sequence has the same packet encoding as full speed. It contains one state per bit
    /// slot, without the 64-clock expansion used by the 96 MHz pin model.
    ///
    /// # Errors
    /// Returns the same framing, SYNC, stuffing, PID, packet-length and CRC errors as the
    /// full-speed decoder.
    pub fn decode_low_speed_line_states(states: &[LineState]) -> Result<Self, PacketError> {
        Self::decode_full_speed_line_states(states)
    }

    /// Decodes one full-speed packet from sampled J, K and SE0 bit-slot states.
    ///
    /// The input contains the initial idle J, SYNC, the packet fields and EOP. It must contain one
    /// sample per bit slot, without the eight-clock expansion used by the 96 MHz pin model.
    /// DATA payloads are limited to 1023 bytes, including when their CRC is valid.
    ///
    /// # Errors
    /// Returns a typed error for invalid framing, SYNC, stuffing, PID, packet length or CRC.
    pub fn decode_full_speed_line_states(states: &[LineState]) -> Result<Self, PacketError> {
        Self::decode_packet_line_states(states, false)
    }

    /// Decodes one low-speed packet from samples taken once per emulator clock.
    ///
    /// Samples use normalized J, K and SE0 states, include idle J before the packet, and use exactly
    /// [`LOW_SPEED_CLOCKS_PER_BIT`] samples per bit slot. The center sample of each slot is used.
    /// This expects the emulator's aligned clock grid; it does not recover clock phase or model
    /// receiver tolerance.
    ///
    /// # Errors
    /// Returns [`PacketError::InvalidFraming`] when no packet start or complete EOP is captured, or
    /// the same packet validation errors as [`Self::decode_low_speed_line_states`].
    pub fn decode_low_speed_clock_samples(samples: &[LineState]) -> Result<Self, PacketError> {
        let states = clock_samples_to_line_states(samples, LOW_SPEED_CLOCKS_PER_BIT)?;
        Self::decode_low_speed_line_states(&states)
    }

    /// Decodes one full-speed packet from samples taken once per emulator clock.
    ///
    /// Samples use normalized J, K and SE0 states, include idle J before the packet, and use exactly
    /// [`FULL_SPEED_CLOCKS_PER_BIT`] samples per bit slot. The center sample of each slot is used.
    /// This expects the emulator's aligned clock grid; it does not recover clock phase or model
    /// receiver tolerance.
    ///
    /// # Errors
    /// Returns [`PacketError::InvalidFraming`] when no packet start or complete EOP is captured, or
    /// the same packet validation errors as [`Self::decode_full_speed_line_states`].
    pub fn decode_full_speed_clock_samples(samples: &[LineState]) -> Result<Self, PacketError> {
        let states = clock_samples_to_line_states(samples, FULL_SPEED_CLOCKS_PER_BIT)?;
        Self::decode_full_speed_line_states(&states)
    }

    fn decode_packet_line_states(
        states: &[LineState],
        allow_high_speed_pids: bool,
    ) -> Result<Self, PacketError> {
        if states.len() < 1 + 8 + 3
            || states.first() != Some(&LineState::J)
            || states[states.len() - 3..] != [LineState::Se0, LineState::Se0, LineState::J]
        {
            return Err(PacketError::InvalidFraming);
        }

        let packet_states = &states[1..states.len() - 3];
        let mut previous = LineState::J;
        let mut encoded_bits = Vec::with_capacity(packet_states.len());
        for &state in packet_states {
            if state == LineState::Se0 {
                return Err(PacketError::UnexpectedSe0);
            }
            encoded_bits.push(state == previous);
            previous = state;
        }
        if encoded_bits.len() < 8
            || encoded_bits[..8] != [false, false, false, false, false, false, false, true]
        {
            return Err(PacketError::InvalidSync);
        }

        let mut packet_bits = encoded_bits[..8].to_vec();
        let mut ones = 0;
        let mut index = 8;
        while index < encoded_bits.len() {
            let bit = encoded_bits[index];
            packet_bits.push(bit);
            ones = if bit { ones + 1 } else { 0 };
            index += 1;
            if ones == 6 {
                let Some(&stuffed_bit) = encoded_bits.get(index) else {
                    return Err(PacketError::MissingStuffedBit);
                };
                if stuffed_bit {
                    return Err(PacketError::InvalidStuffedBit);
                }
                index += 1;
                ones = 0;
            }
        }

        let field_bits = &packet_bits[8..];
        if field_bits.len() % 8 != 0 {
            return Err(PacketError::IncompleteByte);
        }
        let bytes: Vec<u8> = field_bits
            .chunks_exact(8)
            .map(|chunk| {
                chunk
                    .iter()
                    .enumerate()
                    .fold(0_u8, |byte, (bit, &set)| byte | (u8::from(set) << bit))
            })
            .collect();
        let Some(&pid_byte) = bytes.first() else {
            return Err(PacketError::InvalidPacketLength);
        };
        let pid = pid_byte & 0x0f;
        if pid_byte >> 4 != !pid & 0x0f {
            return Err(PacketError::InvalidPidComplement(pid_byte));
        }

        match pid {
            0b0001 | 0b0100 | 0b1001 | 0b1101 => {
                if pid == 0b0100 && !allow_high_speed_pids {
                    return Err(PacketError::UnsupportedPid(pid));
                }
                if bytes.len() != 3 {
                    return Err(PacketError::InvalidPacketLength);
                }
                let address = bytes[1] & 0x7f;
                let endpoint = ((bytes[1] >> 7) | ((bytes[2] & 0x07) << 1)) & 0x0f;
                let fields: Vec<bool> = bits_lsb(address, 7).chain(bits_lsb(endpoint, 4)).collect();
                let expected = crc5(&fields);
                let received = reverse_five_bits(bytes[2] >> 3);
                if received != expected {
                    return Err(PacketError::Crc5Mismatch { received, expected });
                }
                let token_pid = match pid {
                    0b0001 => TokenPid::Out,
                    0b0100 => TokenPid::Ping,
                    0b1001 => TokenPid::In,
                    _ => TokenPid::Setup,
                };
                Ok(Self {
                    kind: PacketKind::Token {
                        pid: token_pid,
                        address: Address(address),
                        endpoint: Endpoint(endpoint),
                    },
                })
            }
            0b0101 => {
                if bytes.len() != 3 {
                    return Err(PacketError::InvalidPacketLength);
                }
                let frame = u16::from(bytes[1]) | (u16::from(bytes[2] & 0x07) << 8);
                let fields: Vec<bool> = bits_lsb_u16(frame, 11).collect();
                let expected = crc5(&fields);
                let received = reverse_five_bits(bytes[2] >> 3);
                if received != expected {
                    return Err(PacketError::Crc5Mismatch { received, expected });
                }
                Ok(Self {
                    kind: PacketKind::Sof(FrameNumber(frame)),
                })
            }
            0b0011 | 0b0111 | 0b1011 | 0b1111 => {
                if matches!(pid, 0b0111 | 0b1111) && !allow_high_speed_pids {
                    return Err(PacketError::UnsupportedPid(pid));
                }
                if bytes.len() < 3 {
                    return Err(PacketError::InvalidPacketLength);
                }
                let crc_offset = bytes.len() - 2;
                let payload_length = crc_offset - 1;
                if !allow_high_speed_pids && payload_length > FULL_SPEED_MAX_PAYLOAD {
                    return Err(PacketError::PayloadTooLarge {
                        length: payload_length,
                        maximum: FULL_SPEED_MAX_PAYLOAD,
                    });
                }
                let payload = bytes[1..crc_offset].to_vec();
                let received = u16::from_le_bytes([bytes[crc_offset], bytes[crc_offset + 1]]);
                let expected = crc16(&payload);
                if received != expected {
                    return Err(PacketError::Crc16Mismatch { received, expected });
                }
                let data_pid = match pid {
                    0b0011 => DataPid::Data0,
                    0b1011 => DataPid::Data1,
                    0b0111 => DataPid::Data2,
                    _ => DataPid::Mdata,
                };
                Ok(Self {
                    kind: PacketKind::Data {
                        pid: data_pid,
                        payload,
                    },
                })
            }
            0b0010 | 0b0110 | 0b1010 | 0b1110 => {
                if pid == 0b0110 && !allow_high_speed_pids {
                    return Err(PacketError::UnsupportedPid(pid));
                }
                if bytes.len() != 1 {
                    return Err(PacketError::InvalidPacketLength);
                }
                let handshake_pid = match pid {
                    0b0010 => HandshakePid::Ack,
                    0b0110 => HandshakePid::Nyet,
                    0b1010 => HandshakePid::Nak,
                    _ => HandshakePid::Stall,
                };
                Ok(Self {
                    kind: PacketKind::Handshake(handshake_pid),
                })
            }
            _ => Err(PacketError::UnsupportedPid(pid)),
        }
    }
}

/// Reports a malformed or overlong packet in a Full-Speed sample stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FullSpeedReceiveError {
    /// The packet failed framing, SYNC, PID, stuffing, length or CRC validation.
    #[error(transparent)]
    Packet(#[from] PacketError),
    /// The capture exceeds the largest Full-Speed DATA packet (1023 payload bytes).
    #[error("Full-Speed packet exceeds the 1023-byte payload or stuffed-bit capture limit")]
    PacketTooLong,
}

const FULL_SPEED_MAX_PAYLOAD: usize = 1023;
const FULL_SPEED_MAX_BODY_BITS: usize = 8 + FULL_SPEED_MAX_PAYLOAD * 8 + 16;
const FULL_SPEED_MAX_PACKET_SLOTS: usize =
    1 + 8 + FULL_SPEED_MAX_BODY_BITS + FULL_SPEED_MAX_BODY_BITS / 6 + 3;

/// Receives successive Full-Speed packets from normalized J/K/SE0 clock samples.
///
/// Feed one sample per 96 MHz emulator clock. A J-to-K edge establishes the eight-clock
/// bit grid and each slot is sampled at its center. Packets are returned after EOP with the
/// same PID, stuffing and CRC checks as [`UsbPacket::decode_full_speed_line_states`].
/// The capture is bounded to the largest stuffed 1023-byte DATA packet, and is reset after
/// success or error. Idle and reset SE0 samples outside a packet are ignored. This is a software
/// stream decoder, not CPU firmware, clock recovery, reset detection or electrical compliance.
#[derive(Debug, Default)]
pub struct FullSpeedReceiver {
    states: Vec<LineState>,
    previous_sample: Option<LineState>,
    clocks_until_sample: usize,
}

impl FullSpeedReceiver {
    /// Creates an idle receiver with no partially captured packet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            states: Vec::new(),
            previous_sample: None,
            clocks_until_sample: 0,
        }
    }

    /// Consumes one clock sample, returning a packet only at its end.
    ///
    /// # Errors
    /// Returns a typed packet-validation error or [`FullSpeedReceiveError::PacketTooLong`].
    /// On either error the partial capture is discarded; later packets can be received normally.
    pub fn push_sample(
        &mut self,
        sample: LineState,
    ) -> Result<Option<UsbPacket>, FullSpeedReceiveError> {
        if self.states.is_empty() {
            if self.previous_sample == Some(LineState::J) && sample == LineState::K {
                self.states.push(LineState::J);
                self.clocks_until_sample = FULL_SPEED_CLOCKS_PER_BIT / 2;
            } else {
                self.previous_sample = Some(sample);
                return Ok(None);
            }
        }
        self.previous_sample = Some(sample);
        if self.clocks_until_sample != 0 {
            self.clocks_until_sample -= 1;
            return Ok(None);
        }
        self.clocks_until_sample = FULL_SPEED_CLOCKS_PER_BIT - 1;
        let was_se0 = self.states.last() == Some(&LineState::Se0);
        self.states.push(sample);
        if self.states.len() > FULL_SPEED_MAX_PACKET_SLOTS {
            self.reset();
            return Err(FullSpeedReceiveError::PacketTooLong);
        }
        if was_se0 && sample != LineState::Se0 {
            let decoded = UsbPacket::decode_full_speed_line_states(&self.states);
            self.reset();
            self.previous_sample = Some(sample);
            return Ok(Some(decoded?));
        }
        Ok(None)
    }

    /// Discards a partial packet and forgets the previous sample, for an externally detected reset.
    pub fn reset(&mut self) {
        self.states.clear();
        self.previous_sample = None;
        self.clocks_until_sample = 0;
    }

    /// Ends a finite capture and discards any partial packet.
    ///
    /// # Errors
    /// Returns [`PacketError::InvalidFraming`] through [`FullSpeedReceiveError::Packet`] if EOP
    /// was not reached. An idle capture succeeds.
    pub fn finish(&mut self) -> Result<(), FullSpeedReceiveError> {
        let incomplete = !self.states.is_empty();
        self.reset();
        if incomplete {
            return Err(PacketError::InvalidFraming.into());
        }
        Ok(())
    }
}

fn clock_samples_to_line_states(
    samples: &[LineState],
    clocks_per_bit: usize,
) -> Result<Vec<LineState>, PacketError> {
    let Some(first_packet_sample) = samples
        .windows(2)
        .position(|window| window[0] == LineState::J && window[1] == LineState::K)
        .map(|index| index + 1)
    else {
        return Err(PacketError::InvalidFraming);
    };

    let mut states = vec![LineState::J];
    let mut eop_se0_slots = 0_usize;
    for samples in samples[first_packet_sample..].chunks_exact(clocks_per_bit) {
        let sample = samples[clocks_per_bit / 2];
        states.push(sample);
        match sample {
            LineState::Se0 => eop_se0_slots = eop_se0_slots.saturating_add(1),
            LineState::J if eop_se0_slots >= 2 => return Ok(states),
            LineState::J | LineState::K => eop_se0_slots = 0,
        }
    }

    Err(PacketError::InvalidFraming)
}

fn sync_line_states(bit_count: usize) -> Vec<LineState> {
    let mut line = LineState::J;
    (0..bit_count)
        .map(|index| {
            if index + 1 < bit_count {
                line = if line == LineState::J {
                    LineState::K
                } else {
                    LineState::J
                };
            }
            line
        })
        .collect()
}

const fn token_pid(pid: TokenPid) -> u8 {
    match pid {
        TokenPid::Out => 0b0001,
        TokenPid::In => 0b1001,
        TokenPid::Setup => 0b1101,
        TokenPid::Ping => 0b0100,
    }
}

const fn data_pid(pid: DataPid) -> u8 {
    match pid {
        DataPid::Data0 => 0b0011,
        DataPid::Data1 => 0b1011,
        DataPid::Data2 => 0b0111,
        DataPid::Mdata => 0b1111,
    }
}

const fn handshake_pid(pid: HandshakePid) -> u8 {
    match pid {
        HandshakePid::Ack => 0b0010,
        HandshakePid::Nak => 0b1010,
        HandshakePid::Stall => 0b1110,
        HandshakePid::Nyet => 0b0110,
    }
}

const fn pid_byte(pid: u8) -> u8 {
    pid | ((!pid & 0b1111) << 4)
}

fn bits_lsb(value: u8, width: u32) -> impl Iterator<Item = bool> {
    (0..width).map(move |bit| value & (1 << bit) != 0)
}

fn bits_lsb_u16(value: u16, width: u32) -> impl Iterator<Item = bool> {
    (0..width).map(move |bit| value & (1 << bit) != 0)
}

fn bits_msb(value: u8, width: u32) -> impl Iterator<Item = bool> {
    (0..width).rev().map(move |bit| value & (1 << bit) != 0)
}

fn reverse_five_bits(value: u8) -> u8 {
    (0..5).fold(0, |reversed, bit| {
        reversed | (((value >> bit) & 1) << (4 - bit))
    })
}

fn crc5(bits: &[bool]) -> u8 {
    bits.iter().fold(0b1_1111, |crc, &bit| {
        let feedback = ((crc >> 4) & 1) != u8::from(bit);
        let shifted = (crc << 1) & 0b1_1111;
        if feedback {
            shifted ^ 0b0_0101
        } else {
            shifted
        }
    }) ^ 0b1_1111
}

fn crc16(payload: &[u8]) -> u16 {
    payload.iter().fold(0xffff, |crc, byte| {
        (0..8).fold(crc ^ u16::from(*byte), |value, _| {
            if value & 1 == 1 {
                (value >> 1) ^ 0xa001
            } else {
                value >> 1
            }
        })
    }) ^ 0xffff
}

/// Names the direction of a USB endpoint relative to the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndpointDirection {
    /// Host sends DATA packets to the device.
    Out,
    /// Device sends DATA packets to the host.
    In,
}

/// Identifies the transfer type advertised by an endpoint descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointTransferType {
    /// Periodic, bandwidth-reserved transfer.
    Isochronous,
    /// Reliable bulk transfer.
    Bulk,
    /// Periodic, low-latency transfer.
    Interrupt,
}

/// Describes one endpoint declared by an interface alternate setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbEndpointDescriptor {
    endpoint: Endpoint,
    direction: EndpointDirection,
    transfer_type: EndpointTransferType,
    maximum_packet_size: u16,
    interval: u8,
}

impl UsbEndpointDescriptor {
    /// Returns the endpoint number.
    pub const fn endpoint(&self) -> Endpoint {
        self.endpoint
    }

    /// Returns the endpoint direction relative to the device.
    pub const fn direction(&self) -> EndpointDirection {
        self.direction
    }

    /// Returns the advertised transfer type.
    pub const fn transfer_type(&self) -> EndpointTransferType {
        self.transfer_type
    }

    /// Returns the maximum packet size in bytes.
    pub const fn maximum_packet_size(&self) -> u16 {
        self.maximum_packet_size
    }

    /// Returns the encoded `bInterval`; its interpretation depends on the transfer type.
    pub const fn interval(&self) -> u8 {
        self.interval
    }
}

/// Describes one interface alternate setting and its declared endpoints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbInterfaceDescriptor {
    number: u8,
    alternate_setting: u8,
    class_code: u8,
    subclass_code: u8,
    protocol_code: u8,
    string_index: u8,
    endpoints: Vec<UsbEndpointDescriptor>,
}

impl UsbInterfaceDescriptor {
    /// Returns the interface number shared by its alternate settings.
    pub const fn number(&self) -> u8 {
        self.number
    }

    /// Returns this alternate-setting number.
    pub const fn alternate_setting(&self) -> u8 {
        self.alternate_setting
    }

    /// Returns the USB class code.
    pub const fn class_code(&self) -> u8 {
        self.class_code
    }

    /// Returns the USB subclass code.
    pub const fn subclass_code(&self) -> u8 {
        self.subclass_code
    }

    /// Returns the USB protocol code.
    pub const fn protocol_code(&self) -> u8 {
        self.protocol_code
    }

    /// Returns the string-descriptor index, or zero when none is assigned.
    pub const fn string_index(&self) -> u8 {
        self.string_index
    }

    /// Returns the endpoints declared by this alternate setting.
    pub fn endpoints(&self) -> &[UsbEndpointDescriptor] {
        &self.endpoints
    }
}

/// Reports invalid endpoint operations in the packet-level transfer model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EndpointError {
    /// The maximum packet size is outside the supported full-speed range.
    #[error("full-speed endpoint maximum packet size {0} is outside 1..=1023")]
    InvalidMaximumPacketSize(usize),
    /// The operation does not match the endpoint's configured direction.
    #[error("operation is invalid for this endpoint direction")]
    WrongDirection,
    /// The received packet is not a DATA0 or DATA1 packet.
    #[error("endpoint expected a DATA0 or DATA1 packet")]
    NotDataPacket,
    /// A packet's payload exceeds the endpoint's configured maximum.
    #[error("payload length {length} exceeds endpoint maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The data PID is invalid for the selected full-speed endpoint transfer.
    #[error("data PID {0:?} is not valid for this full-speed endpoint transfer")]
    UnsupportedDataPid(DataPid),
    /// An IN endpoint had no packet awaiting host acknowledgement.
    #[error("there is no pending IN packet to acknowledge")]
    NoPendingInPacket,
    /// A handshake other than ACK cannot retire a pending IN packet.
    #[error("expected ACK, received {0:?}")]
    UnexpectedHandshake(HandshakePid),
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

/// Models one non-isochronous full-speed endpoint's DATA toggle and packet acknowledgement state.
///
/// Isochronous transactions are handled by [`FullSpeedDevice`] using the active endpoint descriptor.
/// This type does not implement tokens, addresses, enumeration, timeouts, retries or bus reset.
pub struct FullSpeedEndpoint {
    direction: EndpointDirection,
    maximum_packet_size: usize,
    next_pid: DataToggle,
    halted: bool,
    transmit_queue: VecDeque<Vec<u8>>,
    pending_in: Option<Vec<u8>>,
    received_out: Vec<Vec<u8>>,
}

impl FullSpeedEndpoint {
    /// Creates an endpoint with DATA0 as the first packet and the given full-speed maximum.
    ///
    /// # Errors
    /// Returns [`EndpointError::InvalidMaximumPacketSize`] unless `maximum_packet_size` is 1..=1023.
    pub fn new(
        direction: EndpointDirection,
        maximum_packet_size: usize,
    ) -> Result<Self, EndpointError> {
        if !(1..=1023).contains(&maximum_packet_size) {
            return Err(EndpointError::InvalidMaximumPacketSize(maximum_packet_size));
        }
        Ok(Self {
            direction,
            maximum_packet_size,
            next_pid: DataToggle::Zero,
            halted: false,
            transmit_queue: VecDeque::new(),
            pending_in: None,
            received_out: Vec::new(),
        })
    }

    /// Queues a payload for a host's next IN token.
    ///
    /// # Errors
    /// Returns [`EndpointError::WrongDirection`] for an OUT endpoint or
    /// [`EndpointError::PayloadTooLarge`] if the payload exceeds the configured maximum.
    pub fn queue_in_payload(&mut self, payload: Vec<u8>) -> Result<(), EndpointError> {
        if self.direction != EndpointDirection::In {
            return Err(EndpointError::WrongDirection);
        }
        self.validate_payload(&payload)?;
        self.transmit_queue.push_back(payload);
        Ok(())
    }

    /// Handles a DATA packet delivered to an OUT endpoint, returning the handshake response.
    ///
    /// A duplicate packet with the previous DATA PID is ACKed but not delivered twice. A matching
    /// DATA PID is delivered once and toggles the endpoint's expected PID.
    ///
    /// # Errors
    /// Returns [`EndpointError::WrongDirection`] for an IN endpoint,
    /// [`EndpointError::NotDataPacket`] for any non-data packet, or
    /// [`EndpointError::PayloadTooLarge`] if the payload exceeds the configured maximum.
    pub fn receive_out_packet(
        &mut self,
        packet: &UsbPacket,
    ) -> Result<HandshakePid, EndpointError> {
        if self.direction != EndpointDirection::Out {
            return Err(EndpointError::WrongDirection);
        }
        if self.halted {
            return Ok(HandshakePid::Stall);
        }
        let PacketKind::Data { pid, payload } = &packet.kind else {
            return Err(EndpointError::NotDataPacket);
        };
        self.receive_out_data(*pid, payload)
    }

    fn receive_out_data(
        &mut self,
        pid: DataPid,
        payload: &[u8],
    ) -> Result<HandshakePid, EndpointError> {
        if self.halted {
            return Ok(HandshakePid::Stall);
        }
        self.validate_payload(payload)?;
        let received_toggle = match pid {
            DataPid::Data0 => DataToggle::Zero,
            DataPid::Data1 => DataToggle::One,
            DataPid::Data2 | DataPid::Mdata => {
                return Err(EndpointError::UnsupportedDataPid(pid));
            }
        };
        if received_toggle == self.next_pid {
            self.received_out.push(payload.to_vec());
            self.next_pid = self.next_pid.next();
        }
        Ok(HandshakePid::Ack)
    }

    fn receive_isochronous_out_data(
        &mut self,
        pid: DataPid,
        payload: &[u8],
    ) -> Result<(), EndpointError> {
        if self.direction != EndpointDirection::Out {
            return Err(EndpointError::WrongDirection);
        }
        self.validate_payload(payload)?;
        if pid != DataPid::Data0 {
            return Err(EndpointError::UnsupportedDataPid(pid));
        }
        self.received_out.push(payload.to_vec());
        Ok(())
    }

    /// Returns the next DATA packet for an IN token, or the appropriate NAK/STALL handshake.
    ///
    /// Until [`Self::acknowledge_in_packet`] receives ACK, the same packet and DATA PID are returned
    /// again, so a lost ACK does not consume the queued payload.
    ///
    /// # Errors
    /// Returns [`EndpointError::WrongDirection`] for an OUT endpoint.
    pub fn next_in_packet(&mut self) -> Result<UsbPacket, EndpointError> {
        if self.direction != EndpointDirection::In {
            return Err(EndpointError::WrongDirection);
        }
        if self.halted {
            return Ok(UsbPacket::handshake(HandshakePid::Stall));
        }
        if self.pending_in.is_none() {
            self.pending_in = self.transmit_queue.pop_front();
        }
        match &self.pending_in {
            Some(payload) => Ok(UsbPacket::data(self.next_pid.pid(), payload.clone())),
            None => Ok(UsbPacket::handshake(HandshakePid::Nak)),
        }
    }

    fn next_isochronous_in_packet(&mut self) -> Result<Option<UsbPacket>, EndpointError> {
        if self.direction != EndpointDirection::In {
            return Err(EndpointError::WrongDirection);
        }
        Ok(self
            .transmit_queue
            .pop_front()
            .map(|payload| UsbPacket::data(DataPid::Data0, payload)))
    }

    /// Retires the pending IN packet after the host acknowledges it.
    ///
    /// # Errors
    /// Returns [`EndpointError::WrongDirection`] for an OUT endpoint,
    /// [`EndpointError::UnexpectedHandshake`] unless `handshake` is ACK, or
    /// [`EndpointError::NoPendingInPacket`] if no packet awaits acknowledgement.
    pub fn acknowledge_in_packet(&mut self, handshake: HandshakePid) -> Result<(), EndpointError> {
        if self.direction != EndpointDirection::In {
            return Err(EndpointError::WrongDirection);
        }
        if handshake != HandshakePid::Ack {
            return Err(EndpointError::UnexpectedHandshake(handshake));
        }
        if self.pending_in.take().is_none() {
            return Err(EndpointError::NoPendingInPacket);
        }
        self.next_pid = self.next_pid.next();
        Ok(())
    }

    /// Sets whether the endpoint responds with STALL instead of accepting DATA/IN requests.
    pub const fn set_halted(&mut self, halted: bool) {
        self.halted = halted;
    }

    /// Returns the next DATA PID expected for OUT or sent for IN.
    pub const fn next_data_pid(&self) -> DataPid {
        self.next_pid.pid()
    }

    /// Returns accepted OUT payloads in arrival order.
    pub fn received_out_payloads(&self) -> &[Vec<u8>] {
        &self.received_out
    }

    const fn validate_payload(&self, payload: &[u8]) -> Result<(), EndpointError> {
        if payload.len() > self.maximum_packet_size {
            return Err(EndpointError::PayloadTooLarge {
                length: payload.len(),
                maximum: self.maximum_packet_size,
            });
        }
        Ok(())
    }

    const fn maximum_packet_size(&self) -> usize {
        self.maximum_packet_size
    }

    fn reset_control_transfer(&mut self) {
        self.halted = false;
        self.next_pid = DataToggle::One;
        self.transmit_queue.clear();
        self.pending_in = None;
    }

    fn reset_bus_state(&mut self) {
        self.halted = false;
        self.next_pid = DataToggle::Zero;
        if let Some(payload) = self.pending_in.take() {
            self.transmit_queue.push_front(payload);
        }
    }

    const fn clear_halt(&mut self) {
        self.halted = false;
        self.next_pid = DataToggle::Zero;
    }
}

/// Reports invalid configuration or packet order for a full-speed USB device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DeviceError {
    /// An endpoint number and direction are configured more than once.
    #[error("USB endpoint {endpoint:?} {direction:?} is already configured")]
    EndpointAlreadyConfigured {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// An endpoint operation refers to a number/direction pair that is not configured.
    #[error("USB endpoint {endpoint:?} {direction:?} is not configured")]
    EndpointNotConfigured {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// An active isochronous endpoint does not support the endpoint halt feature.
    #[error("USB isochronous endpoints cannot be halted")]
    IsochronousEndpointCannotHalt,
    /// A packet requiring a preceding token or response has no matching transaction.
    #[error("USB device received data or handshake without its matching transaction")]
    UnexpectedPacketSequence,
    /// SETUP tokens are valid only for endpoint zero.
    #[error("USB SETUP token targets endpoint {0:?}, expected endpoint zero")]
    SetupEndpointNotZero(Endpoint),
    /// A SETUP transaction's data packet must use DATA0.
    #[error("USB SETUP transaction received {0:?}, expected DATA0")]
    InvalidSetupDataPid(DataPid),
    /// A control-transfer status OUT packet must use DATA1.
    #[error("USB control status OUT received {0:?}, expected DATA1")]
    InvalidControlStatusPid(DataPid),
    /// A control-transfer status OUT packet must have an empty payload.
    #[error("USB control status OUT has {0} payload bytes, expected zero")]
    InvalidControlStatusLength(usize),
    /// The supplied device descriptor has invalid fields or endpoint-zero sizing.
    #[error("USB device descriptor is invalid or disagrees with endpoint zero")]
    InvalidDeviceDescriptor,
    /// The supplied configuration descriptor or its interface/endpoint topology is invalid.
    #[error("USB configuration descriptor is invalid")]
    InvalidConfigurationDescriptor,
    /// A configured USB string descriptor uses the reserved zero language ID.
    #[error("USB string descriptors require a nonzero language ID")]
    InvalidStringLanguageId,
    /// A language ID appears more than once in the configured language sets.
    #[error("USB language ID 0x{0:04X} is configured more than once")]
    DuplicateStringLanguageId(u16),
    /// The language-ID descriptor cannot contain more than 126 language IDs.
    #[error("{count} USB string languages supplied; maximum is 126")]
    TooManyStringLanguages { count: usize },
    /// A configured USB string descriptor exceeds the one-byte USB descriptor length field.
    #[error("USB string descriptor has {utf16_units} UTF-16 code units; maximum is 126")]
    StringDescriptorTooLong { utf16_units: usize },
    /// More string descriptors were supplied than can be addressed by an 8-bit descriptor index.
    #[error("{count} USB string descriptors supplied; maximum is 255")]
    TooManyStringDescriptors { count: usize },
    /// A class/vendor control request has the wrong direction for its configured transfer.
    #[error("USB class/vendor control request has an invalid direction or request type")]
    InvalidClassControlRequest,
    /// A setup-request payload could not be decoded.
    #[error(transparent)]
    SetupPacket(#[from] SetupPacketError),
    /// An endpoint operation failed.
    #[error(transparent)]
    Endpoint(#[from] EndpointError),
}

struct ConfiguredEndpoint {
    number: Endpoint,
    endpoint: FullSpeedEndpoint,
}

struct ConfiguredEndpointStatus {
    number: Endpoint,
    direction: EndpointDirection,
    halted: bool,
}

struct StringDescriptorSet {
    language_id: u16,
    descriptors: Vec<Vec<u8>>,
}

struct ConfiguredClassControlIn {
    request: SetupPacket,
    response: Vec<u8>,
}

struct ConfiguredClassControlOut {
    request: SetupPacket,
    received: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfigurationParseError {
    DescriptorLength,
    InterfaceDescriptor,
    EndpointDescriptor,
    Topology,
}

#[derive(Clone, Copy)]
enum DescriptorSpeed {
    Low,
    Full,
    High,
}

impl DescriptorSpeed {
    const fn valid_endpoint_zero_size(self, maximum_packet_size: u8) -> bool {
        match self {
            Self::Low => maximum_packet_size == 8,
            Self::Full => matches!(maximum_packet_size, 8 | 16 | 32 | 64),
            Self::High => maximum_packet_size == 64,
        }
    }
}

#[derive(Clone, Copy)]
enum PendingOut {
    Data(Endpoint),
    Setup(Endpoint),
    Ignore,
}

#[derive(Clone, Copy)]
enum ControlTransferState {
    Idle,
    DataIn { packets_remaining: usize },
    DataOut { bytes_received: usize },
    StatusOut,
    StatusIn(Option<ControlStatusAction>),
}

#[derive(Clone, Copy)]
enum ControlStatusAction {
    SetAddress(Address),
    SetConfiguration(u8),
    SetInterface {
        interface_number: u8,
        alternate_setting: u8,
    },
    SetEndpointHalt {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    ClearEndpointHalt {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    ClassControlOut(SetupPacket),
    SetRemoteWakeup(bool),
}

const CONTROL_ENDPOINT: Endpoint = Endpoint(0);
const REQUEST_GET_STATUS: u8 = 0;
const REQUEST_CLEAR_FEATURE: u8 = 1;
const REQUEST_SET_FEATURE: u8 = 3;
const REQUEST_GET_DESCRIPTOR: u8 = 6;
const REQUEST_SET_ADDRESS: u8 = 5;
const REQUEST_GET_CONFIGURATION: u8 = 8;
const REQUEST_SET_CONFIGURATION: u8 = 9;
const REQUEST_GET_INTERFACE: u8 = 10;
const REQUEST_SET_INTERFACE: u8 = 11;
const FEATURE_ENDPOINT_HALT: u16 = 0;
const FEATURE_DEVICE_REMOTE_WAKEUP: u16 = 1;
const DESCRIPTOR_DEVICE: u8 = 1;
const DESCRIPTOR_CONFIGURATION: u8 = 2;
const DESCRIPTOR_STRING: u8 = 3;
const DESCRIPTOR_INTERFACE: u8 = 4;
const DESCRIPTOR_ENDPOINT: u8 = 5;
const STRING_DESCRIPTOR_HEADER_LENGTH: usize = 2;
const MAX_STRING_DESCRIPTOR_INDEX: usize = u8::MAX as usize;
const MAX_STRING_LANGUAGES: usize = (u8::MAX as usize - STRING_DESCRIPTOR_HEADER_LENGTH) / 2;
const DEVICE_DESCRIPTOR_LENGTH: usize = 18;
const CONFIGURATION_DESCRIPTOR_LENGTH: usize = 9;
const DEVICE_DESCRIPTOR_LENGTH_U16: u16 = DEVICE_DESCRIPTOR_LENGTH as u16;
const CONFIGURATION_DESCRIPTOR_LENGTH_U16: u16 = CONFIGURATION_DESCRIPTOR_LENGTH as u16;
const REQUEST_TYPE_STANDARD_DEVICE_IN: u8 = 0x80;
const REQUEST_TYPE_STANDARD_DEVICE_OUT: u8 = 0x00;
const REQUEST_TYPE_STANDARD_ENDPOINT_IN: u8 = 0x82;
const REQUEST_TYPE_STANDARD_ENDPOINT_OUT: u8 = 0x02;
const REQUEST_TYPE_STANDARD_INTERFACE_IN: u8 = 0x81;
const REQUEST_TYPE_STANDARD_INTERFACE_OUT: u8 = 0x01;

const fn is_class_or_vendor_control_in(request: SetupPacket) -> bool {
    let request_type = request.request_type();
    request_type & 0x80 != 0 && matches!(request_type & 0x60, 0x20 | 0x40)
}

const fn is_class_or_vendor_control_out(request: SetupPacket) -> bool {
    let request_type = request.request_type();
    request_type & 0x80 == 0 && matches!(request_type & 0x60, 0x20 | 0x40)
}

fn has_configuration_descriptor_header(descriptor: &[u8]) -> bool {
    descriptor.len() >= 2
        && usize::from(descriptor[0]) == CONFIGURATION_DESCRIPTOR_LENGTH
        && descriptor[1] == DESCRIPTOR_CONFIGURATION
}

fn is_complete_configuration_descriptor(descriptor: &[u8]) -> bool {
    descriptor.len() >= CONFIGURATION_DESCRIPTOR_LENGTH
        && has_configuration_descriptor_header(descriptor)
        && usize::from(u16::from_le_bytes([descriptor[2], descriptor[3]])) == descriptor.len()
        && descriptor[5] != 0
}

fn finish_interface(
    current_interface: Option<(UsbInterfaceDescriptor, usize)>,
    interfaces: &mut Vec<UsbInterfaceDescriptor>,
) -> Result<(), ConfigurationParseError> {
    if let Some((interface, expected_endpoints)) = current_interface {
        if interface.endpoints.len() != expected_endpoints {
            return Err(ConfigurationParseError::Topology);
        }
        interfaces.push(interface);
    }
    Ok(())
}

fn parse_configuration_interfaces(
    descriptor: &[u8],
    speed: DescriptorSpeed,
) -> Result<Vec<UsbInterfaceDescriptor>, ConfigurationParseError> {
    if !is_complete_configuration_descriptor(descriptor) {
        return Err(ConfigurationParseError::DescriptorLength);
    }
    let mut interfaces = Vec::new();
    let mut interface_numbers = HashSet::new();
    let mut alternate_settings = HashSet::new();
    let mut endpoint_addresses = HashSet::new();
    let mut endpoint_owners = HashMap::new();
    let mut current_interface = None;
    let mut offset = CONFIGURATION_DESCRIPTOR_LENGTH;
    while offset < descriptor.len() {
        let remaining = descriptor
            .get(offset..)
            .ok_or(ConfigurationParseError::DescriptorLength)?;
        let descriptor_length = remaining
            .first()
            .copied()
            .map(usize::from)
            .ok_or(ConfigurationParseError::DescriptorLength)?;
        if descriptor_length < 2 || descriptor_length > remaining.len() {
            return Err(ConfigurationParseError::DescriptorLength);
        }
        let item = &remaining[..descriptor_length];
        match item[1] {
            DESCRIPTOR_INTERFACE => {
                finish_interface(current_interface.take(), &mut interfaces)?;
                endpoint_addresses.clear();
                if descriptor_length != 9 {
                    return Err(ConfigurationParseError::InterfaceDescriptor);
                }
                let number = item[2];
                let alternate_setting = item[3];
                if !alternate_settings.insert((number, alternate_setting)) {
                    return Err(ConfigurationParseError::Topology);
                }
                interface_numbers.insert(number);
                current_interface = Some((
                    UsbInterfaceDescriptor {
                        number,
                        alternate_setting,
                        class_code: item[5],
                        subclass_code: item[6],
                        protocol_code: item[7],
                        string_index: item[8],
                        endpoints: Vec::new(),
                    },
                    usize::from(item[4]),
                ));
            }
            DESCRIPTOR_ENDPOINT => {
                if descriptor_length != 7 {
                    return Err(ConfigurationParseError::EndpointDescriptor);
                }
                let Some((interface, _)) = current_interface.as_mut() else {
                    return Err(ConfigurationParseError::Topology);
                };
                let address = item[2];
                if address & 0x70 != 0 || address & 0x0f == 0 {
                    return Err(ConfigurationParseError::EndpointDescriptor);
                }
                if !endpoint_addresses.insert(address) {
                    return Err(ConfigurationParseError::Topology);
                }
                if let Some(owner) = endpoint_owners.get(&address) {
                    if *owner != interface.number {
                        return Err(ConfigurationParseError::Topology);
                    }
                } else {
                    endpoint_owners.insert(address, interface.number);
                }
                let endpoint = Endpoint::new(address & 0x0f)
                    .map_err(|_| ConfigurationParseError::EndpointDescriptor)?;
                let direction = if address & 0x80 == 0 {
                    EndpointDirection::Out
                } else {
                    EndpointDirection::In
                };
                let attributes = item[3];
                let transfer_type = match attributes & 0x03 {
                    1 => EndpointTransferType::Isochronous,
                    2 => EndpointTransferType::Bulk,
                    3 => EndpointTransferType::Interrupt,
                    _ => return Err(ConfigurationParseError::EndpointDescriptor),
                };
                let maximum_packet_size = u16::from_le_bytes([item[4], item[5]]);
                let supported_endpoint = match speed {
                    DescriptorSpeed::Low => {
                        (1..=8).contains(&maximum_packet_size)
                            && transfer_type == EndpointTransferType::Interrupt
                            && attributes & 0xfc == 0
                            && item[6] >= 10
                    }
                    DescriptorSpeed::Full => {
                        maximum_packet_size & !0x07ff == 0
                            && match transfer_type {
                                EndpointTransferType::Isochronous => {
                                    attributes & 0xc0 == 0
                                        && attributes & 0x30 != 0x30
                                        && (1..=1023).contains(&maximum_packet_size)
                                        && (1..=16).contains(&item[6])
                                }
                                EndpointTransferType::Bulk => {
                                    attributes & 0xfc == 0
                                        && matches!(maximum_packet_size, 8 | 16 | 32 | 64)
                                }
                                EndpointTransferType::Interrupt => {
                                    attributes & 0xfc == 0
                                        && (1..=64).contains(&maximum_packet_size)
                                        && item[6] != 0
                                }
                            }
                    }
                    DescriptorSpeed::High => {
                        let payload_size = maximum_packet_size & 0x07ff;
                        let transactions = (maximum_packet_size >> 11) & 0x03;
                        maximum_packet_size & 0xe000 == 0
                            && match transfer_type {
                                EndpointTransferType::Isochronous => {
                                    attributes & 0xc0 == 0
                                        && attributes & 0x30 != 0x30
                                        && (1..=1024).contains(&payload_size)
                                        && transactions != 0x03
                                        && (1..=16).contains(&item[6])
                                        && (transactions == 0 || item[6] == 1)
                                }
                                EndpointTransferType::Bulk => {
                                    attributes & 0xfc == 0 && maximum_packet_size == 512
                                }
                                EndpointTransferType::Interrupt => {
                                    attributes & 0xfc == 0
                                        && (1..=1024).contains(&payload_size)
                                        && transactions != 0x03
                                        && (1..=16).contains(&item[6])
                                }
                            }
                    }
                };
                if !supported_endpoint {
                    return Err(ConfigurationParseError::EndpointDescriptor);
                }
                interface.endpoints.push(UsbEndpointDescriptor {
                    endpoint,
                    direction,
                    transfer_type,
                    maximum_packet_size,
                    interval: item[6],
                });
            }
            _ => {}
        }
        offset += descriptor_length;
    }
    finish_interface(current_interface, &mut interfaces)?;
    let expected_interface_count = usize::from(descriptor[4]);
    if interface_numbers.len() != expected_interface_count {
        return Err(ConfigurationParseError::Topology);
    }
    for expected_number in 0..descriptor[4] {
        if !interface_numbers.contains(&expected_number) {
            return Err(ConfigurationParseError::Topology);
        }
        let mut setting_numbers: Vec<u8> = alternate_settings
            .iter()
            .filter_map(|(interface_number, alternate_setting)| {
                (*interface_number == expected_number).then_some(*alternate_setting)
            })
            .collect();
        setting_numbers.sort_unstable();
        if setting_numbers
            .iter()
            .enumerate()
            .any(|(index, alternate_setting)| usize::from(*alternate_setting) != index)
        {
            return Err(ConfigurationParseError::Topology);
        }
    }
    Ok(interfaces)
}

fn active_endpoint_descriptor<'a>(
    interfaces: &'a [UsbInterfaceDescriptor],
    interface_alternates: &[(u8, u8)],
    number: Endpoint,
    direction: EndpointDirection,
) -> Option<&'a UsbEndpointDescriptor> {
    interfaces
        .iter()
        .filter(|interface| {
            interface_alternates
                .iter()
                .any(|(interface_number, setting)| {
                    *interface_number == interface.number && *setting == interface.alternate_setting
                })
        })
        .flat_map(|interface| interface.endpoints.iter())
        .find(|endpoint| endpoint.endpoint == number && endpoint.direction == direction)
}

fn encode_string_descriptor(value: &str) -> Result<Vec<u8>, DeviceError> {
    let code_units: Vec<u16> = value.encode_utf16().collect();
    let length = STRING_DESCRIPTOR_HEADER_LENGTH + code_units.len() * 2;
    let descriptor_length =
        u8::try_from(length).map_err(|_| DeviceError::StringDescriptorTooLong {
            utf16_units: code_units.len(),
        })?;
    let mut descriptor = Vec::with_capacity(length);
    descriptor.extend([descriptor_length, DESCRIPTOR_STRING]);
    for code_unit in code_units {
        descriptor.extend_from_slice(&code_unit.to_le_bytes());
    }
    Ok(descriptor)
}

const fn endpoint_address(index: u16) -> Option<(Endpoint, EndpointDirection)> {
    if index & 0xff70 != 0 {
        return None;
    }
    let endpoint = Endpoint((index & 0x0f) as u8);
    let direction = if index & 0x80 == 0 {
        EndpointDirection::Out
    } else {
        EndpointDirection::In
    };
    Some((endpoint, direction))
}

const fn endpoint_request_index(endpoint: Endpoint, direction: EndpointDirection) -> u16 {
    let direction_bit = match direction {
        EndpointDirection::Out => 0,
        EndpointDirection::In => 0x80,
    };
    endpoint.get() as u16 | direction_bit
}

/// Routes full-speed host packets to one addressed device and its configured endpoints.
///
/// OUT and SETUP tokens are paired with the following DATA packet. IN tokens return queued endpoint
/// data or NAK/STALL, and a later host ACK retires the pending IN packet. It serves one configured
/// device descriptor, indexed configuration descriptors and one string-descriptor language set,
/// plus standard address, configuration and interface requests. Interface selection is tracked, but
/// descriptor-declared endpoints are not yet activated automatically. An unaddressed token gets no
/// response. Endpoint status, halt-feature requests and packet-level bus-reset state changes are
/// modeled; reset signaling/timing and class requests are not.
pub struct FullSpeedDevice {
    address: Address,
    endpoints: Vec<ConfiguredEndpoint>,
    descriptor_endpoint_status: Vec<ConfiguredEndpointStatus>,
    pending_out: Option<PendingOut>,
    pending_in: Option<Endpoint>,
    device_descriptor: Option<[u8; 18]>,
    configuration_descriptors: Vec<Vec<u8>>,
    configuration_interfaces: Vec<Vec<UsbInterfaceDescriptor>>,
    string_descriptors: Option<Vec<StringDescriptorSet>>,
    class_control_in: Vec<ConfiguredClassControlIn>,
    class_control_out: Vec<ConfiguredClassControlOut>,
    pending_class_control_out: Option<(SetupPacket, Vec<u8>)>,
    configuration: u8,
    interface_alternates: Vec<(u8, u8)>,
    remote_wakeup_enabled: bool,
    control_transfer: ControlTransferState,
}

impl FullSpeedDevice {
    /// Creates a device that responds to the supplied USB address.
    pub const fn new(address: Address) -> Self {
        Self {
            address,
            endpoints: Vec::new(),
            descriptor_endpoint_status: Vec::new(),
            pending_out: None,
            pending_in: None,
            device_descriptor: None,
            configuration_descriptors: Vec::new(),
            configuration_interfaces: Vec::new(),
            string_descriptors: None,
            class_control_in: Vec::new(),
            class_control_out: Vec::new(),
            pending_class_control_out: None,
            configuration: 0,
            interface_alternates: Vec::new(),
            remote_wakeup_enabled: false,
            control_transfer: ControlTransferState::Idle,
        }
    }

    /// Returns the address used to match incoming token packets.
    pub const fn address(&self) -> Address {
        self.address
    }

    /// Resets the device address, configuration, pending transactions, halt state and DATA toggles.
    ///
    /// Configured endpoints, descriptors and application payload history remain available. An
    /// unacknowledged non-control IN payload is returned to its queue for retransmission.
    pub fn bus_reset(&mut self) {
        self.address = Address(0);
        self.configuration = 0;
        self.interface_alternates.clear();
        self.remote_wakeup_enabled = false;
        self.pending_out = None;
        self.pending_in = None;
        self.pending_class_control_out = None;
        self.control_transfer = ControlTransferState::Idle;
        for configured in &mut self.endpoints {
            if configured.number == CONTROL_ENDPOINT {
                configured.endpoint.reset_control_transfer();
                configured.endpoint.next_pid = DataToggle::Zero;
            } else {
                configured.endpoint.reset_bus_state();
            }
        }
        for configured in &mut self.descriptor_endpoint_status {
            configured.halted = false;
        }
    }

    /// Applies a newly assigned address after the caller completes the SET_ADDRESS status stage.
    pub const fn assign_address(&mut self, address: Address) {
        self.address = address;
        self.pending_out = None;
        self.pending_in = None;
        self.control_transfer = ControlTransferState::Idle;
    }

    /// Configures a device descriptor and one complete configuration descriptor.
    ///
    /// The device descriptor must advertise the configured endpoint-zero packet size and exactly
    /// one configuration. The configuration descriptor's `wTotalLength` must match its byte length.
    ///
    /// # Errors
    /// Returns [`DeviceError::InvalidDeviceDescriptor`] or
    /// [`DeviceError::InvalidConfigurationDescriptor`] when either descriptor is malformed, or
    /// [`DeviceError::EndpointNotConfigured`] if both endpoint-zero directions are not configured.
    pub fn configure_descriptors(
        &mut self,
        device_descriptor: [u8; DEVICE_DESCRIPTOR_LENGTH],
        configuration_descriptor: Vec<u8>,
    ) -> Result<(), DeviceError> {
        self.configure_configuration_descriptors(device_descriptor, vec![configuration_descriptor])
    }

    /// Configures a device descriptor and its indexed configuration descriptors.
    ///
    /// Configuration descriptor indices follow the supplied order; the first configuration is
    /// selected by [`FullSpeedHost::enumerate`]. The device descriptor's configuration count must
    /// match the supplied list. Configuration values must be nonzero and unique.
    ///
    /// # Errors
    /// Returns [`DeviceError::InvalidDeviceDescriptor`] or
    /// [`DeviceError::InvalidConfigurationDescriptor`] when a descriptor or count is invalid, or
    /// [`DeviceError::EndpointNotConfigured`] if either endpoint-zero direction is absent.
    pub fn configure_configuration_descriptors(
        &mut self,
        device_descriptor: [u8; DEVICE_DESCRIPTOR_LENGTH],
        configuration_descriptors: Vec<Vec<u8>>,
    ) -> Result<(), DeviceError> {
        self.configure_configuration_descriptors_at_speed(
            device_descriptor,
            configuration_descriptors,
            DescriptorSpeed::Full,
        )
    }

    /// Configures a Low-Speed device descriptor and its indexed configuration descriptors.
    ///
    /// Endpoint zero must be configured in both directions with an 8-byte maximum packet size.
    /// Non-control endpoints must be interrupt endpoints with 1–8-byte packets and intervals of
    /// 10–255 frames. Packet timing and electrical behavior are outside this model.
    ///
    /// # Errors
    /// Returns [`DeviceError::InvalidDeviceDescriptor`] or
    /// [`DeviceError::InvalidConfigurationDescriptor`] for invalid descriptors, or
    /// [`DeviceError::EndpointNotConfigured`] if endpoint zero is missing in either direction.
    pub fn configure_low_speed_configuration_descriptors(
        &mut self,
        device_descriptor: [u8; DEVICE_DESCRIPTOR_LENGTH],
        configuration_descriptors: Vec<Vec<u8>>,
    ) -> Result<(), DeviceError> {
        self.configure_configuration_descriptors_at_speed(
            device_descriptor,
            configuration_descriptors,
            DescriptorSpeed::Low,
        )?;
        self.configure_descriptor_endpoint_status();
        Ok(())
    }

    /// Configures a Low-Speed device descriptor and one complete configuration descriptor.
    ///
    /// # Errors
    /// Returns the same validation errors as
    /// [`Self::configure_low_speed_configuration_descriptors`].
    pub fn configure_low_speed_descriptors(
        &mut self,
        device_descriptor: [u8; DEVICE_DESCRIPTOR_LENGTH],
        configuration_descriptor: Vec<u8>,
    ) -> Result<(), DeviceError> {
        self.configure_low_speed_configuration_descriptors(
            device_descriptor,
            vec![configuration_descriptor],
        )
    }

    pub(crate) fn configure_high_speed_configuration_descriptors(
        &mut self,
        device_descriptor: [u8; DEVICE_DESCRIPTOR_LENGTH],
        configuration_descriptors: Vec<Vec<u8>>,
    ) -> Result<(), DeviceError> {
        self.configure_configuration_descriptors_at_speed(
            device_descriptor,
            configuration_descriptors,
            DescriptorSpeed::High,
        )?;
        self.configure_descriptor_endpoint_status();
        Ok(())
    }

    fn configure_descriptor_endpoint_status(&mut self) {
        let mut endpoint_statuses = Vec::new();
        for endpoint in self
            .configuration_interfaces
            .iter()
            .flatten()
            .flat_map(UsbInterfaceDescriptor::endpoints)
        {
            if endpoint.endpoint() == CONTROL_ENDPOINT
                || endpoint.transfer_type() == EndpointTransferType::Isochronous
            {
                continue;
            }
            if endpoint_statuses
                .iter()
                .any(|configured: &ConfiguredEndpointStatus| {
                    configured.number == endpoint.endpoint()
                        && configured.direction == endpoint.direction()
                })
            {
                continue;
            }
            endpoint_statuses.push(ConfiguredEndpointStatus {
                number: endpoint.endpoint(),
                direction: endpoint.direction(),
                halted: false,
            });
        }
        self.descriptor_endpoint_status = endpoint_statuses;
    }

    fn configure_configuration_descriptors_at_speed(
        &mut self,
        device_descriptor: [u8; DEVICE_DESCRIPTOR_LENGTH],
        configuration_descriptors: Vec<Vec<u8>>,
        speed: DescriptorSpeed,
    ) -> Result<(), DeviceError> {
        if usize::from(device_descriptor[0]) != DEVICE_DESCRIPTOR_LENGTH
            || device_descriptor[1] != DESCRIPTOR_DEVICE
            || !speed.valid_endpoint_zero_size(device_descriptor[7])
            || configuration_descriptors.is_empty()
            || configuration_descriptors.len() != usize::from(device_descriptor[17])
        {
            return Err(DeviceError::InvalidDeviceDescriptor);
        }
        let control_out = self
            .endpoint(CONTROL_ENDPOINT, EndpointDirection::Out)
            .ok_or(DeviceError::EndpointNotConfigured {
                endpoint: CONTROL_ENDPOINT,
                direction: EndpointDirection::Out,
            })?;
        let control_in = self
            .endpoint(CONTROL_ENDPOINT, EndpointDirection::In)
            .ok_or(DeviceError::EndpointNotConfigured {
                endpoint: CONTROL_ENDPOINT,
                direction: EndpointDirection::In,
            })?;
        let maximum_packet_size = usize::from(device_descriptor[7]);
        if control_out.maximum_packet_size() != maximum_packet_size
            || control_in.maximum_packet_size() != maximum_packet_size
        {
            return Err(DeviceError::InvalidDeviceDescriptor);
        }
        let mut configuration_values = HashSet::new();
        let mut configuration_interfaces = Vec::with_capacity(configuration_descriptors.len());
        for descriptor in &configuration_descriptors {
            if !is_complete_configuration_descriptor(descriptor) {
                return Err(DeviceError::InvalidConfigurationDescriptor);
            }
            let interfaces = parse_configuration_interfaces(descriptor, speed)
                .map_err(|_| DeviceError::InvalidConfigurationDescriptor)?;
            if !configuration_values.insert(descriptor[5]) {
                return Err(DeviceError::InvalidConfigurationDescriptor);
            }
            configuration_interfaces.push(interfaces);
        }
        self.device_descriptor = Some(device_descriptor);
        self.configuration_descriptors = configuration_descriptors;
        self.configuration_interfaces = configuration_interfaces;
        self.configuration = 0;
        self.interface_alternates.clear();
        Ok(())
    }

    /// Configures one language ID and its indexed USB string descriptors.
    ///
    /// `strings[0]` is descriptor index 1; descriptor index 0 is generated as the language-ID
    /// descriptor. Text is encoded as UTF-16LE. Calling this method replaces all configured
    /// language and string descriptors with this one language.
    ///
    /// # Errors
    /// Returns [`DeviceError::InvalidStringLanguageId`] for language ID zero,
    /// [`DeviceError::TooManyStringDescriptors`] for more than 255 strings, or
    /// [`DeviceError::StringDescriptorTooLong`] when a string cannot fit the USB length field.
    pub fn configure_string_descriptors(
        &mut self,
        language_id: u16,
        strings: Vec<String>,
    ) -> Result<(), DeviceError> {
        self.configure_string_descriptor_languages(vec![(language_id, strings)])
    }

    /// Configures indexed USB string descriptors for multiple language IDs.
    ///
    /// Each string list uses index 1 for its first string; index 0 is generated from all language
    /// IDs. Calling this method replaces all configured language and string descriptors. An empty
    /// list clears string-descriptor support.
    ///
    /// # Errors
    /// Returns [`DeviceError::InvalidStringLanguageId`] for language ID zero,
    /// [`DeviceError::DuplicateStringLanguageId`] for a repeated ID,
    /// [`DeviceError::TooManyStringLanguages`] for more than 126 language IDs,
    /// [`DeviceError::TooManyStringDescriptors`] for more than 255 strings in one language, or
    /// [`DeviceError::StringDescriptorTooLong`] when a string cannot fit the USB length field.
    pub fn configure_string_descriptor_languages(
        &mut self,
        language_sets: Vec<(u16, Vec<String>)>,
    ) -> Result<(), DeviceError> {
        if language_sets.len() > MAX_STRING_LANGUAGES {
            return Err(DeviceError::TooManyStringLanguages {
                count: language_sets.len(),
            });
        }
        let mut language_ids = HashSet::new();
        let mut configured_sets = Vec::with_capacity(language_sets.len());
        for (language_id, strings) in language_sets {
            if language_id == 0 {
                return Err(DeviceError::InvalidStringLanguageId);
            }
            if !language_ids.insert(language_id) {
                return Err(DeviceError::DuplicateStringLanguageId(language_id));
            }
            if strings.len() > MAX_STRING_DESCRIPTOR_INDEX {
                return Err(DeviceError::TooManyStringDescriptors {
                    count: strings.len(),
                });
            }
            let descriptors = strings
                .iter()
                .map(|string| encode_string_descriptor(string))
                .collect::<Result<Vec<_>, _>>()?;
            configured_sets.push(StringDescriptorSet {
                language_id,
                descriptors,
            });
        }
        self.string_descriptors = (!configured_sets.is_empty()).then_some(configured_sets);
        Ok(())
    }

    /// Configures the response for one exact class/vendor device-to-host control request.
    ///
    /// The request's type bits must identify a class or vendor request, its direction must be IN,
    /// and `wLength` must be nonzero. A response shorter than `wLength` ends with a short packet;
    /// a response longer than `wLength` is truncated. Configuring the same request again replaces
    /// its previous response.
    ///
    /// # Errors
    /// Returns [`DeviceError::InvalidClassControlRequest`] for a standard, OUT, or zero-length
    /// request.
    pub fn configure_class_control_in(
        &mut self,
        request: SetupPacket,
        response: Vec<u8>,
    ) -> Result<(), DeviceError> {
        if !is_class_or_vendor_control_in(request) || request.length() == 0 {
            return Err(DeviceError::InvalidClassControlRequest);
        }
        if let Some(configured) = self
            .class_control_in
            .iter_mut()
            .find(|configured| configured.request == request)
        {
            configured.response = response;
        } else {
            self.class_control_in
                .push(ConfiguredClassControlIn { request, response });
        }
        Ok(())
    }

    /// Configures one exact class/vendor host-to-device control request.
    ///
    /// The request's type bits must identify a class or vendor request. Data-bearing requests are
    /// accepted in packets until `wLength` bytes arrive; a zero-length request proceeds directly to
    /// its status stage. Completed payloads can be read with
    /// [`Self::received_class_control_out_payloads`]. Configuring the same request again keeps its
    /// completed-payload history.
    ///
    /// # Errors
    /// Returns [`DeviceError::InvalidClassControlRequest`] for a standard or IN request.
    pub fn configure_class_control_out(&mut self, request: SetupPacket) -> Result<(), DeviceError> {
        if !is_class_or_vendor_control_out(request) {
            return Err(DeviceError::InvalidClassControlRequest);
        }
        if !self
            .class_control_out
            .iter()
            .any(|configured| configured.request == request)
        {
            self.class_control_out.push(ConfiguredClassControlOut {
                request,
                received: Vec::new(),
            });
        }
        Ok(())
    }

    /// Returns completed data payloads for a configured class/vendor OUT request.
    pub fn received_class_control_out_payloads(&self, request: SetupPacket) -> Option<&[Vec<u8>]> {
        self.class_control_out
            .iter()
            .find(|configured| configured.request == request)
            .map(|configured| configured.received.as_slice())
    }

    /// Adds one endpoint with its direction and full-speed maximum packet size.
    ///
    /// # Errors
    /// Returns [`DeviceError::EndpointAlreadyConfigured`] for a duplicate number/direction pair or
    /// [`DeviceError::Endpoint`] if the maximum packet size is invalid.
    pub fn configure_endpoint(
        &mut self,
        number: Endpoint,
        direction: EndpointDirection,
        maximum_packet_size: usize,
    ) -> Result<(), DeviceError> {
        if self.endpoints.iter().any(|configured| {
            configured.number == number && configured.endpoint.direction == direction
        }) {
            return Err(DeviceError::EndpointAlreadyConfigured {
                endpoint: number,
                direction,
            });
        }
        let endpoint = FullSpeedEndpoint::new(direction, maximum_packet_size)?;
        self.endpoints.push(ConfiguredEndpoint { number, endpoint });
        Ok(())
    }

    /// Queues a payload for the next IN token on the selected endpoint.
    ///
    /// # Errors
    /// Returns [`DeviceError::EndpointNotConfigured`] if no matching IN endpoint exists, or
    /// [`DeviceError::Endpoint`] if the payload exceeds the endpoint's maximum packet size.
    pub fn queue_in_payload(
        &mut self,
        number: Endpoint,
        payload: Vec<u8>,
    ) -> Result<(), DeviceError> {
        self.endpoint_mut(number, EndpointDirection::In)
            .ok_or(DeviceError::EndpointNotConfigured {
                endpoint: number,
                direction: EndpointDirection::In,
            })?
            .queue_in_payload(payload)?;
        Ok(())
    }

    /// Sets whether a configured non-isochronous endpoint responds with STALL.
    ///
    /// # Errors
    /// Returns [`DeviceError::EndpointNotConfigured`] if the number/direction pair is absent, or
    /// [`DeviceError::IsochronousEndpointCannotHalt`] for an active isochronous endpoint.
    pub fn set_endpoint_halted(
        &mut self,
        number: Endpoint,
        direction: EndpointDirection,
        halted: bool,
    ) -> Result<(), DeviceError> {
        if self.active_endpoint_transfer_type(number, direction)
            == Some(EndpointTransferType::Isochronous)
        {
            return Err(DeviceError::IsochronousEndpointCannotHalt);
        }
        if let Some(endpoint) = self.endpoint_mut(number, direction) {
            endpoint.set_halted(halted);
        } else if let Some(status) = self.endpoint_status_mut(number, direction) {
            status.halted = halted;
        } else {
            return Err(DeviceError::EndpointNotConfigured {
                endpoint: number,
                direction,
            });
        }
        Ok(())
    }

    /// Returns accepted OUT payloads for a configured OUT endpoint.
    pub fn received_out_payloads(&self, number: Endpoint) -> Option<&[Vec<u8>]> {
        self.endpoint(number, EndpointDirection::Out)
            .map(FullSpeedEndpoint::received_out_payloads)
    }

    /// Processes one decoded host packet and returns the device's packet response, if any.
    ///
    /// OUT and SETUP tokens await a following DATA packet; an IN token immediately returns DATA or a
    /// handshake; a host ACK retires the most recently returned non-isochronous IN data packet.
    /// Isochronous endpoints use DATA0 without handshakes. SOF and tokens for other addresses produce no
    /// response.
    ///
    /// # Errors
    /// Returns [`DeviceError::UnexpectedPacketSequence`] for data or a handshake without a matching
    /// token/response, [`DeviceError::SetupEndpointNotZero`], [`DeviceError::InvalidSetupDataPid`],
    /// [`DeviceError::InvalidControlStatusPid`], [`DeviceError::InvalidControlStatusLength`] or
    /// [`DeviceError::SetupPacket`] for malformed control transactions, or
    /// [`DeviceError::Endpoint`] when an endpoint rejects a packet.
    pub fn handle_packet(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, DeviceError> {
        match &packet.kind {
            PacketKind::Token {
                pid,
                address,
                endpoint,
            } => self.handle_token(*pid, *address, *endpoint),
            PacketKind::Data { pid, payload } => self
                .handle_out_data(*pid, payload)
                .map(|handshake| handshake.map(UsbPacket::handshake)),
            PacketKind::Handshake(pid) => self.handle_host_handshake(*pid).map(|()| None),
            PacketKind::Sof(_) => {
                self.pending_out = None;
                self.pending_in = None;
                Ok(None)
            }
        }
    }

    fn handle_token(
        &mut self,
        pid: TokenPid,
        address: Address,
        number: Endpoint,
    ) -> Result<Option<UsbPacket>, DeviceError> {
        match pid {
            TokenPid::Out => {
                if !self.begin_out_transaction(address, number, false) {
                    self.pending_out = Some(PendingOut::Ignore);
                }
                Ok(None)
            }
            TokenPid::Setup => {
                if address != self.address {
                    self.pending_out = Some(PendingOut::Ignore);
                    self.pending_in = None;
                    return Ok(None);
                }
                if number != CONTROL_ENDPOINT {
                    self.pending_out = None;
                    self.pending_in = None;
                    return Err(DeviceError::SetupEndpointNotZero(number));
                }
                self.begin_out_transaction(address, number, true);
                Ok(None)
            }
            TokenPid::In => self.begin_in_transaction(address, number),
            TokenPid::Ping => {
                self.pending_out = None;
                self.pending_in = None;
                Ok(None)
            }
        }
    }

    fn begin_out_transaction(&mut self, address: Address, number: Endpoint, setup: bool) -> bool {
        self.pending_out = None;
        self.pending_in = None;
        if address != self.address {
            return false;
        }
        self.pending_out = Some(if setup {
            PendingOut::Setup(number)
        } else {
            PendingOut::Data(number)
        });
        true
    }

    fn begin_in_transaction(
        &mut self,
        address: Address,
        number: Endpoint,
    ) -> Result<Option<UsbPacket>, DeviceError> {
        self.pending_out = None;
        self.pending_in = None;
        if address != self.address {
            return Ok(None);
        }
        if !self.endpoint_is_active(number, EndpointDirection::In) {
            return Ok(Some(UsbPacket::handshake(HandshakePid::Stall)));
        }
        let is_isochronous = self.active_endpoint_transfer_type(number, EndpointDirection::In)
            == Some(EndpointTransferType::Isochronous);
        let Some(endpoint) = self.endpoint_mut(number, EndpointDirection::In) else {
            return Ok(Some(UsbPacket::handshake(HandshakePid::Stall)));
        };
        let response = if is_isochronous {
            endpoint.next_isochronous_in_packet()?
        } else {
            Some(endpoint.next_in_packet()?)
        };
        if !is_isochronous
            && response
                .as_ref()
                .is_some_and(|packet| matches!(&packet.kind, PacketKind::Data { .. }))
        {
            self.pending_in = Some(number);
        }
        Ok(response)
    }

    fn handle_out_data(
        &mut self,
        pid: DataPid,
        payload: &[u8],
    ) -> Result<Option<HandshakePid>, DeviceError> {
        let pending = self
            .pending_out
            .take()
            .ok_or(DeviceError::UnexpectedPacketSequence)?;
        match pending {
            PendingOut::Data(number) => self.handle_regular_out_data(number, pid, payload),
            PendingOut::Setup(number) => self.handle_setup_data(number, pid, payload).map(Some),
            PendingOut::Ignore => Ok(None),
        }
    }

    fn handle_setup_data(
        &mut self,
        number: Endpoint,
        pid: DataPid,
        payload: &[u8],
    ) -> Result<HandshakePid, DeviceError> {
        if pid != DataPid::Data0 {
            return Err(DeviceError::InvalidSetupDataPid(pid));
        }
        let request = SetupPacket::from_bytes(payload)?;
        let response = match self.endpoint_mut(number, EndpointDirection::Out) {
            Some(endpoint) => {
                endpoint.set_halted(false);
                endpoint.receive_out_data(pid, payload)?
            }
            None => HandshakePid::Stall,
        };
        if response == HandshakePid::Ack {
            self.reset_control_endpoints();
            self.start_control_request(request)?;
        }
        Ok(response)
    }

    fn handle_regular_out_data(
        &mut self,
        number: Endpoint,
        pid: DataPid,
        payload: &[u8],
    ) -> Result<Option<HandshakePid>, DeviceError> {
        if !self.endpoint_is_active(number, EndpointDirection::Out) {
            return Ok(Some(HandshakePid::Stall));
        }
        if self.active_endpoint_transfer_type(number, EndpointDirection::Out)
            == Some(EndpointTransferType::Isochronous)
        {
            self.endpoint_mut(number, EndpointDirection::Out)
                .ok_or(DeviceError::EndpointNotConfigured {
                    endpoint: number,
                    direction: EndpointDirection::Out,
                })?
                .receive_isochronous_out_data(pid, payload)?;
            return Ok(None);
        }
        if number == CONTROL_ENDPOINT {
            match self.control_transfer {
                ControlTransferState::DataOut { bytes_received } => {
                    return self
                        .handle_class_control_out_data(pid, payload, bytes_received)
                        .map(Some);
                }
                ControlTransferState::StatusIn(Some(ControlStatusAction::ClassControlOut(
                    request,
                ))) => {
                    let duplicate_final_packet = request.length() != 0
                        && self.pending_class_control_out.as_ref().is_some_and(
                            |(pending_request, bytes)| {
                                *pending_request == request
                                    && bytes.len() == usize::from(request.length())
                            },
                        )
                        && self
                            .endpoint(CONTROL_ENDPOINT, EndpointDirection::Out)
                            .is_some_and(|endpoint| pid != endpoint.next_data_pid());
                    if duplicate_final_packet {
                        let response = self
                            .endpoint_mut(CONTROL_ENDPOINT, EndpointDirection::Out)
                            .ok_or(DeviceError::EndpointNotConfigured {
                                endpoint: CONTROL_ENDPOINT,
                                direction: EndpointDirection::Out,
                            })?
                            .receive_out_data(pid, payload)?;
                        return Ok(Some(response));
                    }
                    return Ok(Some(HandshakePid::Stall));
                }
                ControlTransferState::StatusOut => {
                    // Keep this stage armed so a host can retry when it misses the ACK.
                    if pid != DataPid::Data1 {
                        return Err(DeviceError::InvalidControlStatusPid(pid));
                    }
                    if !payload.is_empty() {
                        return Err(DeviceError::InvalidControlStatusLength(payload.len()));
                    }
                }
                _ => return Ok(Some(HandshakePid::Stall)),
            }
        }
        let response = match self.endpoint_mut(number, EndpointDirection::Out) {
            Some(endpoint) => endpoint.receive_out_data(pid, payload)?,
            None => HandshakePid::Stall,
        };
        Ok(Some(response))
    }

    fn handle_class_control_out_data(
        &mut self,
        pid: DataPid,
        payload: &[u8],
        bytes_received: usize,
    ) -> Result<HandshakePid, DeviceError> {
        let (pending_request, _) = self
            .pending_class_control_out
            .as_ref()
            .ok_or(DeviceError::UnexpectedPacketSequence)?;
        let request = *pending_request;
        let endpoint = self
            .endpoint(CONTROL_ENDPOINT, EndpointDirection::Out)
            .ok_or(DeviceError::EndpointNotConfigured {
                endpoint: CONTROL_ENDPOINT,
                direction: EndpointDirection::Out,
            })?;
        let expected_pid = endpoint.next_data_pid();
        if pid != expected_pid {
            return self
                .endpoint_mut(CONTROL_ENDPOINT, EndpointDirection::Out)
                .ok_or(DeviceError::EndpointNotConfigured {
                    endpoint: CONTROL_ENDPOINT,
                    direction: EndpointDirection::Out,
                })?
                .receive_out_data(pid, payload)
                .map_err(DeviceError::from);
        }

        let expected_length = usize::from(request.length());
        let expected_packet_length = expected_length
            .saturating_sub(bytes_received)
            .min(endpoint.maximum_packet_size());
        if payload.len() != expected_packet_length {
            self.stall_control_endpoints();
            return Ok(HandshakePid::Stall);
        }
        let response = self
            .endpoint_mut(CONTROL_ENDPOINT, EndpointDirection::Out)
            .ok_or(DeviceError::EndpointNotConfigured {
                endpoint: CONTROL_ENDPOINT,
                direction: EndpointDirection::Out,
            })?
            .receive_out_data(pid, payload)?;
        if response != HandshakePid::Ack {
            return Ok(response);
        }
        let actual_length = bytes_received + payload.len();
        let Some((pending_request, collected)) = self.pending_class_control_out.as_mut() else {
            return Err(DeviceError::UnexpectedPacketSequence);
        };
        if *pending_request != request {
            return Err(DeviceError::UnexpectedPacketSequence);
        }
        collected.extend_from_slice(payload);
        if actual_length == expected_length {
            self.queue_control_status_in(Some(ControlStatusAction::ClassControlOut(request)))?;
        } else {
            self.control_transfer = ControlTransferState::DataOut {
                bytes_received: actual_length,
            };
        }
        Ok(response)
    }

    fn handle_host_handshake(&mut self, handshake: HandshakePid) -> Result<(), DeviceError> {
        let number = self
            .pending_in
            .take()
            .ok_or(DeviceError::UnexpectedPacketSequence)?;
        self.endpoint_mut(number, EndpointDirection::In)
            .ok_or(DeviceError::EndpointNotConfigured {
                endpoint: number,
                direction: EndpointDirection::In,
            })?
            .acknowledge_in_packet(handshake)?;
        if number == CONTROL_ENDPOINT {
            self.finish_control_in_acknowledgement()?;
        }
        Ok(())
    }

    fn reset_control_endpoints(&mut self) {
        for configured in &mut self.endpoints {
            if configured.number == CONTROL_ENDPOINT {
                configured.endpoint.reset_control_transfer();
            }
        }
        self.control_transfer = ControlTransferState::Idle;
        self.pending_in = None;
        self.pending_class_control_out = None;
    }

    fn is_self_powered(&self) -> bool {
        self.configuration != 0
            && self
                .configuration_descriptors
                .iter()
                .find(|descriptor| descriptor.get(5) == Some(&self.configuration))
                .is_some_and(|descriptor| descriptor[7] & 0x40 != 0)
    }

    fn active_configuration_supports_remote_wakeup(&self) -> bool {
        self.configuration_descriptors
            .iter()
            .find(|descriptor| descriptor.get(5) == Some(&self.configuration))
            .is_some_and(|descriptor| descriptor[7] & 0x20 != 0)
    }

    fn active_configuration_interfaces(&self) -> Option<&[UsbInterfaceDescriptor]> {
        let descriptor_index = self
            .configuration_descriptors
            .iter()
            .position(|descriptor| descriptor.get(5) == Some(&self.configuration))?;
        self.configuration_interfaces
            .get(descriptor_index)
            .map(Vec::as_slice)
    }

    fn active_endpoint_transfer_type(
        &self,
        number: Endpoint,
        direction: EndpointDirection,
    ) -> Option<EndpointTransferType> {
        let interfaces = self.active_configuration_interfaces()?;
        active_endpoint_descriptor(interfaces, &self.interface_alternates, number, direction)
            .map(UsbEndpointDescriptor::transfer_type)
    }

    fn endpoint_is_active(&self, number: Endpoint, direction: EndpointDirection) -> bool {
        if number == CONTROL_ENDPOINT || self.device_descriptor.is_none() {
            return true;
        }
        self.active_endpoint_transfer_type(number, direction)
            .is_some()
    }

    fn reset_non_control_endpoint_state(&mut self) {
        for configured in &mut self.endpoints {
            if configured.number != CONTROL_ENDPOINT {
                configured.endpoint.reset_bus_state();
            }
        }
        for configured in &mut self.descriptor_endpoint_status {
            configured.halted = false;
        }
    }

    fn reset_interface_endpoint_state(&mut self, interface_number: u8, next_setting: u8) {
        let current_setting = self
            .interface_alternates
            .iter()
            .find(|(number, _)| *number == interface_number)
            .map(|(_, alternate_setting)| *alternate_setting);
        let Some(interfaces) = self.active_configuration_interfaces() else {
            return;
        };
        let affected_endpoints: Vec<(Endpoint, EndpointDirection)> = interfaces
            .iter()
            .filter(|interface| {
                interface.number == interface_number
                    && (Some(interface.alternate_setting) == current_setting
                        || interface.alternate_setting == next_setting)
            })
            .flat_map(|interface| {
                interface
                    .endpoints
                    .iter()
                    .map(|endpoint| (endpoint.endpoint, endpoint.direction))
            })
            .collect();
        for configured in &mut self.endpoints {
            if affected_endpoints.contains(&(configured.number, configured.endpoint.direction)) {
                configured.endpoint.reset_bus_state();
            }
        }
        for configured in &mut self.descriptor_endpoint_status {
            if affected_endpoints.contains(&(configured.number, configured.direction)) {
                configured.halted = false;
            }
        }
    }

    fn start_control_request(&mut self, request: SetupPacket) -> Result<(), DeviceError> {
        match (request.request_type(), request.request()) {
            (REQUEST_TYPE_STANDARD_DEVICE_IN, REQUEST_GET_DESCRIPTOR) => {
                let value = request.value().to_le_bytes();
                let descriptor = match (value[1], value[0], request.index()) {
                    (DESCRIPTOR_DEVICE, 0, 0) => self.device_descriptor.map(|bytes| bytes.to_vec()),
                    (DESCRIPTOR_CONFIGURATION, index, 0) => self
                        .configuration_descriptors
                        .get(usize::from(index))
                        .cloned(),
                    (DESCRIPTOR_STRING, index, language_id) => {
                        self.string_descriptor(index, language_id)
                    }
                    _ => None,
                };
                if let Some(bytes) = descriptor {
                    self.queue_control_in(&bytes, usize::from(request.length()))
                } else {
                    self.stall_control_endpoints();
                    Ok(())
                }
            }
            (REQUEST_TYPE_STANDARD_DEVICE_OUT, REQUEST_SET_ADDRESS) => {
                if request.index() != 0 || request.length() != 0 || request.value() > 127 {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                let address = Address(request.value().to_le_bytes()[0]);
                self.queue_control_status_in(Some(ControlStatusAction::SetAddress(address)))
            }
            (REQUEST_TYPE_STANDARD_DEVICE_IN, REQUEST_GET_STATUS) => {
                if request.value() != 0 || request.index() != 0 || request.length() != 2 {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                let status =
                    u8::from(self.is_self_powered()) | (u8::from(self.remote_wakeup_enabled) << 1);
                self.queue_control_in(&[status, 0], usize::from(request.length()))
            }
            (REQUEST_TYPE_STANDARD_INTERFACE_IN, REQUEST_GET_STATUS) => {
                let Ok(interface_number) = u8::try_from(request.index()) else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                if request.value() != 0
                    || request.length() != 2
                    || !self
                        .interface_alternates
                        .iter()
                        .any(|(number, _)| *number == interface_number)
                {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                self.queue_control_in(&[0, 0], usize::from(request.length()))
            }
            (REQUEST_TYPE_STANDARD_DEVICE_OUT, REQUEST_CLEAR_FEATURE | REQUEST_SET_FEATURE)
                if request.value() == FEATURE_DEVICE_REMOTE_WAKEUP =>
            {
                if request.index() != 0
                    || request.length() != 0
                    || self.configuration == 0
                    || !self.active_configuration_supports_remote_wakeup()
                {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                self.queue_control_status_in(Some(ControlStatusAction::SetRemoteWakeup(
                    request.request() == REQUEST_SET_FEATURE,
                )))
            }
            (REQUEST_TYPE_STANDARD_ENDPOINT_IN, REQUEST_GET_STATUS) => {
                let Some((endpoint, direction)) = endpoint_address(request.index()) else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                if request.value() != 0 || request.length() != 2 {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                let halted = if endpoint == CONTROL_ENDPOINT
                    || self.active_endpoint_transfer_type(endpoint, direction)
                        == Some(EndpointTransferType::Isochronous)
                {
                    false
                } else if !self.endpoint_is_active(endpoint, direction) {
                    self.stall_control_endpoints();
                    return Ok(());
                } else if let Some(configured) = self.endpoint_halted(endpoint, direction) {
                    configured
                } else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                self.queue_control_in(&[u8::from(halted), 0], usize::from(request.length()))
            }
            (REQUEST_TYPE_STANDARD_ENDPOINT_OUT, REQUEST_CLEAR_FEATURE | REQUEST_SET_FEATURE) => {
                let Some((endpoint, direction)) = endpoint_address(request.index()) else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                if request.value() != FEATURE_ENDPOINT_HALT || request.length() != 0 {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                if endpoint == CONTROL_ENDPOINT
                    || !self.endpoint_is_active(endpoint, direction)
                    || self.endpoint_halted(endpoint, direction).is_none()
                    || self.active_endpoint_transfer_type(endpoint, direction)
                        == Some(EndpointTransferType::Isochronous)
                {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                let action = if request.request() == REQUEST_SET_FEATURE {
                    ControlStatusAction::SetEndpointHalt {
                        endpoint,
                        direction,
                    }
                } else {
                    ControlStatusAction::ClearEndpointHalt {
                        endpoint,
                        direction,
                    }
                };
                self.queue_control_status_in(Some(action))
            }
            (REQUEST_TYPE_STANDARD_DEVICE_IN, REQUEST_GET_CONFIGURATION)
                if request.value() == 0 && request.index() == 0 =>
            {
                self.queue_control_in(&[self.configuration], usize::from(request.length()))
            }
            (REQUEST_TYPE_STANDARD_DEVICE_OUT, REQUEST_SET_CONFIGURATION)
                if request.index() == 0 && request.length() == 0 =>
            {
                let value = request.value().to_le_bytes();
                let configuration_exists = self
                    .configuration_descriptors
                    .iter()
                    .any(|descriptor| descriptor.get(5) == Some(&value[0]));
                if value[1] != 0 || (value[0] != 0 && !configuration_exists) {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                self.queue_control_status_in(Some(ControlStatusAction::SetConfiguration(value[0])))
            }
            (REQUEST_TYPE_STANDARD_INTERFACE_IN, REQUEST_GET_INTERFACE) => {
                let Ok(interface_number) = u8::try_from(request.index()) else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                let Some(alternate_setting) = self
                    .interface_alternates
                    .iter()
                    .find(|(number, _)| *number == interface_number)
                    .map(|(_, alternate_setting)| *alternate_setting)
                else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                if request.value() != 0 || request.length() != 1 {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                self.queue_control_in(&[alternate_setting], usize::from(request.length()))
            }
            (REQUEST_TYPE_STANDARD_INTERFACE_OUT, REQUEST_SET_INTERFACE) => {
                let Ok(interface_number) = u8::try_from(request.index()) else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                let Ok(alternate_setting) = u8::try_from(request.value()) else {
                    self.stall_control_endpoints();
                    return Ok(());
                };
                let alternate_setting_exists =
                    self.active_configuration_interfaces()
                        .is_some_and(|interfaces| {
                            interfaces.iter().any(|interface| {
                                interface.number == interface_number
                                    && interface.alternate_setting == alternate_setting
                            })
                        });
                if request.length() != 0 || !alternate_setting_exists {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                self.queue_control_status_in(Some(ControlStatusAction::SetInterface {
                    interface_number,
                    alternate_setting,
                }))
            }
            _ if is_class_or_vendor_control_in(request) => {
                let response = self
                    .class_control_in
                    .iter()
                    .find(|configured| configured.request == request)
                    .map(|configured| configured.response.clone());
                if let Some(response) = response {
                    self.queue_control_in(&response, usize::from(request.length()))
                } else {
                    self.stall_control_endpoints();
                    Ok(())
                }
            }
            _ if is_class_or_vendor_control_out(request) => {
                if !self
                    .class_control_out
                    .iter()
                    .any(|configured| configured.request == request)
                {
                    self.stall_control_endpoints();
                    return Ok(());
                }
                self.pending_class_control_out =
                    Some((request, Vec::with_capacity(usize::from(request.length()))));
                if request.length() == 0 {
                    self.queue_control_status_in(Some(ControlStatusAction::ClassControlOut(
                        request,
                    )))
                } else {
                    self.control_transfer = ControlTransferState::DataOut { bytes_received: 0 };
                    Ok(())
                }
            }
            _ => {
                self.stall_control_endpoints();
                Ok(())
            }
        }
    }

    fn queue_control_in(
        &mut self,
        payload: &[u8],
        requested_length: usize,
    ) -> Result<(), DeviceError> {
        let response: Vec<u8> = payload.iter().take(requested_length).copied().collect();
        let response_length = response.len();
        let mut packets_remaining = 0;
        {
            let endpoint = self
                .endpoint_mut(CONTROL_ENDPOINT, EndpointDirection::In)
                .ok_or(DeviceError::EndpointNotConfigured {
                    endpoint: CONTROL_ENDPOINT,
                    direction: EndpointDirection::In,
                })?;
            let maximum_packet_size = endpoint.maximum_packet_size();
            for bytes in response.chunks(maximum_packet_size) {
                endpoint.queue_in_payload(bytes.to_vec())?;
                packets_remaining += 1;
            }
            if response_length < requested_length && response_length % maximum_packet_size == 0 {
                endpoint.queue_in_payload(Vec::new())?;
                packets_remaining += 1;
            }
        }
        if packets_remaining == 0 {
            self.queue_control_status_in(None)
        } else {
            self.control_transfer = ControlTransferState::DataIn { packets_remaining };
            Ok(())
        }
    }

    fn queue_control_status_in(
        &mut self,
        action: Option<ControlStatusAction>,
    ) -> Result<(), DeviceError> {
        self.endpoint_mut(CONTROL_ENDPOINT, EndpointDirection::In)
            .ok_or(DeviceError::EndpointNotConfigured {
                endpoint: CONTROL_ENDPOINT,
                direction: EndpointDirection::In,
            })?
            .queue_in_payload(Vec::new())?;
        self.control_transfer = ControlTransferState::StatusIn(action);
        Ok(())
    }

    fn stall_control_endpoints(&mut self) {
        for configured in &mut self.endpoints {
            if configured.number == CONTROL_ENDPOINT {
                configured.endpoint.set_halted(true);
            }
        }
        self.pending_class_control_out = None;
        self.control_transfer = ControlTransferState::Idle;
    }

    fn finish_control_in_acknowledgement(&mut self) -> Result<(), DeviceError> {
        match self.control_transfer {
            ControlTransferState::DataIn { packets_remaining } if packets_remaining > 1 => {
                self.control_transfer = ControlTransferState::DataIn {
                    packets_remaining: packets_remaining - 1,
                };
            }
            ControlTransferState::DataIn { .. } => {
                self.control_transfer = ControlTransferState::StatusOut;
            }
            ControlTransferState::StatusIn(action) => {
                match action {
                    Some(ControlStatusAction::SetAddress(address)) => self.assign_address(address),
                    Some(ControlStatusAction::SetConfiguration(configuration)) => {
                        self.configuration = configuration;
                        self.remote_wakeup_enabled = false;
                        let default_alternates =
                            self.active_configuration_interfaces().map(|interfaces| {
                                interfaces
                                    .iter()
                                    .filter(|interface| interface.alternate_setting == 0)
                                    .map(|interface| {
                                        (interface.number, interface.alternate_setting)
                                    })
                                    .collect::<Vec<_>>()
                            });
                        self.interface_alternates.clear();
                        if let Some(default_alternates) = default_alternates {
                            self.interface_alternates.extend(default_alternates);
                        }
                        self.reset_non_control_endpoint_state();
                    }
                    Some(ControlStatusAction::SetInterface {
                        interface_number,
                        alternate_setting,
                    }) => {
                        self.reset_interface_endpoint_state(interface_number, alternate_setting);
                        if let Some((_, current_setting)) = self
                            .interface_alternates
                            .iter_mut()
                            .find(|(number, _)| *number == interface_number)
                        {
                            *current_setting = alternate_setting;
                        } else {
                            self.interface_alternates
                                .push((interface_number, alternate_setting));
                        }
                    }
                    Some(ControlStatusAction::SetEndpointHalt {
                        endpoint,
                        direction,
                    }) => self.set_endpoint_halted(endpoint, direction, true)?,
                    Some(ControlStatusAction::ClearEndpointHalt {
                        endpoint,
                        direction,
                    }) => self.clear_endpoint_halt(endpoint, direction)?,
                    Some(ControlStatusAction::ClassControlOut(request)) => {
                        let Some((pending_request, payload)) =
                            self.pending_class_control_out.take()
                        else {
                            return Err(DeviceError::UnexpectedPacketSequence);
                        };
                        if pending_request != request {
                            return Err(DeviceError::UnexpectedPacketSequence);
                        }
                        let Some(configured) = self
                            .class_control_out
                            .iter_mut()
                            .find(|configured| configured.request == request)
                        else {
                            return Err(DeviceError::UnexpectedPacketSequence);
                        };
                        configured.received.push(payload);
                    }
                    Some(ControlStatusAction::SetRemoteWakeup(enabled)) => {
                        self.remote_wakeup_enabled = enabled;
                    }
                    None => {}
                }
                self.control_transfer = ControlTransferState::Idle;
            }
            ControlTransferState::DataOut { .. }
            | ControlTransferState::Idle
            | ControlTransferState::StatusOut => {}
        }
        Ok(())
    }

    fn string_descriptor(&self, index: u8, language_id: u16) -> Option<Vec<u8>> {
        let configured = self.string_descriptors.as_ref()?;
        if index == 0 {
            if language_id != 0 {
                return None;
            }
            let length = STRING_DESCRIPTOR_HEADER_LENGTH + configured.len() * 2;
            let mut descriptor = Vec::with_capacity(length);
            descriptor.extend([u8::try_from(length).ok()?, DESCRIPTOR_STRING]);
            for language_set in configured {
                descriptor.extend_from_slice(&language_set.language_id.to_le_bytes());
            }
            return Some(descriptor);
        }
        configured
            .iter()
            .find(|language_set| language_set.language_id == language_id)?
            .descriptors
            .get(usize::from(index - 1))
            .cloned()
    }

    fn endpoint(
        &self,
        number: Endpoint,
        direction: EndpointDirection,
    ) -> Option<&FullSpeedEndpoint> {
        self.endpoints
            .iter()
            .find(|configured| {
                configured.number == number && configured.endpoint.direction == direction
            })
            .map(|configured| &configured.endpoint)
    }

    fn endpoint_mut(
        &mut self,
        number: Endpoint,
        direction: EndpointDirection,
    ) -> Option<&mut FullSpeedEndpoint> {
        self.endpoints
            .iter_mut()
            .find(|configured| {
                configured.number == number && configured.endpoint.direction == direction
            })
            .map(|configured| &mut configured.endpoint)
    }

    fn endpoint_status_mut(
        &mut self,
        number: Endpoint,
        direction: EndpointDirection,
    ) -> Option<&mut ConfiguredEndpointStatus> {
        self.descriptor_endpoint_status
            .iter_mut()
            .find(|configured| configured.number == number && configured.direction == direction)
    }

    fn endpoint_halted(&self, number: Endpoint, direction: EndpointDirection) -> Option<bool> {
        self.endpoint(number, direction)
            .map(|endpoint| endpoint.halted)
            .or_else(|| {
                self.descriptor_endpoint_status
                    .iter()
                    .find(|configured| {
                        configured.number == number && configured.direction == direction
                    })
                    .map(|configured| configured.halted)
            })
    }

    fn clear_endpoint_halt(
        &mut self,
        number: Endpoint,
        direction: EndpointDirection,
    ) -> Result<(), DeviceError> {
        if let Some(endpoint) = self.endpoint_mut(number, direction) {
            endpoint.clear_halt();
        } else if let Some(status) = self.endpoint_status_mut(number, direction) {
            status.halted = false;
        } else {
            return Err(DeviceError::EndpointNotConfigured {
                endpoint: number,
                direction,
            });
        }
        Ok(())
    }
}

/// Exchanges one decoded host packet with a packet-level USB device and returns its response.
pub trait UsbPacketBus {
    /// Reports failures from the packet transport or device model.
    type Error: std::error::Error + 'static;

    /// Supplies the absolute High-Speed microframe before a periodic transaction.
    ///
    /// High-Speed device models publish valid isochronous OUT bursts only when this advances to
    /// a newer ordinal. Callers must also supply that boundary when no periodic transfer is due;
    /// otherwise the last microframe's received payloads remain staged.
    /// Packet transports that do not need timing context can keep the default implementation.
    fn set_high_speed_microframe(&mut self, _ordinal: u64) {}

    /// Sends one host packet; `None` means the device did not respond.
    ///
    /// # Errors
    /// Returns a transport or device-model error if the exchange fails.
    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error>;

    /// Asserts a bus reset and restores the device's packet-level state.
    ///
    /// Implementations provide the physical reset signal or reset their device model. Reset timing
    /// is outside this packet interface.
    ///
    /// # Errors
    /// Returns a transport error if the reset cannot be issued.
    fn bus_reset(&mut self) -> Result<(), Self::Error>;
}

pub use UsbPacketBus as FullSpeedPacketBus;

impl UsbPacketBus for FullSpeedDevice {
    type Error = DeviceError;

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.handle_packet(packet)
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        FullSpeedDevice::bus_reset(self);
        Ok(())
    }
}

const fn token_packet(pid: TokenPid, address: Address, endpoint: Endpoint) -> UsbPacket {
    UsbPacket {
        kind: PacketKind::Token {
            pid,
            address,
            endpoint,
        },
    }
}

/// Reports the outcome of one packet-level full-speed host transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostTransactionResponse {
    /// The device acknowledged an OUT or SETUP data packet.
    Acknowledged,
    /// The host accepted a new IN data packet and acknowledged it.
    Data(Vec<u8>),
    /// The host acknowledged an IN retry but suppressed its duplicate payload.
    DuplicateData,
    /// The host sent an isochronous OUT packet; USB defines no handshake response.
    IsochronousOut,
    /// The host accepted an isochronous IN packet without sending an ACK.
    IsochronousData(Vec<u8>),
    /// The device returned NAK for an IN token.
    Nak,
    /// The device returned STALL.
    Stall,
    /// The device did not respond to the addressed token.
    NoResponse,
    /// The device produced a packet not valid for this full-speed transaction stage.
    Unexpected(UsbPacket),
}

/// Reports an unexpected response or transport failure while sending a start-of-frame packet.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StartOfFrameError<E: std::error::Error + 'static> {
    /// A device responded to a broadcast SOF packet.
    #[error("USB device responded to SOF with {0:?}")]
    UnexpectedResponse(UsbPacket),
    /// The packet transport failed.
    #[error(transparent)]
    Bus(#[from] E),
}

/// Reports a frame value that does not identify the most recently emitted SOF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PeriodicFrameError {
    /// The supplied frame differs from the most recently emitted SOF, or no SOF has been emitted.
    #[error(
        "USB periodic transfer frame {supplied:?} is not the most recent SOF frame {current:?}"
    )]
    NotMostRecent {
        /// The frame supplied to the periodic transfer method.
        supplied: FrameNumber,
        /// The most recently emitted SOF frame, if one exists.
        current: Option<FrameNumber>,
    },
}

/// Reports an invalid endpoint, SOF frame or transport failure while scheduling an interrupt transfer.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InterruptTransferError<E: std::error::Error + 'static> {
    /// The endpoint is not active in the selected configuration and alternate setting.
    #[error("USB endpoint {endpoint:?} {direction:?} is not active")]
    EndpointNotActive {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// The endpoint is active but is not an interrupt endpoint.
    #[error("USB endpoint {endpoint:?} {direction:?} is not an interrupt endpoint")]
    NotInterruptEndpoint {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// An OUT payload exceeds the endpoint's advertised maximum packet size.
    #[error("USB interrupt OUT payload length {length} exceeds endpoint maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The supplied frame is not the most recently emitted SOF frame.
    #[error(transparent)]
    Frame(PeriodicFrameError),
    /// The packet transport failed.
    #[error(transparent)]
    Bus(#[from] E),
}

/// Reports a failed full-speed bulk transfer.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BulkTransferError<E: std::error::Error + 'static> {
    /// The endpoint is not active in the selected configuration and alternate setting.
    #[error("USB endpoint {endpoint:?} {direction:?} is not active")]
    EndpointNotActive {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// The active endpoint is not a bulk endpoint.
    #[error("USB endpoint {endpoint:?} {direction:?} is not a bulk endpoint")]
    NotBulkEndpoint {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// An IN data packet is larger than the endpoint's advertised maximum packet size.
    #[error("USB bulk IN packet length {length} exceeds endpoint maximum {maximum}")]
    PacketTooLarge { length: usize, maximum: usize },
    /// An IN packet would exceed the transfer's caller-supplied maximum length.
    #[error("USB bulk IN transfer expected at most {expected} bytes but received {actual}")]
    ResponseTooLong { expected: usize, actual: usize },
    /// A packet did not receive the expected bulk handshake or data response.
    #[error("USB bulk transfer received an unexpected response: {0:?}")]
    UnexpectedResponse(HostTransactionResponse),
    /// The packet transport failed.
    #[error(transparent)]
    Bus(#[from] E),
}

/// Reports an invalid endpoint, SOF frame or transport failure while scheduling an isochronous transfer.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IsochronousTransferError<E: std::error::Error + 'static> {
    /// The endpoint is not active in the selected configuration and alternate setting.
    #[error("USB endpoint {endpoint:?} {direction:?} is not active")]
    EndpointNotActive {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// The endpoint is active but is not an isochronous endpoint.
    #[error("USB endpoint {endpoint:?} {direction:?} is not an isochronous endpoint")]
    NotIsochronousEndpoint {
        endpoint: Endpoint,
        direction: EndpointDirection,
    },
    /// An OUT payload exceeds the endpoint's advertised maximum packet size.
    #[error("USB isochronous OUT payload length {length} exceeds endpoint maximum {maximum}")]
    PayloadTooLarge { length: usize, maximum: usize },
    /// The supplied frame is not the most recently emitted SOF frame.
    #[error(transparent)]
    Frame(PeriodicFrameError),
    /// The packet transport failed.
    #[error(transparent)]
    Bus(#[from] E),
}

/// Reports a failed full-speed class/vendor control request.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ControlRequestError<E: std::error::Error + 'static> {
    /// The setup request's type or direction is not supported by the selected control method.
    #[error("USB control request has an unsupported type or direction")]
    InvalidRequest,
    /// The control endpoint maximum packet size is not valid for full-speed USB.
    #[error("USB full-speed control endpoint maximum packet size {0} is invalid")]
    InvalidMaximumPacketSize(usize),
    /// The device did not return the response expected for a control-transfer stage.
    #[error("USB control request received an unexpected response: {0:?}")]
    UnexpectedResponse(HostTransactionResponse),
    /// An OUT payload length did not match `wLength`.
    #[error("USB control request expected {requested} OUT bytes but received {actual}")]
    PayloadLengthMismatch { requested: usize, actual: usize },
    /// A received data stage exceeded the requested length or endpoint packet size.
    #[error("USB control request expected at most {expected} bytes but received {actual}")]
    ResponseTooLong { expected: usize, actual: usize },
    /// A packet transport exchange failed.
    #[error(transparent)]
    Bus(#[from] E),
}

/// Reports a failed full-speed standard control request.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StandardRequestError<E: std::error::Error + 'static> {
    /// The device did not return the response expected for a standard request stage.
    #[error("USB standard request received an unexpected response: {0:?}")]
    UnexpectedResponse(HostTransactionResponse),
    /// A standard-request data or status packet had the wrong length.
    #[error("USB standard request expected {expected} bytes but received {actual}")]
    ResponseLengthMismatch { expected: usize, actual: usize },
    /// A packet transport exchange failed.
    #[error(transparent)]
    Bus(#[from] E),
}

/// Reports a failed full-speed enumeration or descriptor exchange.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EnumerationError<E: std::error::Error + 'static> {
    /// The requested address must be nonzero.
    #[error("USB enumeration requires a nonzero assigned address")]
    AssignedAddressIsZero,
    /// The host received no response, NAK, STALL or an unexpected packet during enumeration.
    #[error("USB enumeration received an unexpected response: {0:?}")]
    UnexpectedResponse(HostTransactionResponse),
    /// The device descriptor has the wrong type, length or configuration count.
    #[error("USB device descriptor is invalid")]
    InvalidDeviceDescriptor,
    /// A configuration descriptor is malformed or has a repeated configuration value.
    #[error("USB configuration descriptor at index {0} is invalid")]
    InvalidConfigurationDescriptor(u8),
    /// The requested string descriptor index and language ID combination is invalid.
    #[error("USB string descriptor request has an invalid index or language ID")]
    InvalidStringDescriptorRequest,
    /// A returned string descriptor has an invalid type, length, or language-ID list.
    #[error("USB string descriptor is invalid")]
    InvalidStringDescriptor,
    /// A descriptor transfer ended early or returned more bytes than requested.
    #[error("USB descriptor length mismatch: expected {expected} bytes, received {actual}")]
    DescriptorLengthMismatch { expected: usize, actual: usize },
    /// A packet transport exchange failed.
    #[error(transparent)]
    Bus(#[from] E),
}

/// Holds the descriptors and assigned address discovered during enumeration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumeratedDevice {
    address: Address,
    device_descriptor: Vec<u8>,
    configuration_descriptors: Vec<Vec<u8>>,
    configuration_interfaces: Vec<Vec<UsbInterfaceDescriptor>>,
}

impl EnumeratedDevice {
    /// Returns the address assigned by the host.
    pub const fn address(&self) -> Address {
        self.address
    }

    /// Returns the device descriptor read during enumeration.
    pub fn device_descriptor(&self) -> &[u8] {
        &self.device_descriptor
    }

    /// Returns the first configuration descriptor read during enumeration.
    pub fn configuration_descriptor(&self) -> &[u8] {
        self.configuration_descriptors
            .first()
            .map_or(&[], Vec::as_slice)
    }

    /// Returns all configuration descriptors in descriptor-index order.
    pub fn configuration_descriptors(&self) -> &[Vec<u8>] {
        &self.configuration_descriptors
    }

    /// Returns the parsed interfaces for a configuration descriptor index.
    ///
    /// The index uses the same order as [`Self::configuration_descriptors`].
    pub fn interfaces(&self, configuration_index: usize) -> Option<&[UsbInterfaceDescriptor]> {
        self.configuration_interfaces
            .get(configuration_index)
            .map(Vec::as_slice)
    }
}

#[derive(Clone, Copy)]
struct HostEndpointToggles {
    next_out: DataToggle,
    expected_in: DataToggle,
}

impl Default for HostEndpointToggles {
    fn default() -> Self {
        Self {
            next_out: DataToggle::Zero,
            expected_in: DataToggle::Zero,
        }
    }
}

struct HostDeviceState {
    configurations: HashMap<u8, Vec<UsbInterfaceDescriptor>>,
    selected_configuration: u8,
    interface_alternates: Vec<(u8, u8)>,
}

impl HostDeviceState {
    fn new(
        configurations: HashMap<u8, Vec<UsbInterfaceDescriptor>>,
        selected_configuration: u8,
    ) -> Self {
        let interface_alternates = configurations
            .get(&selected_configuration)
            .map_or_else(Vec::new, |interfaces| {
                default_interface_alternates(interfaces)
            });
        Self {
            configurations,
            selected_configuration,
            interface_alternates,
        }
    }

    fn active_interfaces(&self) -> Option<&[UsbInterfaceDescriptor]> {
        self.configurations
            .get(&self.selected_configuration)
            .map(Vec::as_slice)
    }

    fn endpoint_descriptor(
        &self,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Option<&UsbEndpointDescriptor> {
        active_endpoint_descriptor(
            self.active_interfaces()?,
            &self.interface_alternates,
            endpoint,
            direction,
        )
    }

    fn select_configuration(&mut self, configuration: u8) {
        self.selected_configuration = configuration;
        self.interface_alternates = self
            .configurations
            .get(&configuration)
            .map_or_else(Vec::new, |interfaces| {
                default_interface_alternates(interfaces)
            });
    }

    fn select_interface(&mut self, interface_number: u8, alternate_setting: u8) {
        if let Some((_, current_setting)) = self
            .interface_alternates
            .iter_mut()
            .find(|(number, _)| *number == interface_number)
        {
            *current_setting = alternate_setting;
        } else {
            self.interface_alternates
                .push((interface_number, alternate_setting));
        }
    }
}

fn default_interface_alternates(interfaces: &[UsbInterfaceDescriptor]) -> Vec<(u8, u8)> {
    interfaces
        .iter()
        .filter(|interface| interface.alternate_setting == 0)
        .map(|interface| (interface.number, interface.alternate_setting))
        .collect()
}

/// Runs packet-level full-speed host transactions over a [`FullSpeedPacketBus`].
///
/// It maintains DATA toggles, ACKs non-isochronous IN packets, suppresses duplicates, supports bounded
/// non-isochronous retries after no response, parses configuration interface and endpoint descriptors,
/// selects the first configuration, emits sequential SOF frame numbers, and schedules interrupt and
/// isochronous endpoint transfers from their descriptor intervals. It resets protocol state on bus
/// reset. It does not model electrical reset timing, SOF cadence or class-specific behavior.
#[derive(Default)]
pub struct FullSpeedHost {
    toggles: HashMap<(Address, Endpoint), HostEndpointToggles>,
    devices: HashMap<Address, HostDeviceState>,
    next_frame: u16,
    last_periodic_transfer: HashMap<(Address, Endpoint, EndpointDirection), u64>,
    next_frame_index: u64,
    last_emitted_frame: Option<(FrameNumber, u64)>,
}

impl FullSpeedHost {
    /// Creates a host with DATA0 as the initial toggle for every endpoint.
    pub fn new() -> Self {
        Self::default()
    }

    fn reset_non_control_toggles(&mut self, address: Address) {
        self.toggles.retain(|(device_address, endpoint), _| {
            *device_address != address || *endpoint == CONTROL_ENDPOINT
        });
    }

    fn endpoint_descriptor(
        &self,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Option<&UsbEndpointDescriptor> {
        self.devices
            .get(&address)?
            .endpoint_descriptor(endpoint, direction)
    }

    fn endpoint_transfer_type(
        &self,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Option<EndpointTransferType> {
        self.endpoint_descriptor(address, endpoint, direction)
            .map(UsbEndpointDescriptor::transfer_type)
    }

    fn frame_index(&self, frame: FrameNumber) -> u64 {
        match self.last_emitted_frame {
            Some((last_frame, index)) if last_frame == frame => index,
            _ => u64::from(frame.get()),
        }
    }

    fn validate_periodic_frame(&self, frame: FrameNumber) -> Result<(), PeriodicFrameError> {
        let current = self.last_emitted_frame.map(|(last_frame, _)| last_frame);
        if current == Some(frame) {
            Ok(())
        } else {
            Err(PeriodicFrameError::NotMostRecent {
                supplied: frame,
                current,
            })
        }
    }

    fn periodic_transfer_is_due(
        &self,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
        frame: FrameNumber,
        interval_frames: u16,
    ) -> bool {
        let key = (address, endpoint, direction);
        let current_frame = self.frame_index(frame);
        match self.last_periodic_transfer.get(&key) {
            None => true,
            Some(previous_frame) => {
                current_frame.saturating_sub(*previous_frame) >= u64::from(interval_frames)
            }
        }
    }

    fn interface_endpoints_to_reset(
        &self,
        address: Address,
        interface_number: u8,
        next_setting: u8,
    ) -> Option<Vec<(Endpoint, EndpointDirection)>> {
        let state = self.devices.get(&address)?;
        let interfaces = state.active_interfaces()?;
        let current_setting = state
            .interface_alternates
            .iter()
            .find(|(number, _)| *number == interface_number)
            .map(|(_, setting)| *setting);
        Some(
            interfaces
                .iter()
                .filter(|interface| {
                    interface.number == interface_number
                        && (Some(interface.alternate_setting) == current_setting
                            || interface.alternate_setting == next_setting)
                })
                .flat_map(|interface| {
                    interface
                        .endpoints
                        .iter()
                        .map(|endpoint| (endpoint.endpoint, endpoint.direction))
                })
                .collect(),
        )
    }

    fn reset_periodic_transfers(&mut self, address: Address) {
        self.last_periodic_transfer
            .retain(|(candidate_address, _, _), _| *candidate_address != address);
    }

    fn reset_endpoint_periodic_transfers(
        &mut self,
        address: Address,
        endpoints: &[(Endpoint, EndpointDirection)],
    ) {
        self.last_periodic_transfer
            .retain(|(candidate_address, endpoint, direction), _| {
                *candidate_address != address || !endpoints.contains(&(*endpoint, *direction))
            });
    }

    fn reset_endpoint_toggles(
        &mut self,
        address: Address,
        endpoints: &[(Endpoint, EndpointDirection)],
    ) {
        for (endpoint, direction) in endpoints {
            if let Some(toggles) = self.toggles.get_mut(&(address, *endpoint)) {
                match direction {
                    EndpointDirection::Out => toggles.next_out = DataToggle::Zero,
                    EndpointDirection::In => toggles.expected_in = DataToggle::Zero,
                }
            }
        }
    }

    fn reset_interface_toggles(
        &mut self,
        address: Address,
        interface_number: u8,
        next_setting: u8,
    ) {
        if let Some(endpoints) =
            self.interface_endpoints_to_reset(address, interface_number, next_setting)
        {
            self.reset_endpoint_toggles(address, &endpoints);
            self.reset_endpoint_periodic_transfers(address, &endpoints);
        } else {
            self.reset_non_control_toggles(address);
            self.reset_periodic_transfers(address);
        }
    }

    /// Sends the next SOF packet, advancing the eleven-bit frame number after a successful exchange.
    ///
    /// Frame numbers wrap from 2047 to 0. The caller controls when this method runs; it does not
    /// enforce the one-millisecond USB frame interval.
    ///
    /// # Errors
    /// Returns [`StartOfFrameError::UnexpectedResponse`] if a device responds to SOF, or
    /// [`StartOfFrameError::Bus`] if the packet transport fails. The frame number is unchanged on
    /// either error.
    pub fn send_start_of_frame<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
    ) -> Result<FrameNumber, StartOfFrameError<B::Error>> {
        let frame = FrameNumber(self.next_frame);
        let packet = UsbPacket {
            kind: PacketKind::Sof(frame),
        };
        if let Some(response) = bus.exchange(&packet)? {
            return Err(StartOfFrameError::UnexpectedResponse(response));
        }
        self.last_emitted_frame = Some((frame, self.next_frame_index));
        self.next_frame_index = self.next_frame_index.saturating_add(1);
        self.next_frame = if self.next_frame == FRAME_NUMBER_MAX {
            0
        } else {
            self.next_frame + 1
        };
        Ok(frame)
    }

    /// Polls an active interrupt IN endpoint if its descriptor interval is due.
    ///
    /// `frame` must be the most recently emitted frame number from [`Self::send_start_of_frame`].
    /// The first poll is immediately due; subsequent polls are due after the endpoint's advertised
    /// number of frames. Returns `None` without a bus transaction when the interval has not elapsed.
    ///
    /// # Errors
    /// Returns [`InterruptTransferError::EndpointNotActive`] if the endpoint is absent from the
    /// selected interface setting, [`InterruptTransferError::NotInterruptEndpoint`] for a different
    /// transfer type, [`InterruptTransferError::Frame`] if `frame` is not the latest emitted SOF, or
    /// [`InterruptTransferError::Bus`] if the packet transport fails.
    pub fn poll_interrupt_in<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        frame: FrameNumber,
    ) -> Result<Option<HostTransactionResponse>, InterruptTransferError<B::Error>> {
        let Some(descriptor) = self.endpoint_descriptor(address, endpoint, EndpointDirection::In)
        else {
            return Err(InterruptTransferError::EndpointNotActive {
                endpoint,
                direction: EndpointDirection::In,
            });
        };
        if descriptor.transfer_type() != EndpointTransferType::Interrupt {
            return Err(InterruptTransferError::NotInterruptEndpoint {
                endpoint,
                direction: EndpointDirection::In,
            });
        }
        self.validate_periodic_frame(frame)
            .map_err(InterruptTransferError::Frame)?;
        let interval_frames = u16::from(descriptor.interval());
        if !self.periodic_transfer_is_due(
            address,
            endpoint,
            EndpointDirection::In,
            frame,
            interval_frames,
        ) {
            return Ok(None);
        }
        let response = self.receive_in(bus, address, endpoint)?;
        let frame_index = self.frame_index(frame);
        self.last_periodic_transfer
            .insert((address, endpoint, EndpointDirection::In), frame_index);
        Ok(Some(response))
    }

    /// Sends an interrupt OUT payload if its descriptor interval is due.
    ///
    /// `frame` must be the most recently emitted frame number from [`Self::send_start_of_frame`].
    /// The first transfer is immediately due; subsequent transfers are due after the endpoint's
    /// advertised number of frames. Returns `None` without a bus transaction when not due.
    ///
    /// # Errors
    /// Returns [`InterruptTransferError::EndpointNotActive`] if the endpoint is absent from the
    /// selected interface setting, [`InterruptTransferError::NotInterruptEndpoint`] for a different
    /// transfer type, [`InterruptTransferError::PayloadTooLarge`] if the payload exceeds the
    /// advertised maximum, [`InterruptTransferError::Frame`] if `frame` is not the latest emitted
    /// SOF, or [`InterruptTransferError::Bus`] if the packet transport fails.
    pub fn send_interrupt_out<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        frame: FrameNumber,
        payload: Vec<u8>,
    ) -> Result<Option<HostTransactionResponse>, InterruptTransferError<B::Error>> {
        let Some(descriptor) = self.endpoint_descriptor(address, endpoint, EndpointDirection::Out)
        else {
            return Err(InterruptTransferError::EndpointNotActive {
                endpoint,
                direction: EndpointDirection::Out,
            });
        };
        if descriptor.transfer_type() != EndpointTransferType::Interrupt {
            return Err(InterruptTransferError::NotInterruptEndpoint {
                endpoint,
                direction: EndpointDirection::Out,
            });
        }
        let maximum_packet_size = usize::from(descriptor.maximum_packet_size());
        if payload.len() > maximum_packet_size {
            return Err(InterruptTransferError::PayloadTooLarge {
                length: payload.len(),
                maximum: maximum_packet_size,
            });
        }
        self.validate_periodic_frame(frame)
            .map_err(InterruptTransferError::Frame)?;
        let interval_frames = u16::from(descriptor.interval());
        if !self.periodic_transfer_is_due(
            address,
            endpoint,
            EndpointDirection::Out,
            frame,
            interval_frames,
        ) {
            return Ok(None);
        }
        let response = self.send_out(bus, address, endpoint, payload)?;
        let frame_index = self.frame_index(frame);
        self.last_periodic_transfer
            .insert((address, endpoint, EndpointDirection::Out), frame_index);
        Ok(Some(response))
    }

    /// Polls an active full-speed isochronous IN endpoint when its descriptor interval is due.
    ///
    /// `frame` must be the most recently emitted frame number from [`Self::send_start_of_frame`].
    /// The first poll is immediately due; subsequent polls use the isochronous interval
    /// `2^(bInterval - 1)` in frames. A missed response still consumes that scheduled interval.
    /// Returns `None` without a bus transaction when the interval has not elapsed.
    ///
    /// # Errors
    /// Returns [`IsochronousTransferError::EndpointNotActive`] if the endpoint is absent from the
    /// selected interface setting, [`IsochronousTransferError::NotIsochronousEndpoint`] for a
    /// different transfer type, [`IsochronousTransferError::Frame`] if `frame` is not the latest
    /// emitted SOF, or [`IsochronousTransferError::Bus`] if the packet transport fails.
    pub fn poll_isochronous_in<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        frame: FrameNumber,
    ) -> Result<Option<HostTransactionResponse>, IsochronousTransferError<B::Error>> {
        let Some(descriptor) = self.endpoint_descriptor(address, endpoint, EndpointDirection::In)
        else {
            return Err(IsochronousTransferError::EndpointNotActive {
                endpoint,
                direction: EndpointDirection::In,
            });
        };
        if descriptor.transfer_type() != EndpointTransferType::Isochronous {
            return Err(IsochronousTransferError::NotIsochronousEndpoint {
                endpoint,
                direction: EndpointDirection::In,
            });
        }
        self.validate_periodic_frame(frame)
            .map_err(IsochronousTransferError::Frame)?;
        let interval_frames = isochronous_interval_frames(descriptor.interval());
        if !self.periodic_transfer_is_due(
            address,
            endpoint,
            EndpointDirection::In,
            frame,
            interval_frames,
        ) {
            return Ok(None);
        }
        let response = self.receive_in(bus, address, endpoint)?;
        let frame_index = self.frame_index(frame);
        self.last_periodic_transfer
            .insert((address, endpoint, EndpointDirection::In), frame_index);
        Ok(Some(response))
    }

    /// Sends an isochronous OUT payload when its descriptor interval is due.
    ///
    /// `frame` must be the most recently emitted frame number from [`Self::send_start_of_frame`].
    /// The first transfer is immediately due; subsequent transfers use the isochronous interval
    /// `2^(bInterval - 1)` in frames. Returns `None` without a bus transaction when the interval
    /// has not elapsed. Isochronous OUT packets are sent once without a handshake or retry.
    ///
    /// # Errors
    /// Returns [`IsochronousTransferError::EndpointNotActive`] if the endpoint is absent from the
    /// selected interface setting, [`IsochronousTransferError::NotIsochronousEndpoint`] for a
    /// different transfer type, [`IsochronousTransferError::PayloadTooLarge`] if the payload exceeds
    /// the advertised maximum, [`IsochronousTransferError::Frame`] if `frame` is not the latest
    /// emitted SOF, or [`IsochronousTransferError::Bus`] if the packet transport fails.
    pub fn send_isochronous_out<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        frame: FrameNumber,
        payload: Vec<u8>,
    ) -> Result<Option<HostTransactionResponse>, IsochronousTransferError<B::Error>> {
        let Some(descriptor) = self.endpoint_descriptor(address, endpoint, EndpointDirection::Out)
        else {
            return Err(IsochronousTransferError::EndpointNotActive {
                endpoint,
                direction: EndpointDirection::Out,
            });
        };
        if descriptor.transfer_type() != EndpointTransferType::Isochronous {
            return Err(IsochronousTransferError::NotIsochronousEndpoint {
                endpoint,
                direction: EndpointDirection::Out,
            });
        }
        let maximum_packet_size = usize::from(descriptor.maximum_packet_size());
        if payload.len() > maximum_packet_size {
            return Err(IsochronousTransferError::PayloadTooLarge {
                length: payload.len(),
                maximum: maximum_packet_size,
            });
        }
        self.validate_periodic_frame(frame)
            .map_err(IsochronousTransferError::Frame)?;
        let interval_frames = isochronous_interval_frames(descriptor.interval());
        if !self.periodic_transfer_is_due(
            address,
            endpoint,
            EndpointDirection::Out,
            frame,
            interval_frames,
        ) {
            return Ok(None);
        }
        let response = self.send_out(bus, address, endpoint, payload)?;
        let frame_index = self.frame_index(frame);
        self.last_periodic_transfer
            .insert((address, endpoint, EndpointDirection::Out), frame_index);
        Ok(Some(response))
    }

    /// Issues a packet-level bus reset and clears host-side endpoint and frame scheduling state.
    ///
    /// The bus implementation is responsible for applying the device-side reset. Signal duration
    /// and electrical reset timing are not modeled here.
    ///
    /// # Errors
    /// Returns the packet-bus error if the reset cannot be issued.
    pub fn bus_reset<B: FullSpeedPacketBus>(&mut self, bus: &mut B) -> Result<(), B::Error> {
        bus.bus_reset()?;
        self.toggles.clear();
        self.devices.clear();
        self.last_periodic_transfer.clear();
        self.next_frame = 0;
        self.next_frame_index = 0;
        self.last_emitted_frame = None;
        Ok(())
    }

    /// Reads the device's two-byte status over endpoint zero.
    ///
    /// Bit 0 reports self-powered status for the active configuration and bit 1 reports whether
    /// remote wakeup is enabled.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if a control stage is not accepted,
    /// [`StandardRequestError::ResponseLengthMismatch`] if the data stage is not two bytes, or
    /// [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn get_device_status<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
    ) -> Result<u16, StandardRequestError<B::Error>> {
        self.read_standard_word(
            bus,
            address,
            SetupPacket::new(REQUEST_TYPE_STANDARD_DEVICE_IN, REQUEST_GET_STATUS, 0, 0, 2),
        )
    }

    /// Reads the device's selected configuration value over endpoint zero.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if a control stage is not accepted,
    /// [`StandardRequestError::ResponseLengthMismatch`] if the data stage is not one byte, or
    /// [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn get_configuration<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
    ) -> Result<u8, StandardRequestError<B::Error>> {
        let configuration = self.read_standard_byte(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_DEVICE_IN,
                REQUEST_GET_CONFIGURATION,
                0,
                0,
                1,
            ),
        )?;
        if self
            .devices
            .get(&address)
            .is_some_and(|state| state.selected_configuration != configuration)
        {
            self.reset_non_control_toggles(address);
            if let Some(state) = self.devices.get_mut(&address) {
                state.select_configuration(configuration);
            }
        }
        Ok(configuration)
    }

    /// Selects a configuration value, or zero to unconfigure the device.
    ///
    /// The device applies the change after acknowledging the status packet.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if a control stage is not accepted,
    /// [`StandardRequestError::ResponseLengthMismatch`] if the status packet is not empty, or
    /// [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn set_configuration<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        configuration: u8,
    ) -> Result<(), StandardRequestError<B::Error>> {
        self.send_standard_status_request(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_DEVICE_OUT,
                REQUEST_SET_CONFIGURATION,
                u16::from(configuration),
                0,
                0,
            ),
        )?;
        self.reset_non_control_toggles(address);
        self.reset_periodic_transfers(address);
        if let Some(state) = self.devices.get_mut(&address) {
            state.select_configuration(configuration);
        }
        Ok(())
    }

    /// Reads an interface's two-byte status over endpoint zero.
    ///
    /// The currently defined interface status bits are zero.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if a control stage is not accepted,
    /// [`StandardRequestError::ResponseLengthMismatch`] if the data stage is not two bytes, or
    /// [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn get_interface_status<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        interface_number: u8,
    ) -> Result<u16, StandardRequestError<B::Error>> {
        self.read_standard_word(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_INTERFACE_IN,
                REQUEST_GET_STATUS,
                0,
                u16::from(interface_number),
                2,
            ),
        )
    }

    /// Reads the two-byte status of an endpoint over endpoint zero.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if the endpoint is inactive or a control
    /// stage is not accepted, [`StandardRequestError::ResponseLengthMismatch`] if the data stage is
    /// not two bytes, or [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn get_endpoint_status<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Result<u16, StandardRequestError<B::Error>> {
        self.read_standard_word(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_ENDPOINT_IN,
                REQUEST_GET_STATUS,
                0,
                endpoint_request_index(endpoint, direction),
                2,
            ),
        )
    }

    /// Sets an endpoint's halt feature over endpoint zero.
    ///
    /// The device applies the change after acknowledging the status packet.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if the endpoint is inactive or a control
    /// stage is not accepted, [`StandardRequestError::ResponseLengthMismatch`] if the status packet
    /// is not empty, or [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn set_endpoint_halt<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Result<(), StandardRequestError<B::Error>> {
        self.send_standard_status_request(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_ENDPOINT_OUT,
                REQUEST_SET_FEATURE,
                FEATURE_ENDPOINT_HALT,
                endpoint_request_index(endpoint, direction),
                0,
            ),
        )
    }

    /// Clears an endpoint's halt feature and resets its host-side DATA toggle to DATA0.
    ///
    /// The device applies the change after acknowledging the status packet.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if the endpoint is inactive or a control
    /// stage is not accepted, [`StandardRequestError::ResponseLengthMismatch`] if the status packet
    /// is not empty, or [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn clear_endpoint_halt<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        direction: EndpointDirection,
    ) -> Result<(), StandardRequestError<B::Error>> {
        self.send_standard_status_request(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_ENDPOINT_OUT,
                REQUEST_CLEAR_FEATURE,
                FEATURE_ENDPOINT_HALT,
                endpoint_request_index(endpoint, direction),
                0,
            ),
        )?;
        self.reset_endpoint_toggles(address, &[(endpoint, direction)]);
        Ok(())
    }

    /// Enables or disables the configured device's remote-wakeup feature over endpoint zero.
    ///
    /// The device applies the setting after acknowledging the status packet. This models the
    /// Chapter 9 feature state; it does not generate electrical wakeup signaling.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if the device rejects the request or
    /// a control stage is not accepted, [`StandardRequestError::ResponseLengthMismatch`] if the
    /// status packet is not empty, or [`StandardRequestError::Bus`] if the transport fails.
    pub fn set_remote_wakeup<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        enabled: bool,
    ) -> Result<(), StandardRequestError<B::Error>> {
        self.send_standard_status_request(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_DEVICE_OUT,
                if enabled {
                    REQUEST_SET_FEATURE
                } else {
                    REQUEST_CLEAR_FEATURE
                },
                FEATURE_DEVICE_REMOTE_WAKEUP,
                0,
                0,
            ),
        )
    }

    /// Reads an interface's current alternate setting over endpoint zero.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if a control stage is not accepted,
    /// [`StandardRequestError::ResponseLengthMismatch`] if the data stage is not one byte, or
    /// [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn get_interface<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        interface_number: u8,
    ) -> Result<u8, StandardRequestError<B::Error>> {
        let alternate_setting = self.read_standard_byte(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_INTERFACE_IN,
                REQUEST_GET_INTERFACE,
                0,
                u16::from(interface_number),
                1,
            ),
        )?;
        let changed = self
            .devices
            .get(&address)
            .and_then(|state| {
                state
                    .interface_alternates
                    .iter()
                    .find(|(number, _)| *number == interface_number)
            })
            .is_some_and(|(_, selected)| *selected != alternate_setting);
        if changed {
            self.reset_interface_toggles(address, interface_number, alternate_setting);
            if let Some(state) = self.devices.get_mut(&address) {
                state.select_interface(interface_number, alternate_setting);
            }
        }
        Ok(alternate_setting)
    }

    /// Selects an alternate setting for an interface over endpoint zero.
    ///
    /// The device applies the change after acknowledging the status packet.
    ///
    /// # Errors
    /// Returns [`StandardRequestError::UnexpectedResponse`] if a control stage is not accepted,
    /// [`StandardRequestError::ResponseLengthMismatch`] if the status packet is not empty, or
    /// [`StandardRequestError::Bus`] if the packet transport fails.
    pub fn set_interface<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        interface_number: u8,
        alternate_setting: u8,
    ) -> Result<(), StandardRequestError<B::Error>> {
        let endpoints =
            self.interface_endpoints_to_reset(address, interface_number, alternate_setting);
        self.send_standard_status_request(
            bus,
            address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_INTERFACE_OUT,
                REQUEST_SET_INTERFACE,
                u16::from(alternate_setting),
                u16::from(interface_number),
                0,
            ),
        )?;
        if endpoints.is_some() {
            self.reset_interface_toggles(address, interface_number, alternate_setting);
        } else {
            self.reset_non_control_toggles(address);
        }
        if let Some(state) = self.devices.get_mut(&address) {
            state.select_interface(interface_number, alternate_setting);
        }
        Ok(())
    }

    /// Enumerates a device and selects its first configuration at the supplied nonzero address.
    ///
    /// The host reads the device descriptor and every indexed configuration descriptor, parses
    /// interface alternate settings and endpoint descriptors, assigns the address, and selects the
    /// first configuration. String descriptors and class requests are not requested.
    ///
    /// # Errors
    /// Returns [`EnumerationError::AssignedAddressIsZero`] for address zero,
    /// [`EnumerationError::InvalidDeviceDescriptor`] or
    /// [`EnumerationError::InvalidConfigurationDescriptor`] for malformed descriptors,
    /// [`EnumerationError::UnexpectedResponse`] if a control stage does not complete,
    /// [`EnumerationError::DescriptorLengthMismatch`] for malformed transfer lengths, or
    /// [`EnumerationError::Bus`] if the packet transport fails.
    pub fn enumerate<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        assigned_address: Address,
    ) -> Result<EnumeratedDevice, EnumerationError<B::Error>> {
        self.enumerate_with_retries(bus, assigned_address, NonZeroUsize::MIN)
    }

    /// Enumerates a device, retrying control transactions when the device does not respond.
    ///
    /// Each SETUP, IN, or OUT packet stage is attempted at most `attempts` times. This does not
    /// impose wall-clock timeouts or retry NAK and STALL responses.
    ///
    /// # Errors
    /// Returns the same descriptor, response and transport errors as [`Self::enumerate`].
    pub fn enumerate_with_retries<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        assigned_address: Address,
        attempts: NonZeroUsize,
    ) -> Result<EnumeratedDevice, EnumerationError<B::Error>> {
        self.enumerate_with_retries_at_speed(bus, assigned_address, attempts, DescriptorSpeed::Full)
    }

    /// Enumerates a Low-Speed device and selects its first configuration.
    ///
    /// The packet model validates Low-Speed endpoint constraints but does not model bit timing,
    /// clock recovery, reset signaling or electrical behavior.
    ///
    /// # Errors
    /// Returns the descriptor, response and transport errors from [`EnumerationError`].
    pub fn enumerate_low_speed<B: UsbPacketBus>(
        &mut self,
        bus: &mut B,
        assigned_address: Address,
    ) -> Result<EnumeratedDevice, EnumerationError<B::Error>> {
        self.enumerate_low_speed_with_retries(bus, assigned_address, NonZeroUsize::MIN)
    }

    /// Enumerates a Low-Speed device with bounded retries for unanswered control transactions.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::enumerate_low_speed`].
    pub fn enumerate_low_speed_with_retries<B: UsbPacketBus>(
        &mut self,
        bus: &mut B,
        assigned_address: Address,
        attempts: NonZeroUsize,
    ) -> Result<EnumeratedDevice, EnumerationError<B::Error>> {
        self.enumerate_with_retries_at_speed(bus, assigned_address, attempts, DescriptorSpeed::Low)
    }

    fn enumerate_with_retries_at_speed<B: UsbPacketBus>(
        &mut self,
        bus: &mut B,
        assigned_address: Address,
        attempts: NonZeroUsize,
        speed: DescriptorSpeed,
    ) -> Result<EnumeratedDevice, EnumerationError<B::Error>> {
        if assigned_address.get() == 0 {
            return Err(EnumerationError::AssignedAddressIsZero);
        }
        let default_address = Address(0);
        let endpoint_zero = CONTROL_ENDPOINT;
        let device_descriptor = self.read_control_descriptor(
            bus,
            default_address,
            u16::from_le_bytes([0, DESCRIPTOR_DEVICE]),
            0,
            DEVICE_DESCRIPTOR_LENGTH_U16,
            attempts,
        )?;
        if usize::from(device_descriptor[0]) != DEVICE_DESCRIPTOR_LENGTH
            || device_descriptor[1] != DESCRIPTOR_DEVICE
            || !speed.valid_endpoint_zero_size(device_descriptor[7])
            || device_descriptor[17] == 0
        {
            return Err(EnumerationError::InvalidDeviceDescriptor);
        }

        Self::expect_acknowledgement(self.send_setup_with_retries(
            bus,
            default_address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_DEVICE_OUT,
                REQUEST_SET_ADDRESS,
                u16::from(assigned_address.get()),
                0,
                0,
            ),
            attempts,
        )?)?;
        Self::expect_zero_length_status(self.receive_in_with_retries(
            bus,
            default_address,
            endpoint_zero,
            attempts,
        )?)?;

        let mut configuration_descriptors = Vec::with_capacity(usize::from(device_descriptor[17]));
        let mut configuration_interfaces = Vec::with_capacity(usize::from(device_descriptor[17]));
        let mut configuration_values = HashSet::new();
        for descriptor_index in 0..device_descriptor[17] {
            let descriptor_value = u16::from_le_bytes([descriptor_index, DESCRIPTOR_CONFIGURATION]);
            let configuration_header = self.read_control_descriptor(
                bus,
                assigned_address,
                descriptor_value,
                0,
                CONFIGURATION_DESCRIPTOR_LENGTH_U16,
                attempts,
            )?;
            if !has_configuration_descriptor_header(&configuration_header) {
                return Err(EnumerationError::InvalidConfigurationDescriptor(
                    descriptor_index,
                ));
            }
            let total_length =
                u16::from_le_bytes([configuration_header[2], configuration_header[3]]);
            if usize::from(total_length) < CONFIGURATION_DESCRIPTOR_LENGTH {
                return Err(EnumerationError::DescriptorLengthMismatch {
                    expected: CONFIGURATION_DESCRIPTOR_LENGTH,
                    actual: usize::from(total_length),
                });
            }
            let configuration_descriptor =
                if usize::from(total_length) == CONFIGURATION_DESCRIPTOR_LENGTH {
                    configuration_header
                } else {
                    self.read_control_descriptor(
                        bus,
                        assigned_address,
                        descriptor_value,
                        0,
                        total_length,
                        attempts,
                    )?
                };
            let interfaces = parse_configuration_interfaces(&configuration_descriptor, speed)
                .map_err(|_| EnumerationError::InvalidConfigurationDescriptor(descriptor_index))?;
            if !configuration_values.insert(configuration_descriptor[5]) {
                return Err(EnumerationError::InvalidConfigurationDescriptor(
                    descriptor_index,
                ));
            }
            configuration_descriptors.push(configuration_descriptor);
            configuration_interfaces.push(interfaces);
        }

        let Some(first_configuration) = configuration_descriptors.first() else {
            return Err(EnumerationError::InvalidDeviceDescriptor);
        };
        let configuration_value = u16::from(first_configuration[5]);
        Self::expect_acknowledgement(self.send_setup_with_retries(
            bus,
            assigned_address,
            SetupPacket::new(
                REQUEST_TYPE_STANDARD_DEVICE_OUT,
                REQUEST_SET_CONFIGURATION,
                configuration_value,
                0,
                0,
            ),
            attempts,
        )?)?;
        Self::expect_zero_length_status(self.receive_in_with_retries(
            bus,
            assigned_address,
            endpoint_zero,
            attempts,
        )?)?;

        let configurations = configuration_descriptors
            .iter()
            .zip(&configuration_interfaces)
            .map(|(descriptor, interfaces)| (descriptor[5], interfaces.clone()))
            .collect();
        self.reset_non_control_toggles(assigned_address);
        self.devices.insert(
            assigned_address,
            HostDeviceState::new(configurations, first_configuration[5]),
        );

        Ok(EnumeratedDevice {
            address: assigned_address,
            device_descriptor,
            configuration_descriptors,
            configuration_interfaces,
        })
    }

    /// Reads a language-ID descriptor (index 0) or one string descriptor over endpoint zero.
    ///
    /// Use language ID zero for index 0 and a supported nonzero language ID for other indices.
    /// The returned vector contains the complete descriptor, including its two-byte header.
    ///
    /// # Errors
    /// Returns [`EnumerationError::InvalidStringDescriptorRequest`] for an invalid index/language
    /// pair, [`EnumerationError::InvalidStringDescriptor`] for a malformed response,
    /// [`EnumerationError::UnexpectedResponse`] if the device stalls or returns an invalid control
    /// stage, [`EnumerationError::DescriptorLengthMismatch`] for a short transfer, or
    /// [`EnumerationError::Bus`] if the packet transport fails.
    pub fn read_string_descriptor<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        descriptor_index: u8,
        language_id: u16,
    ) -> Result<Vec<u8>, EnumerationError<B::Error>> {
        self.read_string_descriptor_with_retries(
            bus,
            address,
            descriptor_index,
            language_id,
            NonZeroUsize::MIN,
        )
    }

    /// Reads a string descriptor with bounded retries for transactions without a response.
    ///
    /// Each SETUP, IN, or OUT packet stage is attempted at most `attempts` times. NAK and STALL are
    /// returned without retry, and no wall-clock timeout is modeled.
    ///
    /// # Errors
    /// Returns the same descriptor, response and transport errors as [`Self::read_string_descriptor`].
    pub fn read_string_descriptor_with_retries<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        descriptor_index: u8,
        language_id: u16,
        attempts: NonZeroUsize,
    ) -> Result<Vec<u8>, EnumerationError<B::Error>> {
        if (descriptor_index == 0) != (language_id == 0) {
            return Err(EnumerationError::InvalidStringDescriptorRequest);
        }
        let descriptor_value = u16::from_le_bytes([descriptor_index, DESCRIPTOR_STRING]);
        let header =
            self.read_control_descriptor(bus, address, descriptor_value, language_id, 2, attempts)?;
        let Some((&descriptor_length, &descriptor_type)) = header.first().zip(header.get(1)) else {
            return Err(EnumerationError::DescriptorLengthMismatch {
                expected: 2,
                actual: header.len(),
            });
        };
        let minimum_length = if descriptor_index == 0 { 4 } else { 2 };
        if descriptor_type != DESCRIPTOR_STRING
            || usize::from(descriptor_length) < minimum_length
            || descriptor_length % 2 != 0
        {
            return Err(EnumerationError::InvalidStringDescriptor);
        }
        let descriptor = if usize::from(descriptor_length) == header.len() {
            header
        } else {
            self.read_control_descriptor(
                bus,
                address,
                descriptor_value,
                language_id,
                u16::from(descriptor_length),
                attempts,
            )?
        };
        if descriptor.first() != Some(&descriptor_length)
            || descriptor.get(1) != Some(&descriptor_type)
        {
            return Err(EnumerationError::InvalidStringDescriptor);
        }
        if descriptor_index == 0 {
            let mut language_ids = HashSet::new();
            if descriptor[2..].chunks_exact(2).any(|language_bytes| {
                let language_id = u16::from_le_bytes([language_bytes[0], language_bytes[1]]);
                language_id == 0 || !language_ids.insert(language_id)
            }) {
                return Err(EnumerationError::InvalidStringDescriptor);
            }
        }
        Ok(descriptor)
    }

    fn read_control_descriptor<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        value: u16,
        request_index: u16,
        length: u16,
        attempts: NonZeroUsize,
    ) -> Result<Vec<u8>, EnumerationError<B::Error>> {
        let request = SetupPacket::new(
            REQUEST_TYPE_STANDARD_DEVICE_IN,
            REQUEST_GET_DESCRIPTOR,
            value,
            request_index,
            length,
        );
        let response = self.send_setup_with_retries(bus, address, request, attempts)?;
        Self::expect_acknowledgement(response)?;
        let expected_length = usize::from(length);
        let mut descriptor = Vec::new();
        while descriptor.len() < expected_length {
            match self.receive_in_with_retries(bus, address, CONTROL_ENDPOINT, attempts)? {
                HostTransactionResponse::Data(payload) => {
                    let actual_length = descriptor.len() + payload.len();
                    if payload.is_empty() || actual_length > expected_length {
                        return Err(EnumerationError::DescriptorLengthMismatch {
                            expected: expected_length,
                            actual: actual_length,
                        });
                    }
                    descriptor.extend(payload);
                }
                HostTransactionResponse::DuplicateData => {}
                response => return Err(EnumerationError::UnexpectedResponse(response)),
            }
        }
        Self::expect_acknowledgement(self.send_out_with_retries(
            bus,
            address,
            CONTROL_ENDPOINT,
            Vec::new(),
            attempts,
        )?)?;
        Ok(descriptor)
    }

    fn expect_acknowledgement<E: std::error::Error + 'static>(
        response: HostTransactionResponse,
    ) -> Result<(), EnumerationError<E>> {
        if response == HostTransactionResponse::Acknowledged {
            Ok(())
        } else {
            Err(EnumerationError::UnexpectedResponse(response))
        }
    }

    fn expect_zero_length_status<E: std::error::Error + 'static>(
        response: HostTransactionResponse,
    ) -> Result<(), EnumerationError<E>> {
        match response {
            HostTransactionResponse::Data(payload) if payload.is_empty() => Ok(()),
            response => Err(EnumerationError::UnexpectedResponse(response)),
        }
    }

    /// Sends a SETUP token and its eight-byte DATA0 request to endpoint zero.
    ///
    /// An ACK resets the host's endpoint-zero DATA toggles to DATA1 for the control transfer.
    ///
    /// # Errors
    /// Returns the packet-bus error if an exchange fails.
    pub fn send_setup<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
    ) -> Result<HostTransactionResponse, B::Error> {
        let setup_token = token_packet(TokenPid::Setup, address, CONTROL_ENDPOINT);
        if let Some(response) = bus.exchange(&setup_token)? {
            return Ok(HostTransactionResponse::Unexpected(response));
        }
        let setup_data = UsbPacket::data(DataPid::Data0, request.to_bytes().to_vec());
        let result =
            self.accept_out_packet_response(address, CONTROL_ENDPOINT, bus.exchange(&setup_data)?);
        if result == HostTransactionResponse::Acknowledged {
            let toggles = self.toggles.entry((address, CONTROL_ENDPOINT)).or_default();
            toggles.next_out = DataToggle::One;
            toggles.expected_in = DataToggle::One;
        }
        Ok(result)
    }

    /// Retries a SETUP transaction up to `attempts` times when its DATA packet receives no response.
    ///
    /// Every retry repeats the same request with DATA0, as required for a control-transfer SETUP.
    /// NAK, STALL, unexpected packets and transport errors are not retried.
    ///
    /// # Errors
    /// Returns the packet-bus error if an exchange fails.
    pub fn send_setup_with_retries<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
        attempts: NonZeroUsize,
    ) -> Result<HostTransactionResponse, B::Error> {
        Self::retry_no_response(attempts, || self.send_setup(bus, address, request))
    }

    /// Sends a class/vendor device-to-host control request and completes its status stage.
    ///
    /// A short data packet ends the transfer before `wLength`; duplicates are acknowledged and
    /// ignored. `maximum_packet_size` must be a legal full-speed endpoint-zero size (8, 16, 32, or
    /// 64 bytes). The returned vector contains the bytes actually received, which may be shorter
    /// than `wLength` when the device ends the transfer with a short packet. Transactions are not
    /// retried; use [`Self::class_control_in_with_retries`] to retry missing responses.
    ///
    /// # Errors
    /// Returns [`ControlRequestError::InvalidRequest`] for a standard, OUT, or zero-length request,
    /// [`ControlRequestError::InvalidMaximumPacketSize`] for an invalid endpoint-zero size,
    /// [`ControlRequestError::UnexpectedResponse`] for an incomplete or stalled stage,
    /// [`ControlRequestError::ResponseTooLong`] if a data packet exceeds the request or packet
    /// limit, or [`ControlRequestError::Bus`] if the packet transport fails.
    pub fn class_control_in<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
        maximum_packet_size: usize,
    ) -> Result<Vec<u8>, ControlRequestError<B::Error>> {
        self.class_control_in_with_retries(
            bus,
            address,
            request,
            maximum_packet_size,
            NonZeroUsize::MIN,
        )
    }

    /// Completes a class/vendor IN control request with bounded retries for missing responses.
    ///
    /// Each SETUP, data and status packet stage is attempted at most `attempts` times. NAK, STALL,
    /// unexpected packets and transport errors are returned without retry; no wall-clock timeout is
    /// modeled.
    ///
    /// # Errors
    /// Returns the same validation, response and transport errors as [`Self::class_control_in`].
    pub fn class_control_in_with_retries<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
        maximum_packet_size: usize,
        attempts: NonZeroUsize,
    ) -> Result<Vec<u8>, ControlRequestError<B::Error>> {
        if !is_class_or_vendor_control_in(request) || request.length() == 0 {
            return Err(ControlRequestError::InvalidRequest);
        }
        if !matches!(maximum_packet_size, 8 | 16 | 32 | 64) {
            return Err(ControlRequestError::InvalidMaximumPacketSize(
                maximum_packet_size,
            ));
        }

        let setup_response = self.send_setup_with_retries(bus, address, request, attempts)?;
        Self::expect_control_acknowledgement(setup_response)?;

        let requested_length = usize::from(request.length());
        let mut response = Vec::with_capacity(requested_length);
        while response.len() < requested_length {
            match self.receive_in_with_retries(bus, address, CONTROL_ENDPOINT, attempts)? {
                HostTransactionResponse::Data(payload) => {
                    let actual_length = response.len() + payload.len();
                    if payload.len() > maximum_packet_size {
                        return Err(ControlRequestError::ResponseTooLong {
                            expected: maximum_packet_size,
                            actual: payload.len(),
                        });
                    }
                    if actual_length > requested_length {
                        return Err(ControlRequestError::ResponseTooLong {
                            expected: requested_length,
                            actual: actual_length,
                        });
                    }
                    let short_packet = payload.len() < maximum_packet_size;
                    response.extend(payload);
                    if short_packet {
                        break;
                    }
                }
                HostTransactionResponse::DuplicateData => {}
                other => return Err(ControlRequestError::UnexpectedResponse(other)),
            }
        }

        let status_response =
            self.send_out_with_retries(bus, address, CONTROL_ENDPOINT, Vec::new(), attempts)?;
        Self::expect_control_acknowledgement(status_response)?;
        Ok(response)
    }

    /// Sends a class/vendor host-to-device control request and completes its status stage.
    ///
    /// `payload.len()` must equal `wLength`; data is packetized using the supplied endpoint-zero
    /// maximum packet size. A zero-length request skips the data stage. The device's status stage
    /// must return an empty DATA packet. Transactions are not retried; use
    /// [`Self::class_control_out_with_retries`] to retry missing responses.
    ///
    /// # Errors
    /// Returns [`ControlRequestError::InvalidRequest`] for a standard or IN request,
    /// [`ControlRequestError::PayloadLengthMismatch`] when the payload differs from `wLength`,
    /// [`ControlRequestError::InvalidMaximumPacketSize`] for an invalid endpoint-zero size,
    /// [`ControlRequestError::UnexpectedResponse`] for an incomplete or stalled stage,
    /// [`ControlRequestError::ResponseTooLong`] for a non-empty status packet, or
    /// [`ControlRequestError::Bus`] if the packet transport fails.
    pub fn class_control_out<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
        payload: &[u8],
        maximum_packet_size: usize,
    ) -> Result<(), ControlRequestError<B::Error>> {
        self.class_control_out_with_retries(
            bus,
            address,
            request,
            payload,
            maximum_packet_size,
            NonZeroUsize::MIN,
        )
    }

    /// Completes a class/vendor OUT control request with bounded retries for missing responses.
    ///
    /// Each SETUP, data and status packet stage is attempted at most `attempts` times. NAK, STALL,
    /// unexpected packets and transport errors are returned without retry; no wall-clock timeout is
    /// modeled.
    ///
    /// # Errors
    /// Returns the same validation, response and transport errors as [`Self::class_control_out`].
    pub fn class_control_out_with_retries<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
        payload: &[u8],
        maximum_packet_size: usize,
        attempts: NonZeroUsize,
    ) -> Result<(), ControlRequestError<B::Error>> {
        if !is_class_or_vendor_control_out(request) {
            return Err(ControlRequestError::InvalidRequest);
        }
        if payload.len() != usize::from(request.length()) {
            return Err(ControlRequestError::PayloadLengthMismatch {
                requested: usize::from(request.length()),
                actual: payload.len(),
            });
        }
        if !matches!(maximum_packet_size, 8 | 16 | 32 | 64) {
            return Err(ControlRequestError::InvalidMaximumPacketSize(
                maximum_packet_size,
            ));
        }

        let setup_response = self.send_setup_with_retries(bus, address, request, attempts)?;
        Self::expect_control_acknowledgement(setup_response)?;
        for packet_payload in payload.chunks(maximum_packet_size) {
            let response = self.send_out_with_retries(
                bus,
                address,
                CONTROL_ENDPOINT,
                packet_payload.to_vec(),
                attempts,
            )?;
            Self::expect_control_acknowledgement(response)?;
        }

        match self.receive_in_with_retries(bus, address, CONTROL_ENDPOINT, attempts)? {
            HostTransactionResponse::Data(status) if status.is_empty() => Ok(()),
            HostTransactionResponse::Data(status) => Err(ControlRequestError::ResponseTooLong {
                expected: 0,
                actual: status.len(),
            }),
            response => Err(ControlRequestError::UnexpectedResponse(response)),
        }
    }

    /// Sends a bulk OUT transfer as DATA packets no larger than the endpoint maximum.
    ///
    /// The host waits for ACK for every packet and advances DATA0/DATA1 after each acknowledged
    /// packet. An empty payload is sent as a zero-length DATA packet. `attempts` bounds retries when
    /// the device does not respond; NAK, STALL and other unexpected responses are returned as errors.
    ///
    /// # Errors
    /// Returns [`BulkTransferError::EndpointNotActive`] or [`BulkTransferError::NotBulkEndpoint`]
    /// if the endpoint is unavailable or is not bulk, [`BulkTransferError::UnexpectedResponse`] if
    /// a packet is not acknowledged, or [`BulkTransferError::Bus`] if the transport fails.
    pub fn send_bulk_out<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        payload: &[u8],
        attempts: NonZeroUsize,
    ) -> Result<(), BulkTransferError<B::Error>> {
        let Some(descriptor) = self.endpoint_descriptor(address, endpoint, EndpointDirection::Out)
        else {
            return Err(BulkTransferError::EndpointNotActive {
                endpoint,
                direction: EndpointDirection::Out,
            });
        };
        if descriptor.transfer_type() != EndpointTransferType::Bulk {
            return Err(BulkTransferError::NotBulkEndpoint {
                endpoint,
                direction: EndpointDirection::Out,
            });
        }

        let maximum_packet_size = usize::from(descriptor.maximum_packet_size());
        if payload.is_empty() {
            let response =
                self.send_out_with_retries(bus, address, endpoint, Vec::new(), attempts)?;
            return Self::require_bulk_out_acknowledgement(response);
        }
        for packet_payload in payload.chunks(maximum_packet_size) {
            let response = self.send_out_with_retries(
                bus,
                address,
                endpoint,
                packet_payload.to_vec(),
                attempts,
            )?;
            Self::require_bulk_out_acknowledgement(response)?;
        }
        Ok(())
    }

    fn require_bulk_out_acknowledgement<E: std::error::Error + 'static>(
        response: HostTransactionResponse,
    ) -> Result<(), BulkTransferError<E>> {
        match response {
            HostTransactionResponse::Acknowledged => Ok(()),
            response => Err(BulkTransferError::UnexpectedResponse(response)),
        }
    }

    /// Receives bulk IN packets until a short packet or `maximum_length` bytes have arrived.
    ///
    /// Non-isochronous packets are ACKed by [`Self::receive_in`]. A zero-length packet ends the
    /// transfer; a full-sized final packet does not require an extra poll once the requested maximum
    /// is reached. `attempts` bounds retries when a device does not respond and duplicate DATA
    /// packets suppressed after a lost ACK. NAK and STALL are returned as errors rather than polled
    /// again because this packet API does not model frame timing.
    ///
    /// # Errors
    /// Returns [`BulkTransferError::EndpointNotActive`] or [`BulkTransferError::NotBulkEndpoint`]
    /// if the endpoint is unavailable or is not bulk, [`BulkTransferError::PacketTooLarge`] for an
    /// oversized packet, [`BulkTransferError::ResponseTooLong`] if a packet exceeds the requested
    /// maximum, [`BulkTransferError::UnexpectedResponse`] for NAK, STALL, no response or invalid
    /// packet ordering, or [`BulkTransferError::Bus`] if the transport fails.
    pub fn receive_bulk_in<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        maximum_length: usize,
        attempts: NonZeroUsize,
    ) -> Result<Vec<u8>, BulkTransferError<B::Error>> {
        let Some(descriptor) = self.endpoint_descriptor(address, endpoint, EndpointDirection::In)
        else {
            return Err(BulkTransferError::EndpointNotActive {
                endpoint,
                direction: EndpointDirection::In,
            });
        };
        if descriptor.transfer_type() != EndpointTransferType::Bulk {
            return Err(BulkTransferError::NotBulkEndpoint {
                endpoint,
                direction: EndpointDirection::In,
            });
        }

        let maximum_packet_size = usize::from(descriptor.maximum_packet_size());
        let mut payload = Vec::new();
        let mut duplicate_packets = 0_usize;
        while payload.len() < maximum_length {
            match self.receive_in_with_retries(bus, address, endpoint, attempts)? {
                HostTransactionResponse::Data(packet_payload) => {
                    if packet_payload.len() > maximum_packet_size {
                        return Err(BulkTransferError::PacketTooLarge {
                            length: packet_payload.len(),
                            maximum: maximum_packet_size,
                        });
                    }
                    let available = maximum_length - payload.len();
                    if packet_payload.len() > available {
                        return Err(BulkTransferError::ResponseTooLong {
                            expected: maximum_length,
                            actual: payload.len().saturating_add(packet_payload.len()),
                        });
                    }
                    let is_short_packet = packet_payload.len() < maximum_packet_size;
                    payload.extend(packet_payload);
                    duplicate_packets = 0;
                    if is_short_packet || payload.len() == maximum_length {
                        return Ok(payload);
                    }
                }
                HostTransactionResponse::DuplicateData => {
                    duplicate_packets = duplicate_packets.saturating_add(1);
                    if duplicate_packets > attempts.get() {
                        return Err(BulkTransferError::UnexpectedResponse(
                            HostTransactionResponse::DuplicateData,
                        ));
                    }
                }
                response => return Err(BulkTransferError::UnexpectedResponse(response)),
            }
        }
        Ok(payload)
    }

    /// Sends an OUT token followed by the endpoint's next DATA packet.
    ///
    /// The host advances its DATA toggle only after ACK; NAK, STALL and no response retain it.
    /// Full-Speed isochronous endpoints always use DATA0 and complete without a handshake.
    ///
    /// # Errors
    /// Returns the packet-bus error if an exchange fails.
    pub fn send_out<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        payload: Vec<u8>,
    ) -> Result<HostTransactionResponse, B::Error> {
        let out_token = token_packet(TokenPid::Out, address, endpoint);
        if let Some(response) = bus.exchange(&out_token)? {
            return Ok(HostTransactionResponse::Unexpected(response));
        }
        let is_isochronous = self.endpoint_transfer_type(address, endpoint, EndpointDirection::Out)
            == Some(EndpointTransferType::Isochronous);
        let pid = if is_isochronous {
            DataPid::Data0
        } else {
            self.toggles
                .entry((address, endpoint))
                .or_default()
                .next_out
                .pid()
        };
        let data = UsbPacket::data(pid, payload);
        let response = bus.exchange(&data)?;
        if is_isochronous {
            return match response {
                None => Ok(HostTransactionResponse::IsochronousOut),
                Some(packet) => Ok(HostTransactionResponse::Unexpected(packet)),
            };
        }
        Ok(self.accept_out_packet_response(address, endpoint, response))
    }

    pub(super) fn send_isochronous_out_with_pid<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        pid: DataPid,
        payload: Vec<u8>,
    ) -> Result<HostTransactionResponse, B::Error> {
        let out_token = token_packet(TokenPid::Out, address, endpoint);
        if let Some(response) = bus.exchange(&out_token)? {
            return Ok(HostTransactionResponse::Unexpected(response));
        }
        let data = UsbPacket::data(pid, payload);
        match bus.exchange(&data)? {
            None => Ok(HostTransactionResponse::IsochronousOut),
            Some(packet) => Ok(HostTransactionResponse::Unexpected(packet)),
        }
    }

    /// Performs at most `attempts` OUT transactions when the device does not respond.
    ///
    /// A NAK, STALL, unexpected packet or transport error is returned immediately. Retried DATA
    /// packets keep the same PID until ACK, so a lost handshake does not duplicate accepted data.
    /// Isochronous transfers are sent once because USB does not retry them.
    ///
    /// # Errors
    /// Returns the packet-bus error if an exchange fails.
    pub fn send_out_with_retries<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        payload: Vec<u8>,
        attempts: NonZeroUsize,
    ) -> Result<HostTransactionResponse, B::Error> {
        if self.endpoint_transfer_type(address, endpoint, EndpointDirection::Out)
            == Some(EndpointTransferType::Isochronous)
        {
            return self.send_out(bus, address, endpoint, payload);
        }
        Self::retry_no_response(attempts, || {
            self.send_out(bus, address, endpoint, payload.clone())
        })
    }

    /// Sends an IN token, accepts a new data packet, and returns NAK/STALL/no-response outcomes.
    ///
    /// A duplicate DATA PID is acknowledged but reported as [`HostTransactionResponse::DuplicateData`]
    /// and not delivered to the caller. Full-Speed isochronous IN packets use DATA0 and are not acknowledged.
    ///
    /// # Errors
    /// Returns the packet-bus error if an exchange fails.
    pub fn receive_in<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
    ) -> Result<HostTransactionResponse, B::Error> {
        let in_token = token_packet(TokenPid::In, address, endpoint);
        let Some(response) = bus.exchange(&in_token)? else {
            return Ok(HostTransactionResponse::NoResponse);
        };
        let is_isochronous = self.endpoint_transfer_type(address, endpoint, EndpointDirection::In)
            == Some(EndpointTransferType::Isochronous);
        let outcome = if is_isochronous {
            match response.kind {
                PacketKind::Data {
                    pid: DataPid::Data0,
                    payload,
                } => HostTransactionResponse::IsochronousData(payload),
                kind => HostTransactionResponse::Unexpected(UsbPacket { kind }),
            }
        } else {
            self.accept_in_response(address, endpoint, response)
        };
        if matches!(
            &outcome,
            HostTransactionResponse::Data(_) | HostTransactionResponse::DuplicateData
        ) {
            let acknowledgement = UsbPacket::handshake(HandshakePid::Ack);
            if let Some(response) = bus.exchange(&acknowledgement)? {
                return Ok(HostTransactionResponse::Unexpected(response));
            }
        }
        Ok(outcome)
    }

    fn read_standard_byte<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
    ) -> Result<u8, StandardRequestError<B::Error>> {
        let value = self.read_standard_data(bus, address, request, 1)?;
        Ok(value[0])
    }

    fn read_standard_word<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
    ) -> Result<u16, StandardRequestError<B::Error>> {
        let value = self.read_standard_data(bus, address, request, 2)?;
        Ok(u16::from_le_bytes([value[0], value[1]]))
    }

    fn read_standard_data<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
        expected_length: usize,
    ) -> Result<Vec<u8>, StandardRequestError<B::Error>> {
        let setup_response = self.send_setup(bus, address, request)?;
        Self::expect_standard_acknowledgement(setup_response)?;
        let data_response = self.receive_in(bus, address, CONTROL_ENDPOINT)?;
        let value = match data_response {
            HostTransactionResponse::Data(payload) if payload.len() == expected_length => payload,
            HostTransactionResponse::Data(payload) => {
                return Err(StandardRequestError::ResponseLengthMismatch {
                    expected: expected_length,
                    actual: payload.len(),
                });
            }
            response => return Err(StandardRequestError::UnexpectedResponse(response)),
        };
        let status_response = self.send_out(bus, address, CONTROL_ENDPOINT, Vec::new())?;
        Self::expect_standard_acknowledgement(status_response)?;
        Ok(value)
    }

    fn send_standard_status_request<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        request: SetupPacket,
    ) -> Result<(), StandardRequestError<B::Error>> {
        let setup_response = self.send_setup(bus, address, request)?;
        Self::expect_standard_acknowledgement(setup_response)?;
        let status_response = self.receive_in(bus, address, CONTROL_ENDPOINT)?;
        match status_response {
            HostTransactionResponse::Data(payload) if payload.is_empty() => Ok(()),
            HostTransactionResponse::Data(payload) => {
                Err(StandardRequestError::ResponseLengthMismatch {
                    expected: 0,
                    actual: payload.len(),
                })
            }
            response => Err(StandardRequestError::UnexpectedResponse(response)),
        }
    }

    fn expect_control_acknowledgement<E>(
        response: HostTransactionResponse,
    ) -> Result<(), ControlRequestError<E>>
    where
        E: std::error::Error + 'static,
    {
        match response {
            HostTransactionResponse::Acknowledged => Ok(()),
            response => Err(ControlRequestError::UnexpectedResponse(response)),
        }
    }

    fn expect_standard_acknowledgement<E>(
        response: HostTransactionResponse,
    ) -> Result<(), StandardRequestError<E>>
    where
        E: std::error::Error + 'static,
    {
        match response {
            HostTransactionResponse::Acknowledged => Ok(()),
            response => Err(StandardRequestError::UnexpectedResponse(response)),
        }
    }

    fn retry_no_response<E>(
        attempts: NonZeroUsize,
        mut transact: impl FnMut() -> Result<HostTransactionResponse, E>,
    ) -> Result<HostTransactionResponse, E> {
        for _ in 0..attempts.get() {
            let response = transact()?;
            if response != HostTransactionResponse::NoResponse {
                return Ok(response);
            }
        }
        Ok(HostTransactionResponse::NoResponse)
    }

    /// Performs at most `attempts` IN transactions when the device does not respond.
    ///
    /// A NAK, STALL, unexpected packet or transport error is returned immediately. A response that
    /// was lost before reaching the host is requested again with the same DATA toggle. Isochronous
    /// transfers are requested once because USB does not retry them.
    ///
    /// # Errors
    /// Returns the packet-bus error if an exchange fails.
    pub fn receive_in_with_retries<B: FullSpeedPacketBus>(
        &mut self,
        bus: &mut B,
        address: Address,
        endpoint: Endpoint,
        attempts: NonZeroUsize,
    ) -> Result<HostTransactionResponse, B::Error> {
        if self.endpoint_transfer_type(address, endpoint, EndpointDirection::In)
            == Some(EndpointTransferType::Isochronous)
        {
            return self.receive_in(bus, address, endpoint);
        }
        Self::retry_no_response(attempts, || self.receive_in(bus, address, endpoint))
    }

    fn accept_out_packet_response(
        &mut self,
        address: Address,
        endpoint: Endpoint,
        response: Option<UsbPacket>,
    ) -> HostTransactionResponse {
        match response.map(|packet| packet.kind) {
            None => HostTransactionResponse::NoResponse,
            Some(PacketKind::Handshake(handshake)) => {
                self.accept_out_response(address, endpoint, handshake)
            }
            Some(kind) => HostTransactionResponse::Unexpected(UsbPacket { kind }),
        }
    }

    /// Processes an OUT-stage handshake received from the bus.
    ///
    /// An ACK advances the host's DATA toggle; NAK, STALL and NYET leave it unchanged.
    pub fn accept_out_response(
        &mut self,
        address: Address,
        endpoint: Endpoint,
        handshake: HandshakePid,
    ) -> HostTransactionResponse {
        match handshake {
            HandshakePid::Ack => {
                let toggles = self.toggles.entry((address, endpoint)).or_default();
                toggles.next_out = toggles.next_out.next();
                HostTransactionResponse::Acknowledged
            }
            HandshakePid::Nak => HostTransactionResponse::Nak,
            HandshakePid::Stall => HostTransactionResponse::Stall,
            HandshakePid::Nyet => {
                HostTransactionResponse::Unexpected(UsbPacket::handshake(HandshakePid::Nyet))
            }
        }
    }

    /// Processes a decoded IN response from the bus and updates the expected DATA toggle.
    ///
    /// The caller must send an ACK after `Data` or `DuplicateData`; [`Self::receive_in`] sends it
    /// automatically through the packet bus.
    pub fn accept_in_response(
        &mut self,
        address: Address,
        endpoint: Endpoint,
        response: UsbPacket,
    ) -> HostTransactionResponse {
        match response.kind {
            PacketKind::Data { pid, payload } => {
                let received_toggle = match pid {
                    DataPid::Data0 => DataToggle::Zero,
                    DataPid::Data1 => DataToggle::One,
                    DataPid::Data2 | DataPid::Mdata => {
                        return HostTransactionResponse::Unexpected(UsbPacket {
                            kind: PacketKind::Data { pid, payload },
                        });
                    }
                };
                let key = (address, endpoint);
                let expected_toggle = self.toggles.entry(key).or_default().expected_in;
                if received_toggle == expected_toggle {
                    self.toggles.entry(key).or_default().expected_in = expected_toggle.next();
                    HostTransactionResponse::Data(payload)
                } else {
                    HostTransactionResponse::DuplicateData
                }
            }
            PacketKind::Handshake(HandshakePid::Nak) => HostTransactionResponse::Nak,
            PacketKind::Handshake(HandshakePid::Stall) => HostTransactionResponse::Stall,
            kind => HostTransactionResponse::Unexpected(UsbPacket { kind }),
        }
    }
}
