// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

/// Minimum whole packet length, including header and CRC.
pub const MIN_PACKET_LEN: usize = 18;
/// Maximum whole packet length, including header and CRC.
pub const MAX_PACKET_LEN: usize = 512;
const HEADER_LEN: usize = 16;

/// Packet metadata. Sequence numbers are independent for each channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Feed channel.
    pub channel: u8,
    /// Per-channel packet sequence number, wrapping at u32::MAX.
    pub seq_num: u32,
    /// Nanoseconds since midnight UTC, as supplied on the wire.
    pub send_time: u64,
}

/// An invalid packet or typed-message construction.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CodecError {
    /// Whole packet size is outside 18..=512 bytes.
    #[error("QDF packet length {0} is outside 18..=512")]
    PacketLength(usize),
    /// The declared length does not equal the supplied byte count.
    #[error("QDF declared length {declared} differs from actual length {actual}")]
    LengthMismatch {
        /// Header length.
        declared: usize,
        /// Actual byte count.
        actual: usize,
    },
    /// CRC validation failed.
    #[error("QDF CRC mismatch: expected {expected:04x}, received {received:04x}")]
    CrcMismatch {
        /// Calculated checksum.
        expected: u16,
        /// Checksum in the packet.
        received: u16,
    },
    /// Message boundaries or count do not exactly cover the payload.
    #[error("QDF message framing fails at byte {offset}")]
    MessageFraming {
        /// Byte offset where count or framing stopped matching.
        offset: usize,
    },
    /// A known message has a size not permitted by its type.
    #[error("QDF message type {message_type:#04x} has invalid length {length}")]
    MessageLength {
        /// Message type byte.
        message_type: u8,
        /// Whole message length.
        length: usize,
    },
    /// A symbol must fit eight ASCII bytes.
    #[error("QDF symbol must contain at most eight ASCII bytes")]
    InvalidSymbol,
    /// The lot size cannot be zero.
    #[error("QDF lot size must be nonzero")]
    InvalidLotSize,
    /// A semantic level error; the receiver isolates this to one known book.
    #[error("QDF instrument {instrument_id} has an invalid level: {source}")]
    InvalidLevel {
        /// Instrument named by the level.
        instrument_id: u16,
        /// Specific semantic violation.
        #[source]
        source: LevelError,
    },
    /// Unknown-message construction must not impersonate a known message type.
    #[error("QDF type {0:#04x} is known and requires its typed constructor")]
    KnownMessageType(u8),
    /// MsgLen is one byte, including its two-byte prefix.
    #[error("QDF unknown payload length {0} exceeds 253")]
    UnknownPayloadLength(usize),
    /// MsgCount is one byte.
    #[error("QDF message count {0} exceeds 255")]
    MessageCount(usize),
}

/// Semantic errors that invalidate only the addressed book in a valid packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LevelError {
    /// The instrument ID is present, but required fixed level fields are missing.
    #[error("level message length {0} is shorter than its ten-byte prefix")]
    Length(usize),
    /// Only positions zero through nine exist.
    #[error("level {0} exceeds 9")]
    Position(u8),
    /// All flag bits except bit zero are reserved.
    #[error("reserved flag bits are set in {0:#04x}")]
    Flags(u8),
    /// Missing termination, more than five bytes, or fifth byte greater than 0x0f.
    #[error("invalid uvarint32 component {0}")]
    Varint(u8),
    /// Exactly four varints must consume the quaternion field.
    #[error("bytes remain after the fourth quaternion component")]
    TrailingQuaternionBytes,
    /// Absent sides must use the specified zero-price components.
    #[error("empty-side quaternion components are inconsistent")]
    EmptySide,
}

/// Validated instrument definition, including the exact eight symbol bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstrumentDefinition {
    instrument_id: u16,
    symbol: [u8; 8],
    price_exp: i8,
    lot_size: u8,
}

impl InstrumentDefinition {
    /// Constructs a definition, padding an ASCII symbol on the right with spaces.
    ///
    /// # Errors
    /// Rejects non-ASCII or overlong symbols and a zero lot size.
    pub fn new(
        instrument_id: u16,
        symbol: &str,
        price_exp: i8,
        lot_size: u8,
    ) -> Result<Self, CodecError> {
        if !symbol.is_ascii() || symbol.len() > 8 {
            return Err(CodecError::InvalidSymbol);
        }
        if lot_size == 0 {
            return Err(CodecError::InvalidLotSize);
        }
        let mut padded = [b' '; 8];
        padded[..symbol.len()].copy_from_slice(symbol.as_bytes());
        Ok(Self {
            instrument_id,
            symbol: padded,
            price_exp,
            lot_size,
        })
    }

    /// Returns the channel-local instrument ID.
    #[must_use]
    pub const fn instrument_id(&self) -> u16 {
        self.instrument_id
    }

    /// Returns the exact ASCII symbol, including padding.
    #[must_use]
    pub const fn symbol(&self) -> &[u8; 8] {
        &self.symbol
    }

    /// Returns the decimal exponent used to scale integer prices.
    #[must_use]
    pub const fn price_exp(&self) -> i8 {
        self.price_exp
    }

    /// Returns units per lot; always nonzero.
    #[must_use]
    pub const fn lot_size(&self) -> u8 {
        self.lot_size
    }
}

/// A validated pair of bid/ask prices and quantities in QDF quaternion form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quaternion {
    components: [u32; 4],
}

impl Quaternion {
    /// Constructs a quaternion. Zero bid quantity requires a zero bid price;
    /// zero ask quantity requires a zero ask-price delta.
    ///
    /// # Errors
    /// Returns [`LevelError::EmptySide`] for an inconsistent absent side.
    pub const fn new(a: u32, b: u32, c: u32, d: u32) -> Result<Self, LevelError> {
        if (b == 0 && a != 0) || (d == 0 && c != 0) {
            return Err(LevelError::EmptySide);
        }
        Ok(Self {
            components: [a, b, c, d],
        })
    }

    /// Returns a, b, c, d in wire order, with quantities expressed in lots.
    #[must_use]
    pub const fn components(self) -> [u32; 4] {
        self.components
    }

    /// Returns the bid integer price and lot quantity, or None for an empty bid.
    #[must_use]
    pub const fn bid(self) -> Option<(u32, u32)> {
        if self.components[1] == 0 {
            None
        } else {
            Some((self.components[0], self.components[1]))
        }
    }

    /// Returns the ask integer price and lot quantity. The sum is widened so
    /// two valid u32 components cannot overflow.
    #[must_use]
    pub fn ask(self) -> Option<(u64, u32)> {
        (self.components[3] != 0).then(|| {
            (
                u64::from(self.components[0]) + u64::from(self.components[2]),
                self.components[3],
            )
        })
    }
}

/// A validated replacement of one positional book level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookLevel {
    pub(super) instrument_id: u16,
    pub(super) time_offset: u32,
    pub(super) last: bool,
    pub(super) level: u8,
    pub(super) quaternion: Quaternion,
}

impl BookLevel {
    /// Constructs a replacement; `last` closes the current book event.
    ///
    /// # Errors
    /// Rejects level indices above nine.
    pub const fn new(
        instrument_id: u16,
        time_offset: u32,
        last: bool,
        level: u8,
        quaternion: Quaternion,
    ) -> Result<Self, LevelError> {
        if level > 9 {
            return Err(LevelError::Position(level));
        }
        Ok(Self {
            instrument_id,
            time_offset,
            last,
            level,
            quaternion,
        })
    }

    /// Returns the instrument ID.
    #[must_use]
    pub const fn instrument_id(self) -> u16 {
        self.instrument_id
    }
    /// Returns event time relative to packet SendTime, in nanoseconds.
    #[must_use]
    pub const fn time_offset(self) -> u32 {
        self.time_offset
    }
    /// Reports whether this replacement completes a book event.
    #[must_use]
    pub const fn last(self) -> bool {
        self.last
    }
    /// Returns the validated level index, in 0..=9.
    #[must_use]
    pub const fn level(self) -> u8 {
        self.level
    }
    /// Returns the entire replacement level.
    #[must_use]
    pub const fn quaternion(self) -> Quaternion {
        self.quaternion
    }
}

/// An opaque extension message which can be skipped or forwarded unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownMessage {
    message_type: u8,
    payload: Vec<u8>,
    length: u8,
}

impl UnknownMessage {
    /// Constructs an extension message, excluding MsgLen and MsgType from payload.
    ///
    /// # Errors
    /// Rejects known type bytes and payloads longer than 253 bytes.
    pub fn new(message_type: u8, payload: Vec<u8>) -> Result<Self, CodecError> {
        if matches!(message_type, b'I' | b'L' | b'C') {
            return Err(CodecError::KnownMessageType(message_type));
        }
        let length = u8::try_from(payload.len() + 2)
            .map_err(|_| CodecError::UnknownPayloadLength(payload.len()))?;
        Ok(Self {
            message_type,
            payload,
            length,
        })
    }
    /// Returns the extension type byte.
    #[must_use]
    pub const fn message_type(&self) -> u8 {
        self.message_type
    }
    /// Returns the uninterpreted payload, without the two-byte prefix.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// A validated message, or an uninterpreted forward-compatible extension.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Message {
    /// Defines an instrument.
    Instrument(InstrumentDefinition),
    /// Replaces a complete level.
    Level(BookLevel),
    /// Clears the instrument's pending book; publication awaits a last-marked L.
    Clear(u16),
    /// Unknown types have no effect on a receiver's books.
    Unknown(UnknownMessage),
}

impl Message {
    fn encoded_len(&self) -> u8 {
        match self {
            Self::Instrument(_) => 14,
            Self::Clear(_) => 4,
            Self::Unknown(unknown) => unknown.length,
            Self::Level(level) => {
                10 + level
                    .quaternion
                    .components
                    .into_iter()
                    .map(varint_len)
                    .sum::<u8>()
            }
        }
    }

    fn encode_into(&self, bytes: &mut Vec<u8>) {
        match self {
            Self::Instrument(definition) => {
                bytes.extend([14, b'I']);
                bytes.extend(definition.instrument_id.to_le_bytes());
                bytes.extend(definition.symbol);
                bytes.extend(definition.price_exp.to_le_bytes());
                bytes.push(definition.lot_size);
            }
            Self::Level(level) => {
                bytes.extend([self.encoded_len(), b'L']);
                bytes.extend(level.instrument_id.to_le_bytes());
                bytes.extend(level.time_offset.to_le_bytes());
                bytes.extend([u8::from(level.last), level.level]);
                for component in level.quaternion.components {
                    encode_varint(component, bytes);
                }
            }
            Self::Clear(instrument_id) => {
                bytes.extend([4, b'C']);
                bytes.extend(instrument_id.to_le_bytes());
            }
            Self::Unknown(unknown) => {
                bytes.push(unknown.length);
                bytes.push(unknown.message_type);
                bytes.extend(&unknown.payload);
            }
        }
    }
}

/// A size-checked packet whose messages can be encoded without further errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    header: Header,
    messages: Vec<Message>,
    count: u8,
    length: u16,
}

impl Packet {
    // The publisher drains complete messages only. Even minimum-size messages hit the
    // byte bound before MsgCount can overflow; every message fits an empty packet.
    pub(super) fn take_messages(
        header: Header,
        pending: &mut std::collections::VecDeque<Message>,
    ) -> Self {
        let mut packet = Self {
            header,
            messages: Vec::new(),
            count: 0,
            length: 18,
        };
        while let Some(message) = pending.pop_front() {
            let length = u16::from(message.encoded_len());
            if usize::from(packet.length + length) > MAX_PACKET_LEN {
                pending.push_front(message);
                break;
            }
            packet.length += length;
            packet.count += 1;
            packet.messages.push(message);
        }
        packet
    }

    /// Constructs a bounded packet. An empty message list is a heartbeat.
    ///
    /// # Errors
    /// Rejects more than 255 messages or encoded sizes above 512 bytes.
    pub fn new(header: Header, messages: Vec<Message>) -> Result<Self, CodecError> {
        let count =
            u8::try_from(messages.len()).map_err(|_| CodecError::MessageCount(messages.len()))?;
        // At most 255 messages of at most 255 bytes, plus 18, fits u16.
        let length = 18
            + messages
                .iter()
                .map(|message| u16::from(message.encoded_len()))
                .sum::<u16>();
        if usize::from(length) > MAX_PACKET_LEN {
            return Err(CodecError::PacketLength(usize::from(length)));
        }
        Ok(Self {
            header,
            messages,
            count,
            length,
        })
    }

    /// Returns channel, sequence, and SendTime.
    #[must_use]
    pub const fn header(&self) -> Header {
        self.header
    }

    /// Returns messages in transmission order.
    #[must_use]
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Encodes canonical varints, exact counts/lengths, and a little-endian CRC.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(MAX_PACKET_LEN);
        bytes.extend(self.length.to_le_bytes());
        bytes.push(self.count);
        bytes.push(self.header.channel);
        bytes.extend(self.header.seq_num.to_le_bytes());
        bytes.extend(self.header.send_time.to_le_bytes());
        for message in &self.messages {
            message.encode_into(&mut bytes);
        }

        bytes.extend(crc16_ccitt_false(&bytes).to_le_bytes());
        bytes
    }

    /// Decodes a complete byte-aligned packet and validates every known message.
    /// Unknown messages are retained, not interpreted. Nonminimal valid varints
    /// are accepted, but encode canonicalizes them.
    ///
    /// # Errors
    /// Returns a typed error for length, CRC, framing, or known-message content.
    /// Use BookReceiver for rule-6 isolation of invalid level content.
    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let parsed = parse_packet(bytes)?;
        let mut messages = Vec::with_capacity(parsed.messages.len());
        for received in parsed.messages {
            match received {
                ReceivedMessage::Valid(message) => messages.push(message),
                ReceivedMessage::InvalidLevel(instrument_id, source) => {
                    return Err(CodecError::InvalidLevel {
                        instrument_id,
                        source,
                    });
                }
            }
        }
        Self::new(parsed.header, messages)
    }
}

/// Computes CRC-16/CCITT-FALSE (init FFFF, poly 1021, no reflection/final XOR).
#[must_use]
pub fn crc16_ccitt_false(bytes: &[u8]) -> u16 {
    let mut crc = 0xffff;
    for byte in bytes {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

const fn varint_len(mut value: u32) -> u8 {
    let mut length = 1;
    while value > 127 {
        length += 1;
        value >>= 7;
    }
    length
}

fn encode_varint(mut value: u32, bytes: &mut Vec<u8>) {
    while value > 127 {
        bytes.push((value.to_le_bytes()[0] & 127) | 128);
        value >>= 7;
    }
    bytes.push(value.to_le_bytes()[0]);
}

fn decode_varint(bytes: &[u8], cursor: &mut usize, component: u8) -> Result<u32, LevelError> {
    let mut value = 0;
    let mut group = 0;
    loop {
        let byte = *bytes.get(*cursor).ok_or(LevelError::Varint(component))?;
        *cursor += 1;
        if group == 4 && byte > 0x0f {
            return Err(LevelError::Varint(component));
        }
        value |= u32::from(byte & 0x7f) << (7 * group);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        group += 1;
    }
}

fn decode_level(bytes: &[u8]) -> Result<BookLevel, LevelError> {
    if bytes.len() < 10 {
        return Err(LevelError::Length(bytes.len()));
    }
    if bytes[8] & !1 != 0 {
        return Err(LevelError::Flags(bytes[8]));
    }
    if bytes[9] > 9 {
        return Err(LevelError::Position(bytes[9]));
    }
    let mut cursor = 10;
    let mut components = [0; 4];
    for (component, target) in (0..4).zip(components.iter_mut()) {
        *target = decode_varint(bytes, &mut cursor, component)?;
    }
    if cursor != bytes.len() {
        return Err(LevelError::TrailingQuaternionBytes);
    }
    let [a, b, c, d] = components;
    BookLevel::new(
        u16::from_le_bytes([bytes[2], bytes[3]]),
        u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        bytes[8] != 0,
        bytes[9],
        Quaternion::new(a, b, c, d)?,
    )
}

pub(super) struct ParsedPacket {
    pub(super) header: Header,
    pub(super) messages: Vec<ReceivedMessage>,
}

pub(super) enum ReceivedMessage {
    Valid(Message),
    InvalidLevel(u16, LevelError),
}

pub(super) fn parse_packet(bytes: &[u8]) -> Result<ParsedPacket, CodecError> {
    if !(MIN_PACKET_LEN..=MAX_PACKET_LEN).contains(&bytes.len()) {
        return Err(CodecError::PacketLength(bytes.len()));
    }
    let declared = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    if declared != bytes.len() {
        return Err(CodecError::LengthMismatch {
            declared,
            actual: bytes.len(),
        });
    }
    let end = bytes.len() - 2;
    let expected = crc16_ccitt_false(&bytes[..end]);
    let received = u16::from_le_bytes([bytes[end], bytes[end + 1]]);
    if expected != received {
        return Err(CodecError::CrcMismatch { expected, received });
    }
    let mut cursor = HEADER_LEN;
    let mut messages = Vec::with_capacity(usize::from(bytes[2]));
    for _ in 0..bytes[2] {
        if cursor + 2 > end {
            return Err(CodecError::MessageFraming { offset: cursor });
        }
        let length = usize::from(bytes[cursor]);
        let message_type = bytes[cursor + 1];
        if length < 2 || cursor + length > end {
            return Err(CodecError::MessageFraming { offset: cursor });
        }
        let message_bytes = &bytes[cursor..cursor + length];
        let valid_size = match message_type {
            b'I' => length == 14,
            // Once InstrID is available, malformed L content is book-local (rule 6).
            b'L' => length >= 4,
            b'C' => length == 4,
            _ => true,
        };
        if !valid_size {
            return Err(CodecError::MessageLength {
                message_type,
                length,
            });
        }
        let message = match message_type {
            b'I' => {
                let symbol = std::str::from_utf8(&message_bytes[4..12])
                    .map_err(|_| CodecError::InvalidSymbol)?;
                ReceivedMessage::Valid(Message::Instrument(InstrumentDefinition::new(
                    u16::from_le_bytes([message_bytes[2], message_bytes[3]]),
                    symbol,
                    i8::from_le_bytes([message_bytes[12]]),
                    message_bytes[13],
                )?))
            }
            b'L' => match decode_level(message_bytes) {
                Ok(level) => ReceivedMessage::Valid(Message::Level(level)),
                Err(error) => ReceivedMessage::InvalidLevel(
                    u16::from_le_bytes([message_bytes[2], message_bytes[3]]),
                    error,
                ),
            },
            b'C' => ReceivedMessage::Valid(Message::Clear(u16::from_le_bytes([
                message_bytes[2],
                message_bytes[3],
            ]))),
            _ => ReceivedMessage::Valid(Message::Unknown(UnknownMessage {
                message_type,
                payload: message_bytes[2..].to_vec(),
                length: bytes[cursor],
            })),
        };
        messages.push(message);
        cursor += length;
    }
    if cursor != end {
        return Err(CodecError::MessageFraming { offset: cursor });
    }
    Ok(ParsedPacket {
        header: Header {
            channel: bytes[3],
            seq_num: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            send_time: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
        },
        messages,
    })
}
