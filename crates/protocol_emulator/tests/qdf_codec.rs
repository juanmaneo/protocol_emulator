// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public API tests, with literal specification vectors and adversarial framing.

use protocol_emulator::qdf::{
    BookLevel, CodecError, Header, InstrumentDefinition, LevelError, Message, Packet, Quaternion,
    UnknownMessage, crc16_ccitt_false,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const DEFINITION_AND_LEVEL: &[u8] = &[
    0x2f, 0x00, 0x02, 0x01, 0xe9, 0x03, 0x00, 0x00, 0x00, 0xf0, 0xd9, 0xce, 0x1a, 0x1f, 0x00, 0x00,
    0x0e, 0x49, 0x2a, 0x00, 0x41, 0x43, 0x4d, 0x45, 0x20, 0x20, 0x20, 0x20, 0xfe, 0x64, 0x0f, 0x4c,
    0x2a, 0x00, 0xdc, 0x05, 0x00, 0x00, 0x01, 0x00, 0x8d, 0x4f, 0x05, 0x02, 0x04, 0x39, 0xb8,
];
const HEARTBEAT: &[u8] = &[
    0x12, 0x00, 0x00, 0x01, 0xea, 0x03, 0x00, 0x00, 0x00, 0xba, 0x74, 0x0a, 0x1b, 0x1f, 0x00, 0x00,
    0xb0, 0x5e,
];
const CLEAR: &[u8] = &[
    0x16, 0x00, 0x01, 0x01, 0xeb, 0x03, 0x00, 0x00, 0x00, 0x84, 0x0f, 0x46, 0x1b, 0x1f, 0x00, 0x00,
    0x04, 0x43, 0x2a, 0x00, 0x97, 0xa2,
];

const fn header() -> Header {
    Header {
        channel: 1,
        seq_num: 1001,
        send_time: 34_200_000_000_000,
    }
}

fn raw_packet(body: &[u8], count: u8) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    bytes.extend(u16::try_from(body.len() + 18)?.to_le_bytes());
    bytes.extend([count, 1]);
    bytes.extend(1001_u32.to_le_bytes());
    bytes.extend(34_200_000_000_000_u64.to_le_bytes());
    bytes.extend(body);
    bytes.extend(crc16_ccitt_false(&bytes).to_le_bytes());
    Ok(bytes)
}

fn repair_crc(bytes: &mut [u8]) {
    let end = bytes.len() - 2;
    let crc = crc16_ccitt_false(&bytes[..end]);
    bytes[end..].copy_from_slice(&crc.to_le_bytes());
}

fn raw_level(quat: &[u8], flags: u8, position: u8) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut body = vec![
        u8::try_from(10 + quat.len())?,
        b'L',
        42,
        0,
        0,
        0,
        0,
        0,
        flags,
        position,
    ];
    body.extend(quat);
    raw_packet(&body, 1)
}

#[test]
fn crc_check_string_and_literal_vector_checksums() -> TestResult {
    assert_eq!(crc16_ccitt_false(b"123456789"), 0x29b1);
    for (bytes, expected) in [
        (DEFINITION_AND_LEVEL, 0xb839),
        (HEARTBEAT, 0x5eb0),
        (CLEAR, 0xa297),
    ] {
        assert_eq!(crc16_ccitt_false(&bytes[..bytes.len() - 2]), expected);
        assert_eq!(
            Packet::decode(bytes)?.encode(),
            bytes,
            "literal vector must round trip exactly"
        );
    }
    Ok(())
}

#[test]
fn specification_vectors_have_exact_typed_meaning() -> TestResult {
    let definition = InstrumentDefinition::new(42, "ACME", -2, 100)?;
    assert_eq!(definition.symbol(), b"ACME    ");
    assert_eq!(definition.price_exp(), -2);
    assert_eq!(definition.lot_size(), 100);
    let quaternion = Quaternion::new(10_125, 5, 2, 4)?;
    assert_eq!(quaternion.bid(), Some((10_125, 5)));
    assert_eq!(quaternion.ask(), Some((10_127, 4)));
    let level = BookLevel::new(42, 1500, true, 0, quaternion)?;
    let first = Packet::new(
        header(),
        vec![Message::Instrument(definition), Message::Level(level)],
    )?;
    assert_eq!(first.encode(), DEFINITION_AND_LEVEL);
    assert_eq!(Packet::decode(DEFINITION_AND_LEVEL)?, first);
    let heartbeat = Packet::decode(HEARTBEAT)?;
    assert_eq!(
        heartbeat.header().send_time,
        header().send_time + 1_000_000_000
    );
    assert!(heartbeat.messages().is_empty());
    assert_eq!(Packet::decode(CLEAR)?.messages(), &[Message::Clear(42)]);
    Ok(())
}

#[test]
fn uvarint_boundaries_and_all_five_bytes_round_trip() -> TestResult {
    for value in [
        0,
        1,
        127,
        128,
        16_383,
        16_384,
        2_097_151,
        2_097_152,
        268_435_455,
        268_435_456,
        u32::MAX,
    ] {
        let quaternion = Quaternion::new(value, value, value, value)?;
        let level = BookLevel::new(u16::MAX, u32::MAX, true, 9, quaternion)?;
        let packet = Packet::new(
            Header {
                channel: 255,
                seq_num: u32::MAX,
                send_time: u64::MAX,
            },
            vec![Message::Level(level)],
        )?;
        assert_eq!(
            Packet::decode(&packet.encode())?,
            packet,
            "value {value} must round trip"
        );
    }
    let maximum = Packet::new(
        header(),
        vec![Message::Level(BookLevel::new(
            42,
            0,
            true,
            9,
            Quaternion::new(u32::MAX, u32::MAX, u32::MAX, u32::MAX)?,
        )?)],
    )?
    .encode();
    assert_eq!(maximum[16], 30, "four maximum u32 varints fill a 30-byte L");
    assert_eq!(&maximum[26..31], &[0xff, 0xff, 0xff, 0xff, 0x0f]);
    Ok(())
}

#[test]
fn nonminimal_but_bounded_varints_are_accepted_and_canonicalized() -> TestResult {
    let bytes = raw_level(&[0x81, 0x00, 1, 0, 1], 1, 0)?;
    let decoded = Packet::decode(&bytes)?;
    assert_eq!(decoded.encode().len() + 1, bytes.len());
    assert_eq!(Packet::decode(&decoded.encode())?, decoded);
    Ok(())
}

#[test]
fn malformed_uvarints_are_rejected_at_every_component() -> TestResult {
    for (quaternion, component) in [
        (vec![0x80, 0x80, 0x80, 0x80], 0),
        (vec![0xff, 0xff, 0xff, 0xff, 0x10, 1, 0, 1], 0),
        (vec![0x80, 0x80, 0x80, 0x80, 0x80, 0, 1, 0, 1], 0),
        (vec![0, 0x80, 0x80, 0x80], 1),
        (vec![0, 1, 0x80, 0x80], 2),
        (vec![0, 1, 0, 0x80], 3),
        (vec![0, 0, 0], 3),
        (vec![0x80; 21], 0),
    ] {
        assert_eq!(
            Packet::decode(&raw_level(&quaternion, 1, 0)?),
            Err(CodecError::InvalidLevel {
                instrument_id: 42,
                source: LevelError::Varint(component)
            })
        );
    }
    assert_eq!(
        Packet::decode(&raw_level(&[0, 0, 0, 0, 0], 1, 0)?),
        Err(CodecError::InvalidLevel {
            instrument_id: 42,
            source: LevelError::TrailingQuaternionBytes
        })
    );
    Ok(())
}

#[test]
fn level_flags_position_and_empty_side_semantics_are_validated() -> TestResult {
    assert_eq!(
        Packet::decode(&raw_packet(&[4, b'L', 42, 0], 1)?),
        Err(CodecError::InvalidLevel {
            instrument_id: 42,
            source: LevelError::Length(4)
        })
    );
    for (quaternion, flags, position, expected) in [
        (vec![0, 0, 0, 0], 2, 0, LevelError::Flags(2)),
        (vec![0, 0, 0, 0], 0, 10, LevelError::Position(10)),
        (vec![1, 0, 0, 1], 1, 0, LevelError::EmptySide),
        (vec![1, 1, 1, 0], 1, 0, LevelError::EmptySide),
    ] {
        assert_eq!(
            Packet::decode(&raw_level(&quaternion, flags, position)?),
            Err(CodecError::InvalidLevel {
                instrument_id: 42,
                source: expected
            })
        );
    }
    assert_eq!(
        BookLevel::new(42, 0, false, 255, Quaternion::default()),
        Err(LevelError::Position(255))
    );
    assert_eq!(Quaternion::new(1, 0, 0, 0), Err(LevelError::EmptySide));
    assert_eq!(Quaternion::default().bid(), None);
    assert_eq!(Quaternion::default().ask(), None);
    assert_eq!(Quaternion::new(0, 0, 45, 2)?.ask(), Some((45, 2)));
    assert_eq!(Quaternion::new(45, 2, 0, 0)?.ask(), None);
    assert_eq!(
        Quaternion::new(u32::MAX, 1, u32::MAX, 1)?.ask(),
        Some((8_589_934_590, 1))
    );
    Ok(())
}

#[test]
fn unknown_extensions_round_trip_between_known_messages() -> TestResult {
    let extension = UnknownMessage::new(0xff, vec![0, b'I', b'L', b'C', 255])?;
    assert_eq!(extension.message_type(), 0xff);
    assert_eq!(extension.payload(), &[0, b'I', b'L', b'C', 255]);
    let packet = Packet::new(
        header(),
        vec![
            Message::Clear(42),
            Message::Unknown(extension),
            Message::Clear(43),
        ],
    )?;
    assert_eq!(Packet::decode(&packet.encode())?, packet);
    for known in *b"ILC" {
        assert_eq!(
            UnknownMessage::new(known, vec![]),
            Err(CodecError::KnownMessageType(known))
        );
    }
    assert_eq!(
        UnknownMessage::new(b'X', vec![0; 254]),
        Err(CodecError::UnknownPayloadLength(254))
    );
    assert_eq!(
        UnknownMessage::new(b'X', vec![0; 256]),
        Err(CodecError::UnknownPayloadLength(256))
    );
    Ok(())
}

#[test]
fn packet_size_and_message_count_boundaries_are_exact() -> TestResult {
    let largest = Packet::new(
        header(),
        vec![
            Message::Unknown(UnknownMessage::new(b'X', vec![0; 253])?),
            Message::Unknown(UnknownMessage::new(b'Y', vec![0; 237])?),
        ],
    )?;
    assert_eq!(largest.encode().len(), 512);
    assert_eq!(Packet::decode(&largest.encode())?, largest);
    assert!(matches!(
        Packet::new(
            header(),
            vec![
                Message::Unknown(UnknownMessage::new(b'X', vec![0; 253])?),
                Message::Unknown(UnknownMessage::new(b'Y', vec![0; 238])?),
            ]
        ),
        Err(CodecError::PacketLength(513))
    ));
    let tiny = Message::Unknown(UnknownMessage::new(b'X', vec![])?);
    assert_eq!(
        Packet::new(header(), vec![tiny.clone(); 247])?
            .encode()
            .len(),
        512
    );
    assert_eq!(
        Packet::new(header(), vec![tiny.clone(); 255]),
        Err(CodecError::PacketLength(528))
    );
    assert_eq!(
        Packet::new(header(), vec![tiny; 256]),
        Err(CodecError::MessageCount(256))
    );
    for length in [0, 1, 16, 17, 513, 1024] {
        assert_eq!(
            Packet::decode(&vec![0; length]),
            Err(CodecError::PacketLength(length))
        );
    }
    Ok(())
}

#[test]
fn truncated_extra_and_crc_corruption_are_not_accepted() -> TestResult {
    for length in 18..DEFINITION_AND_LEVEL.len() {
        assert!(matches!(
            Packet::decode(&DEFINITION_AND_LEVEL[..length]),
            Err(CodecError::LengthMismatch { .. })
        ));
    }
    let mut extra = DEFINITION_AND_LEVEL.to_vec();
    extra.push(0);
    assert!(matches!(
        Packet::decode(&extra),
        Err(CodecError::LengthMismatch { .. })
    ));
    let mut corrupted = DEFINITION_AND_LEVEL.to_vec();
    corrupted[20] ^= 1;
    assert!(matches!(
        Packet::decode(&corrupted),
        Err(CodecError::CrcMismatch { .. })
    ));
    let mut checksum = HEARTBEAT.to_vec();
    checksum[16] ^= 1;
    assert!(matches!(
        Packet::decode(&checksum),
        Err(CodecError::CrcMismatch { .. })
    ));
    Ok(())
}

#[test]
fn exact_message_count_and_lengths_are_required_even_with_correct_crc() -> TestResult {
    for count in [0, 1, 3, 255] {
        let mut bytes = DEFINITION_AND_LEVEL.to_vec();
        bytes[2] = count;
        repair_crc(&mut bytes);
        assert!(
            matches!(
                Packet::decode(&bytes),
                Err(CodecError::MessageFraming { .. })
            ),
            "count {count} must not partially parse"
        );
    }
    for size in [0, 1, 255] {
        let bytes = raw_packet(&[size, b'X'], 1)?;
        assert!(matches!(
            Packet::decode(&bytes),
            Err(CodecError::MessageFraming { .. })
        ));
    }
    for (message_type, length) in [
        (b'I', 13),
        (b'I', 15),
        (b'C', 3),
        (b'C', 5),
        (b'L', 2),
        (b'L', 3),
    ] {
        let mut body = vec![0; length];
        body[0] = u8::try_from(length)?;
        body[1] = message_type;
        assert_eq!(
            Packet::decode(&raw_packet(&body, 1)?),
            Err(CodecError::MessageLength {
                message_type,
                length
            })
        );
    }
    assert!(matches!(
        Packet::decode(&raw_packet(&[2, b'X', 1], 1)?),
        Err(CodecError::MessageFraming { .. })
    ));
    Ok(())
}

#[test]
fn instrument_definition_validation_is_used_for_wire_and_constructor() -> TestResult {
    for symbol in ["123456789", "café"] {
        assert_eq!(
            InstrumentDefinition::new(42, symbol, -2, 1),
            Err(CodecError::InvalidSymbol)
        );
    }
    assert_eq!(
        InstrumentDefinition::new(42, "ACME", -2, 0),
        Err(CodecError::InvalidLotSize)
    );
    assert_eq!(
        InstrumentDefinition::new(42, "", i8::MIN, 255)?.symbol(),
        b"        "
    );
    let mut invalid_symbol = DEFINITION_AND_LEVEL.to_vec();
    invalid_symbol[20] = 0xff;
    repair_crc(&mut invalid_symbol);
    assert_eq!(
        Packet::decode(&invalid_symbol),
        Err(CodecError::InvalidSymbol)
    );
    let mut nonascii_utf8 = DEFINITION_AND_LEVEL.to_vec();
    nonascii_utf8[20..22].copy_from_slice(&[0xc3, 0xa9]);
    repair_crc(&mut nonascii_utf8);
    assert_eq!(
        Packet::decode(&nonascii_utf8),
        Err(CodecError::InvalidSymbol)
    );
    let mut invalid_lot = DEFINITION_AND_LEVEL.to_vec();
    invalid_lot[29] = 0;
    repair_crc(&mut invalid_lot);
    assert_eq!(
        Packet::decode(&invalid_lot),
        Err(CodecError::InvalidLotSize)
    );
    Ok(())
}

#[test]
fn deterministic_arbitrary_bytes_and_single_byte_mutations_never_panic() {
    for length in 0..=600 {
        let mut bytes = vec![0; length];
        let mut state = 0x3141_5926_u32;
        for byte in &mut bytes {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = state.to_le_bytes()[2];
        }
        match Packet::decode(&bytes) {
            Ok(packet) => assert_eq!(Packet::decode(&packet.encode()), Ok(packet)),
            Err(error) => assert!(!error.to_string().is_empty()),
        }
    }
    for index in 0..DEFINITION_AND_LEVEL.len() {
        let mut bytes = DEFINITION_AND_LEVEL.to_vec();
        bytes[index] ^= 0x80;
        assert!(
            Packet::decode(&bytes).is_err(),
            "CRC or length must detect byte {index}"
        );
    }
}
