// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Transactional book and physical-frame integration through the public API.

use protocol_emulator::qdf::{
    BookKey, BookLevel, BookReceiver, BookStatus, CodecError, Header, InstrumentDefinition,
    LevelError, Message, Packet, Quaternion, UnknownMessage, WireCapture, WireError, WireSample,
    crc16_ccitt_false,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const A: BookKey = BookKey {
    channel: 1,
    instrument_id: 42,
};
const B: BookKey = BookKey {
    channel: 1,
    instrument_id: 43,
};
const OTHER: BookKey = BookKey {
    channel: 2,
    instrument_id: 42,
};

fn definition(id: u16) -> Result<Message, CodecError> {
    Ok(Message::Instrument(InstrumentDefinition::new(
        id, "ACME", -2, 100,
    )?))
}

fn level(id: u16, position: u8, price: u32, last: bool) -> Result<Message, LevelError> {
    Ok(Message::Level(BookLevel::new(
        id,
        1500,
        last,
        position,
        Quaternion::new(price, 5, 2, 4)?,
    )?))
}

fn packet(channel: u8, sequence: u32, messages: Vec<Message>) -> Result<Vec<u8>, CodecError> {
    Ok(Packet::new(
        Header {
            channel,
            seq_num: sequence,
            send_time: 34_200_000_000_000,
        },
        messages,
    )?
    .encode())
}

fn seed() -> Result<BookReceiver, Box<dyn Error>> {
    let mut receiver = BookReceiver::new();
    receiver.receive(&packet(
        1,
        10,
        vec![
            definition(42)?,
            definition(43)?,
            level(42, 0, 100, true)?,
            level(43, 0, 200, true)?,
        ],
    )?)?;
    receiver.receive(&packet(
        2,
        50,
        vec![definition(42)?, level(42, 0, 300, true)?],
    )?)?;
    Ok(receiver)
}

fn raw_packet(sequence: u32, count: u8, body: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = packet(1, sequence, vec![])?;
    bytes.truncate(16);
    bytes[2] = count;
    bytes.extend(body);
    let length = u16::try_from(bytes.len() + 2)?;
    bytes[..2].copy_from_slice(&length.to_le_bytes());
    bytes.extend(crc16_ccitt_false(&bytes).to_le_bytes());
    Ok(bytes)
}

fn raw_message(message: Message) -> Result<Vec<u8>, CodecError> {
    let encoded = packet(1, 0, vec![message])?;
    Ok(encoded[16..encoded.len() - 2].to_vec())
}

#[test]
fn first_definition_and_last_level_publish_one_complete_event() -> TestResult {
    let mut receiver = BookReceiver::new();
    let initial = receiver.receive(&packet(
        1,
        1001,
        vec![definition(42)?, level(42, 0, 10_125, true)?],
    )?)?;
    assert_eq!(initial.events.len(), 1);
    assert!(initial.sequence_gap.is_none());
    assert_eq!(initial.events[0].key, A);
    assert_eq!(
        initial.events[0].snapshot.levels[0].components(),
        [10_125, 5, 2, 4]
    );
    assert_eq!(
        initial.events[0].snapshot.event_time_ns(),
        34_200_000_001_500
    );
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Live)
    );
    let heartbeat = receiver.receive(&packet(1, 1002, vec![])?)?;
    assert!(heartbeat.events.is_empty());
    assert_eq!(receiver.last_sequence(1), Some(1002));
    let clear = receiver.receive(&packet(1, 1003, vec![Message::Clear(42)])?)?;
    assert!(clear.events.is_empty(), "C alone is not an event boundary");
    assert_eq!(
        receiver.book(A).and_then(|book| book.snapshot()),
        Some(&initial.events[0].snapshot)
    );
    Ok(())
}

#[test]
fn pending_events_are_private_across_packets_and_interleaved_instruments() -> TestResult {
    let mut receiver = BookReceiver::new();
    let first = receiver.receive(&packet(
        1,
        0,
        vec![
            definition(42)?,
            definition(43)?,
            level(42, 0, 100, false)?,
            level(43, 0, 200, true)?,
        ],
    )?)?;
    assert_eq!(first.events.len(), 1);
    assert_eq!(first.events[0].key, B);
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::AwaitingEvent)
    );
    assert!(receiver.book(A).and_then(|book| book.snapshot()).is_none());
    let completed = receiver.receive(&packet(
        1,
        1,
        vec![level(43, 1, 190, false)?, level(42, 1, 90, true)?],
    )?)?;
    assert_eq!(completed.events.len(), 1);
    assert_eq!(completed.events[0].snapshot.levels[0].bid(), Some((100, 5)));
    assert_eq!(completed.events[0].snapshot.levels[1].bid(), Some((90, 5)));
    assert_eq!(
        receiver.book(B).and_then(|book| book.snapshot()),
        Some(&first.events[0].snapshot)
    );
    let second_book = receiver.receive(&packet(1, 2, vec![level(43, 2, 180, true)?])?)?;
    assert_eq!(
        second_book.events[0].snapshot.levels[1].bid(),
        Some((190, 5))
    );
    Ok(())
}

#[test]
fn multiple_events_per_packet_are_distinct_immutable_snapshots() -> TestResult {
    let mut receiver = seed()?;
    let report = receiver.receive(&packet(
        1,
        11,
        vec![
            level(42, 0, 101, true)?,
            Message::Unknown(UnknownMessage::new(b'X', vec![0, 255, b'L'])?),
            level(43, 0, 201, true)?,
            level(42, 0, 102, true)?,
        ],
    )?)?;
    assert_eq!(
        report
            .events
            .iter()
            .map(|event| event.key)
            .collect::<Vec<_>>(),
        [A, B, A]
    );
    assert_eq!(report.events[0].snapshot.levels[0].bid(), Some((101, 5)));
    assert_eq!(report.events[2].snapshot.levels[0].bid(), Some((102, 5)));
    assert_eq!(
        receiver.book(A).and_then(|book| book.snapshot()),
        Some(&report.events[2].snapshot)
    );
    Ok(())
}

#[test]
fn crc_length_count_and_late_structural_failures_change_nothing() -> TestResult {
    let mut receiver = seed()?;
    receiver.receive(&packet(1, 11, vec![level(42, 1, 90, false)?])?)?;
    let baseline = receiver.clone();
    let valid = packet(1, 12, vec![level(42, 0, 101, true)?, Message::Clear(43)])?;
    let mut bad_crc = valid.clone();
    bad_crc[20] ^= 1;
    let mut bad_count = valid.clone();
    bad_count[2] = 1;
    let count_end = bad_count.len() - 2;
    let count_crc = crc16_ccitt_false(&bad_count[..count_end]);
    bad_count[count_end..].copy_from_slice(&count_crc.to_le_bytes());
    let mut late_body = raw_message(level(42, 0, 102, true)?)?;
    late_body.extend([0, b'X']);
    let late_failure = raw_packet(12, 2, &late_body)?;
    let mut bad_definition_body = raw_message(level(42, 0, 103, true)?)?;
    let mut malformed_definition = raw_message(definition(44)?)?;
    malformed_definition[13] = 0;
    bad_definition_body.extend(malformed_definition);
    for bytes in [
        bad_crc,
        bad_count,
        valid[..valid.len() - 1].to_vec(),
        late_failure,
        raw_packet(12, 2, &bad_definition_body)?,
    ] {
        assert!(receiver.receive(&bytes).is_err());
        assert_eq!(
            receiver, baseline,
            "no definition, pending level, snapshot, or sequence may escape a rejected packet"
        );
    }
    let next = receiver.receive(&packet(1, 13, vec![])?)?;
    assert_eq!(next.sequence_gap.map(|gap| gap.expected), Some(12));
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Stale)
    );
    Ok(())
}

#[test]
fn gaps_invalidate_only_the_affected_channel_including_on_heartbeats() -> TestResult {
    let mut receiver = seed()?;
    let other = receiver.book(OTHER).cloned();
    let report = receiver.receive(&packet(1, 12, vec![])?)?;
    assert_eq!(report.stale_books, [A, B]);
    assert_eq!(
        report
            .sequence_gap
            .map(|gap| (gap.channel, gap.expected, gap.received)),
        Some((1, 11, 12))
    );
    assert_eq!(receiver.book(OTHER).cloned(), other);
    assert_eq!(receiver.last_sequence(2), Some(50));
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Stale)
    );
    Ok(())
}

#[test]
fn wrapping_sequences_are_contiguous_but_duplicates_and_reordering_are_gaps() -> TestResult {
    let mut receiver = BookReceiver::new();
    receiver.receive(&packet(
        1,
        u32::MAX,
        vec![definition(42)?, level(42, 0, 100, true)?],
    )?)?;
    let wrapped = receiver.receive(&packet(1, 0, vec![])?)?;
    assert!(wrapped.sequence_gap.is_none());
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Live)
    );
    let duplicate = receiver.receive(&packet(1, 0, vec![])?)?;
    assert_eq!(duplicate.sequence_gap.map(|gap| gap.expected), Some(1));
    let reordered = receiver.receive(&packet(1, u32::MAX, vec![])?)?;
    assert_eq!(reordered.sequence_gap.map(|gap| gap.expected), Some(1));
    assert_eq!(receiver.last_sequence(1), Some(u32::MAX));
    Ok(())
}

#[test]
fn recovery_requires_clear_then_fresh_levels_and_last_and_cannot_leak_old_levels() -> TestResult {
    let mut receiver = seed()?;
    receiver.receive(&packet(1, 11, vec![level(42, 1, 90, false)?])?)?;
    let old = receiver.book(A).and_then(|book| book.snapshot()).cloned();
    receiver.receive(&packet(1, 13, vec![level(42, 0, 999, true)?])?)?;
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Stale)
    );
    assert_eq!(
        receiver.book(A).and_then(|book| book.snapshot()).cloned(),
        old
    );
    let clear = receiver.receive(&packet(1, 14, vec![Message::Clear(42)])?)?;
    assert!(clear.events.is_empty());
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Recovering)
    );
    let partial = receiver.receive(&packet(1, 15, vec![level(42, 2, 80, false)?])?)?;
    assert!(partial.events.is_empty());
    assert_eq!(
        receiver.book(A).and_then(|book| book.snapshot()).cloned(),
        old
    );
    let recovered = receiver.receive(&packet(1, 16, vec![level(42, 3, 70, true)?])?)?;
    assert_eq!(recovered.events.len(), 1);
    assert_eq!(
        recovered.events[0].snapshot.levels[0],
        Quaternion::default()
    );
    assert_eq!(
        recovered.events[0].snapshot.levels[1],
        Quaternion::default()
    );
    assert_eq!(recovered.events[0].snapshot.levels[2].bid(), Some((80, 5)));
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Live)
    );
    assert_eq!(
        receiver.book(B).map(|book| book.status()),
        Some(BookStatus::Stale)
    );
    Ok(())
}

#[test]
fn empty_book_recovery_uses_clear_and_all_zero_last_level() -> TestResult {
    let mut receiver = seed()?;
    let report = receiver.receive(&packet(
        1,
        12,
        vec![
            Message::Clear(42),
            Message::Level(BookLevel::new(42, 0, true, 0, Quaternion::default())?),
        ],
    )?)?;
    assert_eq!(report.stale_books, [A, B]);
    assert_eq!(report.events.len(), 1);
    assert!(
        report.events[0]
            .snapshot
            .levels
            .iter()
            .all(|value| *value == Quaternion::default())
    );
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Live)
    );
    Ok(())
}

#[test]
fn semantic_level_errors_do_not_discard_sibling_updates_or_sequence() -> TestResult {
    let mut malformed_position = raw_message(level(42, 0, 101, true)?)?;
    malformed_position[9] = 10;
    let mut malformed_flags = raw_message(level(42, 0, 101, true)?)?;
    malformed_flags[8] = 0x80;
    let malformed_varint = vec![
        18, b'L', 42, 0, 0, 0, 0, 0, 1, 0, 0xff, 0xff, 0xff, 0xff, 0x10, 1, 0, 1,
    ];
    let malformed_empty = vec![14, b'L', 42, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 1];
    let trailing_quat = vec![15, b'L', 42, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for (bad, reason) in [
        (malformed_position, LevelError::Position(10)),
        (malformed_flags, LevelError::Flags(0x80)),
        (malformed_varint, LevelError::Varint(0)),
        (malformed_empty, LevelError::EmptySide),
        (trailing_quat, LevelError::TrailingQuaternionBytes),
        (vec![4, b'L', 42, 0], LevelError::Length(4)),
        (
            vec![13, b'L', 42, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0],
            LevelError::Varint(3),
        ),
        (
            {
                let mut overlong = vec![31, b'L', 42, 0, 0, 0, 0, 0, 1, 0];
                overlong.extend([0x80; 21]);
                overlong
            },
            LevelError::Varint(0),
        ),
    ] {
        let mut receiver = seed()?;
        let old = receiver.book(A).and_then(|book| book.snapshot()).cloned();
        let mut body = raw_message(level(43, 1, 190, false)?)?;
        body.extend(bad);
        body.extend(raw_message(level(43, 2, 180, true)?)?);
        body.extend(raw_message(level(42, 0, 999, true)?)?);
        let report = receiver.receive(&raw_packet(11, 4, &body)?)?;
        assert_eq!(report.events.len(), 1);
        assert_eq!(report.events[0].key, B);
        assert_eq!(report.events[0].snapshot.levels[1].bid(), Some((190, 5)));
        assert_eq!(report.events[0].snapshot.levels[2].bid(), Some((180, 5)));
        assert_eq!(report.stale_books, [A]);
        assert_eq!(report.rejected_levels[0].reason, reason);
        assert_eq!(
            receiver.book(A).map(|book| book.status()),
            Some(BookStatus::Stale)
        );
        assert_eq!(
            receiver.book(A).and_then(|book| book.snapshot()).cloned(),
            old
        );
        assert_eq!(receiver.last_sequence(1), Some(11));
    }
    Ok(())
}

#[test]
fn semantic_failure_cancels_recovery_and_requires_another_clear() -> TestResult {
    let mut receiver = seed()?;
    receiver.receive(&packet(
        1,
        12,
        vec![Message::Clear(42), level(42, 0, 101, false)?],
    )?)?;
    let mut invalid = raw_message(level(42, 1, 90, true)?)?;
    invalid[9] = 10;
    receiver.receive(&raw_packet(13, 1, &invalid)?)?;
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Stale)
    );
    assert!(
        receiver
            .receive(&packet(1, 14, vec![level(42, 0, 102, true)?])?)?
            .events
            .is_empty()
    );
    let report = receiver.receive(&packet(
        1,
        15,
        vec![Message::Clear(42), level(42, 1, 90, true)?],
    )?)?;
    assert_eq!(report.events[0].snapshot.levels[0], Quaternion::default());
    Ok(())
}

#[test]
fn invalid_level_can_recover_later_in_the_same_structurally_valid_packet() -> TestResult {
    let mut receiver = seed()?;
    let mut body = raw_message(level(42, 0, 101, true)?)?;
    body[9] = 10;
    body.extend_from_within(..);
    body.extend(raw_message(Message::Clear(42))?);
    body.extend(raw_message(level(42, 1, 90, true)?)?);
    let report = receiver.receive(&raw_packet(11, 4, &body)?)?;
    assert_eq!(
        report.stale_books,
        [A],
        "repeated semantic errors invalidate a book only once per report"
    );
    assert_eq!(report.rejected_levels.len(), 2);
    assert_eq!(report.events.len(), 1);
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Live)
    );
    Ok(())
}

#[test]
fn undefined_instruments_are_ignored_even_for_semantically_invalid_levels() -> TestResult {
    let mut receiver = BookReceiver::new();
    let mut body = raw_message(level(42, 0, 101, true)?)?;
    body[9] = 255;
    body.extend(raw_message(Message::Clear(42))?);
    let report = receiver.receive(&raw_packet(7, 2, &body)?)?;
    assert!(report.events.is_empty());
    assert!(report.rejected_levels.is_empty());
    assert!(receiver.book(A).is_none());
    let later = receiver.receive(&packet(
        1,
        8,
        vec![level(42, 0, 999, true)?, definition(42)?],
    )?)?;
    assert!(later.events.is_empty());
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::AwaitingEvent)
    );
    assert!(receiver.book(A).and_then(|book| book.snapshot()).is_none());
    Ok(())
}

#[test]
fn identical_definitions_preserve_pending_events_changed_definitions_require_recovery() -> TestResult
{
    let mut receiver = seed()?;
    receiver.receive(&packet(1, 11, vec![level(42, 1, 90, false)?])?)?;
    let refreshed = receiver.receive(&packet(
        1,
        12,
        vec![definition(42)?, level(42, 2, 80, true)?],
    )?)?;
    assert_eq!(refreshed.events[0].snapshot.levels[1].bid(), Some((90, 5)));
    let changed = Message::Instrument(InstrumentDefinition::new(42, "NEW", -3, 10)?);
    let report = receiver.receive(&packet(
        1,
        13,
        vec![changed.clone(), level(42, 0, 999, true)?],
    )?)?;
    assert_eq!(report.stale_books, [A]);
    assert!(report.events.is_empty());
    assert_eq!(
        receiver.book(A).map(|book| book.definition().symbol()),
        Some(b"NEW     ")
    );
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Stale)
    );
    let recovered = receiver.receive(&packet(
        1,
        14,
        vec![Message::Clear(42), changed, level(42, 0, 900, true)?],
    )?)?;
    assert_eq!(recovered.events[0].snapshot.definition.price_exp(), -3);
    assert_eq!(
        recovered.events[0].snapshot.levels[1],
        Quaternion::default()
    );
    Ok(())
}

#[test]
fn event_timestamp_addition_is_widened_not_wrapped() -> TestResult {
    let mut receiver = BookReceiver::new();
    let bytes = Packet::new(
        Header {
            channel: 1,
            seq_num: 0,
            send_time: u64::MAX,
        },
        vec![
            definition(42)?,
            Message::Level(BookLevel::new(
                42,
                u32::MAX,
                true,
                0,
                Quaternion::default(),
            )?),
        ],
    )?
    .encode();
    let report = receiver.receive(&bytes)?;
    assert_eq!(
        report.events[0].snapshot.event_time_ns(),
        u128::from(u64::MAX) + u128::from(u32::MAX)
    );
    Ok(())
}

fn capture_frame(
    capture: &mut WireCapture,
    bytes: &[u8],
    bit_count: usize,
) -> Result<Option<Vec<u8>>, WireError> {
    assert!(
        capture
            .sample(WireSample {
                cs: false,
                sck: false,
                data: false
            })?
            .is_none()
    );
    for index in 0..bit_count {
        let data = bytes[index / 8] & (1 << (7 - index % 8)) != 0;
        assert!(
            capture
                .sample(WireSample {
                    cs: false,
                    sck: false,
                    data
                })?
                .is_none()
        );
        assert!(
            capture
                .sample(WireSample {
                    cs: false,
                    sck: true,
                    data
                })?
                .is_none()
        );
        assert!(
            capture
                .sample(WireSample {
                    cs: false,
                    sck: true,
                    data
                })?
                .is_none(),
            "repeated high samples must not clock extra bits"
        );
        assert!(
            capture
                .sample(WireSample {
                    cs: false,
                    sck: false,
                    data
                })?
                .is_none()
        );
    }
    capture.sample(WireSample {
        cs: true,
        sck: false,
        data: false,
    })
}

#[test]
fn mode_zero_capture_receives_msb_first_packets_and_resets_between_frames() -> TestResult {
    let mut capture = WireCapture::new();
    let mut receiver = BookReceiver::new();
    for (sequence, messages) in [
        (0, vec![definition(42)?, level(42, 0, 100, true)?]),
        (1, vec![]),
    ] {
        let bytes = packet(1, sequence, messages)?;
        let frame = capture_frame(&mut capture, &bytes, bytes.len() * 8)?;
        assert_eq!(frame.as_deref(), Some(bytes.as_slice()));
        if let Some(received) = frame {
            receiver.receive(&received)?;
        }
    }
    assert_eq!(
        receiver.book(A).map(|book| book.status()),
        Some(BookStatus::Live)
    );
    assert_eq!(receiver.last_sequence(1), Some(1));
    Ok(())
}

#[test]
fn mid_byte_cs_release_rejects_whole_frame_and_later_packet_reveals_gap() -> TestResult {
    let mut capture = WireCapture::default();
    let mut receiver = seed()?;
    let baseline = receiver.clone();
    let bytes = packet(1, 11, vec![level(42, 0, 999, true)?])?;
    for remaining in 1..8 {
        assert_eq!(
            capture_frame(&mut capture, &bytes, 16 * 8 + remaining),
            Err(WireError::PartialByte {
                bits: u8::try_from(remaining)?
            })
        );
        assert_eq!(receiver, baseline);
    }
    let next = packet(1, 12, vec![])?;
    let recovered = capture_frame(&mut capture, &next, next.len() * 8)?;
    if let Some(frame) = recovered {
        let report = receiver.receive(&frame)?;
        assert_eq!(report.sequence_gap.map(|gap| gap.expected), Some(11));
    } else {
        return Err("a complete CS-delimited frame must be produced".into());
    }
    Ok(())
}

#[test]
fn capture_bounds_storage_and_rejects_high_clock_boundaries_then_resynchronizes() -> TestResult {
    let mut capture = WireCapture::new();
    assert_eq!(
        capture_frame(&mut capture, &vec![0; 513], 513 * 8),
        Err(WireError::TooLong)
    );
    assert!(
        capture
            .sample(WireSample {
                cs: false,
                sck: true,
                data: false
            })?
            .is_none()
    );
    assert_eq!(
        capture.sample(WireSample {
            cs: true,
            sck: false,
            data: false
        }),
        Err(WireError::ClockHighBoundary)
    );
    assert!(
        capture
            .sample(WireSample {
                cs: false,
                sck: false,
                data: false
            })?
            .is_none()
    );
    assert_eq!(
        capture.sample(WireSample {
            cs: true,
            sck: true,
            data: false
        }),
        Err(WireError::ClockHighBoundary)
    );
    capture.sample(WireSample {
        cs: true,
        sck: false,
        data: false,
    })?;
    let heartbeat = packet(1, 0, vec![])?;
    assert_eq!(
        capture_frame(&mut capture, &heartbeat, heartbeat.len() * 8)?,
        Some(heartbeat)
    );
    Ok(())
}

#[test]
fn capture_preserves_invalid_level_for_receiver_local_semantic_policy() -> TestResult {
    let mut receiver = seed()?;
    let mut body = raw_message(level(42, 0, 101, true)?)?;
    body[9] = 10;
    body.extend(raw_message(level(43, 0, 202, true)?)?);
    let bytes = raw_packet(11, 2, &body)?;
    let mut capture = WireCapture::new();
    let frame = capture_frame(&mut capture, &bytes, bytes.len() * 8)?;
    if let Some(received) = frame {
        let report = receiver.receive(&received)?;
        assert_eq!(report.events[0].key, B);
        assert_eq!(report.stale_books, [A]);
    } else {
        return Err("a valid byte frame must reach the semantic receiver".into());
    }
    Ok(())
}
