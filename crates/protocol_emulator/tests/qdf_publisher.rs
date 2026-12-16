// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Publisher contracts through production APIs, including the real Brick serializer model.

// Setup failures are assertions, as permitted by the Rust rules.
#![allow(clippy::expect_used)]

use std::time::Duration;

use protocol_emulator::brick::Brick;
use protocol_emulator::qdf::{
    BookKey, BookReceiver, BookStatus, HEARTBEAT_INTERVAL, InstrumentDefinition, Message, Packet,
    Publisher, PublisherError, Quaternion, REFRESH_INTERVAL, WireCapture, WireSample,
};
use protocol_emulator::qdf_firmware::{
    QDF_TX_ACCEPTED, QDF_TX_READY, QDF_TX_REQUEST_PIN, QDF_TX_STATUS_ADDRESS, QdfTxPacket,
    compile_qdf_transmitter,
};

fn definition(id: u16) -> InstrumentDefinition {
    InstrumentDefinition::new(id, "ACME", -2, 100).expect("definition must be valid")
}

fn full_book(wide: bool) -> [Quaternion; 10] {
    std::array::from_fn(|index| {
        let depth = u32::try_from(index).expect("ten levels fit u32");
        let base = if wide { u32::MAX - 20 } else { 1_000_000 };
        let quantity = if wide || index == 0 { u32::MAX } else { 1 };
        Quaternion::new(base - depth, quantity, base + 2 * depth, quantity)
            .expect("both sides are present")
    })
}

fn poll(publisher: &mut Publisher, seconds: u64) -> Packet {
    publisher
        .poll(Duration::from_secs(seconds), seconds * 1_000_000_000)
        .expect("time is monotonic")
        .expect("packet is due")
}

fn instrument_ids(packet: &Packet) -> Vec<u16> {
    packet
        .messages()
        .iter()
        .filter_map(|message| match message {
            Message::Instrument(definition) => Some(definition.instrument_id()),
            _ => None,
        })
        .collect()
}

// Independent bit-wise polynomial division, not the production CRC function.
fn verify_packet(packet: &Packet) -> Vec<u8> {
    let bytes = packet.encode();
    assert!((18..=512).contains(&bytes.len()), "every packet is bounded");
    assert_eq!(
        usize::from(u16::from_le_bytes([bytes[0], bytes[1]])),
        bytes.len(),
        "exact PacketLen"
    );
    assert_eq!(
        usize::from(bytes[2]),
        packet.messages().len(),
        "exact MsgCount"
    );
    let mut remainder = 0xffff_u32;
    for byte in &bytes[..bytes.len() - 2] {
        for shift in (0..8).rev() {
            let feedback = (remainder >> 15) ^ u32::from((byte >> shift) & 1);
            remainder = (remainder << 1) & 0xffff;
            if feedback != 0 {
                remainder ^= 0x1021;
            }
        }
    }
    assert_eq!(
        u32::from(u16::from_le_bytes([
            bytes[bytes.len() - 2],
            bytes[bytes.len() - 1]
        ])),
        remainder,
        "CRC must cover all preceding bytes, little endian"
    );
    assert_eq!(
        Packet::decode(&bytes).expect("each message fits the packet"),
        *packet,
        "canonical packet round trip"
    );
    bytes
}

#[test]
fn idle_heartbeat_exact_boundary_wrap_and_utc_rollback() {
    assert_eq!(HEARTBEAT_INTERVAL, Duration::from_secs(1));
    assert_eq!(REFRESH_INTERVAL, Duration::from_secs(5));
    let mut publisher = Publisher::new(7, u32::MAX, Duration::ZERO);
    assert_eq!(publisher.next_deadline(), Duration::from_secs(1));
    assert_eq!(
        publisher
            .poll(Duration::from_nanos(999_999_999), u64::MAX)
            .expect("monotonic"),
        None,
        "no early heartbeat"
    );
    let first = publisher
        .poll(Duration::from_secs(1), u64::MAX)
        .expect("monotonic")
        .expect("heartbeat due");
    assert!(first.messages().is_empty(), "heartbeat is zero messages");
    assert_eq!(first.header().channel, 7);
    assert_eq!(first.header().seq_num, u32::MAX);
    verify_packet(&first);
    assert_eq!(
        publisher
            .poll(Duration::from_secs(1), 0)
            .expect("same monotonic time allowed"),
        None,
        "no heartbeat replay"
    );
    let wrapped = publisher
        .poll(Duration::from_secs(2), 0)
        .expect("UTC rollback is independent")
        .expect("next heartbeat");
    assert_eq!(
        wrapped.header().seq_num,
        0,
        "sequence wraps exactly once per packet"
    );
    assert_eq!(
        wrapped.header().send_time,
        0,
        "UTC midnight is retained as supplied"
    );
    verify_packet(&wrapped);
    let late = poll(&mut publisher, 100);
    assert_eq!(
        late.header().seq_num,
        1,
        "late polling coalesces missed heartbeats"
    );
    assert_eq!(publisher.next_deadline(), Duration::from_secs(101));
    let mut other = Publisher::new(8, 42, Duration::ZERO);
    assert_eq!(
        poll(&mut other, 1).header().seq_num,
        42,
        "channels are independent"
    );
}

#[test]
fn regressing_clock_is_transactional_even_with_pending_packet() {
    let mut publisher = Publisher::new(1, 9, Duration::from_secs(10));
    publisher
        .set_book(definition(1), full_book(false))
        .expect("ordered");
    publisher
        .set_book(definition(2), full_book(true))
        .expect("ordered");
    let first = poll(&mut publisher, 10);
    assert_eq!(verify_packet(&first).len(), 512);
    assert_eq!(publisher.next_deadline(), Duration::from_secs(10));
    assert_eq!(
        publisher.poll(Duration::from_secs(9), 0),
        Err(PublisherError::ClockWentBackwards {
            previous: Duration::from_secs(10),
            now: Duration::from_secs(9)
        }),
        "failed poll must retain pending messages and sequence"
    );
    assert_eq!(publisher.next_deadline(), Duration::from_secs(10));
    let continuation = poll(&mut publisher, 10);
    assert_eq!(continuation.header().seq_num, 10);
    assert_eq!(
        continuation.messages().len(),
        1,
        "failed poll must not consume the final L"
    );
    assert_eq!(verify_packet(&continuation).len(), 48);
}

#[test]
fn refresh_deadline_is_independent_per_instrument_and_traffic_suppresses_heartbeat() {
    let mut publisher = Publisher::new(1, 0, Duration::ZERO);
    publisher
        .set_book(definition(1), [Quaternion::default(); 10])
        .expect("empty book");
    let initial = poll(&mut publisher, 0);
    assert_eq!(
        initial.messages().len(),
        3,
        "empty book still sends I,C,zero L0(last)"
    );
    assert!(
        matches!(initial.messages(), [Message::Instrument(_), Message::Clear(1), Message::Level(level)] if level.level() == 0 && level.last() && level.quaternion() == Quaternion::default())
    );
    poll(&mut publisher, 1);
    publisher
        .set_book(definition(2), [Quaternion::default(); 10])
        .expect("empty book");
    let inserted = poll(&mut publisher, 2);
    assert!(
        matches!(inserted.messages()[1], Message::Clear(2)),
        "new instrument outranks due heartbeat"
    );
    assert_eq!(
        publisher
            .poll(Duration::from_secs(2), 0)
            .expect("monotonic"),
        None
    );
    for second in 3..5 {
        assert!(poll(&mut publisher, second).messages().is_empty());
    }
    publisher
        .set_book(definition(1), [Quaternion::default(); 10])
        .expect("identical no-op");
    assert_eq!(
        publisher
            .poll(Duration::from_nanos(4_999_999_999), 0)
            .expect("monotonic"),
        None,
        "no early refresh or dirty no-op"
    );
    let refreshed = poll(&mut publisher, 5);
    assert!(
        matches!(refreshed.messages()[1], Message::Clear(1)),
        "instrument one keeps its own five second deadline"
    );
    assert_eq!(
        refreshed.messages().len(),
        3,
        "instrument two is not due yet"
    );
    assert!(poll(&mut publisher, 6).messages().is_empty());
    assert!(
        matches!(poll(&mut publisher, 7).messages()[1], Message::Clear(2)),
        "staggered deadline retained"
    );
    assert_eq!(
        poll(&mut publisher, 100).messages().len(),
        6,
        "late poll emits one refresh per instrument, not historical catch-up"
    );
}

#[test]
fn delayed_drain_anchors_each_instrument_to_its_emitted_definition() {
    let mut publisher = Publisher::new(1, 10, Duration::ZERO);
    publisher
        .set_book(definition(1), full_book(false))
        .expect("ordered");
    publisher
        .set_book(definition(2), full_book(true))
        .expect("ordered");
    publisher
        .set_book(definition(3), [Quaternion::default(); 10])
        .expect("empty book");
    let mut previous_definitions = std::collections::BTreeMap::new();
    let schedule: [(u64, &[u16], usize); 8] = [
        (0, &[1, 2], 512),
        (2, &[3], 80),
        (3, &[], 18),
        (4, &[], 18),
        (5, &[1, 2], 512),
        (5, &[], 48),
        (6, &[], 18),
        (7, &[3], 50),
    ];
    for (index, (seconds, expected_ids, expected_length)) in schedule.into_iter().enumerate() {
        let packet = poll(&mut publisher, seconds);
        assert_eq!(
            instrument_ids(&packet),
            expected_ids,
            "both definitions emitted at zero are due at five, despite the tail at two; the queued third definition starts its own interval at two"
        );
        assert_eq!(verify_packet(&packet).len(), expected_length);
        assert_eq!(
            packet.header().seq_num,
            10 + u32::try_from(index).expect("bounded packet count"),
            "delayed drain and heartbeats each consume exactly one sequence"
        );
        for id in instrument_ids(&packet) {
            if let Some(previous) = previous_definitions.insert(id, Duration::from_secs(seconds)) {
                assert!(
                    Duration::from_secs(seconds) - previous <= REFRESH_INTERVAL,
                    "serviced instrument {id} must emit its next I within five seconds of its previous I"
                );
            }
        }
        if seconds == 2 {
            assert_eq!(publisher.next_deadline(), Duration::from_secs(3));
            assert_eq!(
                publisher.poll(Duration::from_secs(1), u64::MAX),
                Err(PublisherError::ClockWentBackwards {
                    previous: Duration::from_secs(2),
                    now: Duration::from_secs(1),
                }),
                "rejected time must not change any instrument's emission anchor"
            );
            assert_eq!(publisher.next_deadline(), Duration::from_secs(3));
        }
        if seconds == 4 {
            assert_eq!(publisher.next_deadline(), Duration::from_secs(5));
            assert_eq!(
                publisher
                    .poll(Duration::from_nanos(4_999_999_999), 0)
                    .expect("monotonic"),
                None,
                "no early refresh before the I-based deadline"
            );
        }
    }
    assert_eq!(publisher.next_deadline(), Duration::from_secs(8));
    assert_eq!(
        publisher.poll(Duration::from_secs(7), 0).expect("drained"),
        None,
        "each serviced deadline produces one refresh, not a replay burst"
    );
}

#[test]
fn overdue_pending_tail_does_not_postpone_refresh_or_replay_timer_history() {
    let mut publisher = Publisher::new(1, 0, Duration::ZERO);
    publisher
        .set_book(definition(1), full_book(false))
        .expect("ordered");
    publisher
        .set_book(definition(2), full_book(true))
        .expect("ordered");
    let initial = poll(&mut publisher, 0);
    assert_eq!(instrument_ids(&initial), [1, 2]);
    assert_eq!(verify_packet(&initial).len(), 512);

    // The transport cannot drain its pending tail until after several deadlines.
    let delayed_tail = poll(&mut publisher, 20);
    assert!(
        instrument_ids(&delayed_tail).is_empty(),
        "finish the captured event before refreshing"
    );
    assert_eq!(verify_packet(&delayed_tail).len(), 48);
    assert_eq!(
        publisher.next_deadline(),
        Duration::from_secs(5),
        "late L must not move the overdue I-based deadline to twenty-five"
    );
    let current = poll(&mut publisher, 20);
    assert_eq!(
        instrument_ids(&current),
        [1, 2],
        "both overdue instruments refresh immediately when the transport is serviced again"
    );
    let current_tail = poll(&mut publisher, 20);
    assert!(instrument_ids(&current_tail).is_empty());
    for (expected_sequence, packet) in [initial, delayed_tail, current, current_tail]
        .iter()
        .enumerate()
    {
        verify_packet(packet);
        assert_eq!(
            packet.header().seq_num,
            u32::try_from(expected_sequence).expect("four packets")
        );
    }
    assert_eq!(
        publisher.poll(Duration::from_secs(20), 0).expect("drained"),
        None,
        "one current refresh replaces all missed timer ticks"
    );
    assert_eq!(publisher.next_deadline(), Duration::from_secs(21));
}

#[test]
fn invalid_order_rejects_whole_replacement_and_preserves_deadline() {
    let mut publisher = Publisher::new(1, 0, Duration::ZERO);
    let original = full_book(false);
    publisher
        .set_book(definition(1), original)
        .expect("ordered");
    poll(&mut publisher, 0);
    let deadline = publisher.next_deadline();
    let mut bad_bid = original;
    bad_bid[1] = original[0];
    assert_eq!(
        publisher.set_book(definition(1), bad_bid),
        Err(PublisherError::BidOrder { level: 1 })
    );
    let mut bad_ask = original;
    bad_ask[1] = Quaternion::new(999_999, 1, 1_000_000, 1).expect("present sides");
    assert_eq!(
        publisher.set_book(definition(1), bad_ask),
        Err(PublisherError::AskOrder { level: 1 })
    );
    assert_eq!(
        publisher.next_deadline(),
        deadline,
        "errors do not dirty a book"
    );
    let mut gap = [Quaternion::default(); 10];
    gap[0] = Quaternion::new(100, 1, 10, 1).expect("valid");
    gap[9] = Quaternion::new(101, 1, 10, 1).expect("valid");
    assert_eq!(
        publisher.set_book(definition(2), gap),
        Err(PublisherError::BidOrder { level: 9 }),
        "ordering is checked across empty positions"
    );
    let mut receiver = BookReceiver::new();
    receiver
        .receive(&verify_packet(&poll(&mut publisher, 5)))
        .expect("valid refresh");
    assert_eq!(
        receiver
            .book(BookKey {
                channel: 1,
                instrument_id: 1
            })
            .expect("defined")
            .snapshot()
            .expect("complete")
            .levels,
        original,
        "rejected replacements do not alter stored data"
    );
}

#[test]
fn sparse_sided_books_and_changed_definition_emit_complete_atomic_events() {
    let mut publisher = Publisher::new(3, 0, Duration::ZERO);
    let mut levels = [Quaternion::default(); 10];
    levels[2] = Quaternion::new(100, 1, 0, 0).expect("bid only");
    levels[9] = Quaternion::new(0, 0, 110, 1).expect("ask only");
    publisher
        .set_book(definition(8), levels)
        .expect("ordered sparse book");
    let initial = poll(&mut publisher, 0);
    assert_eq!(initial.messages().len(), 4, "send only two nonempty levels");
    assert!(
        matches!(initial.messages()[2], Message::Level(level) if level.level() == 2 && !level.last())
    );
    assert!(
        matches!(initial.messages()[3], Message::Level(level) if level.level() == 9 && level.last())
    );
    let mut receiver = BookReceiver::new();
    receiver
        .receive(&verify_packet(&initial))
        .expect("valid initial event");
    let changed = InstrumentDefinition::new(8, "CHANGED", -4, 1).expect("valid metadata");
    publisher
        .set_book(changed.clone(), levels)
        .expect("metadata update");
    let report = receiver
        .receive(&verify_packet(&poll(&mut publisher, 0)))
        .expect("changed definition recovers in same packet");
    assert_eq!(report.events.len(), 1);
    assert_eq!(report.events[0].snapshot.definition, changed);
    assert_eq!(report.events[0].snapshot.levels, levels);
    publisher
        .set_book(definition(8), [Quaternion::default(); 10])
        .expect("clear replacement");
    let cleared = receiver
        .receive(&verify_packet(&poll(&mut publisher, 0)))
        .expect("clear event");
    assert_eq!(
        cleared.events[0].snapshot.levels,
        [Quaternion::default(); 10]
    );
}

#[test]
fn replacement_during_drain_does_not_mix_old_and_new_snapshots() {
    let mut publisher = Publisher::new(1, 0, Duration::ZERO);
    publisher
        .set_book(definition(1), full_book(false))
        .expect("ordered");
    let old = full_book(true);
    publisher.set_book(definition(2), old).expect("ordered");
    let mut receiver = BookReceiver::new();
    let first = poll(&mut publisher, 0);
    receiver
        .receive(&verify_packet(&first))
        .expect("first packet");
    assert!(
        receiver
            .book(BookKey {
                channel: 1,
                instrument_id: 2
            })
            .expect("definition received")
            .snapshot()
            .is_none(),
        "partial event is not exposed"
    );
    publisher
        .set_book(definition(2), [Quaternion::default(); 10])
        .expect("queue new book");
    let old_end = poll(&mut publisher, 2);
    let report = receiver
        .receive(&verify_packet(&old_end))
        .expect("old snapshot completes");
    assert_eq!(
        report.events[0].snapshot.levels, old,
        "pending event was captured, not mutated"
    );
    assert_eq!(
        publisher.next_deadline(),
        Duration::from_secs(2),
        "new replacement is immediately due"
    );
    let new_end = poll(&mut publisher, 2);
    let update = receiver
        .receive(&verify_packet(&new_end))
        .expect("new snapshot completes separately");
    assert_eq!(
        update.events[0].snapshot.levels,
        [Quaternion::default(); 10]
    );
    assert_eq!(
        publisher.poll(Duration::from_secs(2), 0).expect("drained"),
        None
    );
    let refresh = poll(&mut publisher, 5);
    assert_eq!(
        refresh.messages().len(),
        12,
        "only instrument one is due; instrument two's replacement I was emitted at t=2"
    );
}

struct Serializer {
    brick: Brick,
    capture: WireCapture,
    frames: Vec<Vec<u8>>,
}

impl Serializer {
    fn new() -> Self {
        let mut brick = Brick::new();
        brick
            .load(&compile_qdf_transmitter().expect("firmware assembles"))
            .expect("real IMEM fits");
        for address in 5..32 {
            brick.set_word(address, 0xcafe_0000 | u32::from(address));
        }
        let mut result = Self {
            brick,
            capture: WireCapture::new(),
            frames: Vec::new(),
        };
        // Reset pins are not a QDF frame. Arm only after firmware establishes idle.
        for _ in 0..1000 {
            result.brick.step().expect("startup must not trap");
            if result.brick.pins_out() == 4 {
                return result;
            }
        }
        assert_eq!(
            result.brick.pins_out(),
            4,
            "firmware must establish CS-high idle"
        );
        result
    }

    fn step(&mut self) {
        self.brick.step().expect("serializer must not trap");
        let pins = self.brick.pins_out();
        assert_eq!(pins & 0xf8, 0, "only QDF outputs may be driven");
        if let Some(frame) = self
            .capture
            .sample(WireSample {
                cs: pins & 4 != 0,
                sck: pins & 2 != 0,
                data: pins & 1 != 0,
            })
            .expect("valid mode-0 edges")
        {
            self.frames.push(frame);
        }
    }

    fn wait(&mut self, status: u32) {
        for _ in 0..20_000 {
            self.step();
            if self.brick.word(QDF_TX_STATUS_ADDRESS) == status {
                return;
            }
        }
        assert_eq!(
            self.brick.word(QDF_TX_STATUS_ADDRESS),
            status,
            "bounded mailbox completion"
        );
    }

    fn send(&mut self, packet: &Packet) {
        let bytes = verify_packet(packet);
        let before = self.frames.len();
        for chunk in QdfTxPacket::new(&bytes).expect("valid envelope").chunks() {
            self.brick.set_pins_in(0);
            self.wait(QDF_TX_READY);
            for _ in 0..31 {
                self.step();
            }
            // Decode the actual TT host commands into physical halfwords, then
            // apply them to the Brick model. This is not a pin-level RTL host test.
            let mut cells = [0_u16; 8];
            assert_eq!(
                chunk.host_write_commands().len(),
                8,
                "eight physical writes"
            );
            for (index, command) in chunk.host_write_commands().enumerate() {
                assert_eq!(command >> 22, 1, "exactly 23 bits with write set");
                assert_eq!(
                    (command >> 16) & 63,
                    u32::try_from(index).expect("eight cells"),
                    "physical address order"
                );
                cells[index] = u16::try_from(command & 0xffff).expect("halfword payload");
            }
            for (address, pair) in (0..QDF_TX_STATUS_ADDRESS).zip(cells.chunks_exact(2)) {
                let word = u32::from(pair[0]) | (u32::from(pair[1]) << 16);
                assert_eq!(
                    word,
                    chunk.words()[usize::from(address)],
                    "host halfwords reconstruct exact mailbox word"
                );
                self.brick.set_word(address, word);
            }
            self.brick.set_pins_in(1 << QDF_TX_REQUEST_PIN);
            self.wait(QDF_TX_ACCEPTED);
            for _ in 0..17 {
                self.step();
            }
        }
        self.brick.set_pins_in(0);
        self.wait(QDF_TX_READY);
        assert_eq!(
            self.frames.len(),
            before + 1,
            "one CS frame per packet despite refills and held requests"
        );
        assert_eq!(
            self.frames.last().expect("captured"),
            &bytes,
            "scheduled packet survives actual serialization exactly"
        );
        for address in 5..32 {
            assert_eq!(
                self.brick.word(address),
                0xcafe_0000 | u32::from(address),
                "no packet or book storage beyond 20-byte mailbox"
            );
        }
    }
}

#[test]
fn scheduled_full_depth_multi_instrument_packets_use_host_storage_and_bounded_mailbox() {
    let mut publisher = Publisher::new(1, u32::MAX, Duration::ZERO);
    let narrow = full_book(false);
    let wide = full_book(true);
    publisher.set_book(definition(1), narrow).expect("ordered");
    publisher.set_book(definition(2), wide).expect("ordered");
    let mut serializer = Serializer::new();
    let mut receiver = BookReceiver::new();
    for (time, expected_lengths) in [(0, vec![512, 48]), (1, vec![18]), (5, vec![512, 48])] {
        let mut actual_lengths = Vec::new();
        while let Some(packet) = publisher
            .poll(Duration::from_secs(time), 42)
            .expect("monotonic")
        {
            serializer.send(&packet);
            let bytes = serializer.frames.last().expect("captured frame");
            actual_lengths.push(bytes.len());
            let report = receiver.receive(bytes).expect("wire frame is valid");
            assert_eq!(
                report.sequence_gap, None,
                "including MAX -> 0, no sequence gap"
            );
        }
        assert_eq!(
            actual_lengths, expected_lengths,
            "refresh and heartbeat packetization"
        );
        for (id, expected) in [(1, narrow), (2, wide)] {
            let book = receiver
                .book(BookKey {
                    channel: 1,
                    instrument_id: id,
                })
                .expect("instrument stored on HOST");
            assert_eq!(book.status(), BookStatus::Live);
            assert_eq!(
                book.snapshot().expect("complete ten levels").levels,
                expected
            );
        }
    }
    assert_eq!(
        serializer.frames[0].len().div_ceil(9),
        57,
        "512-byte packet requires 57 bounded submissions, not an enlarged SRAM"
    );
}

#[test]
fn lost_packet_stales_then_periodic_refresh_recovers_without_partial_publication() {
    let mut publisher = Publisher::new(1, 0, Duration::ZERO);
    publisher
        .set_book(definition(1), full_book(false))
        .expect("ordered");
    publisher
        .set_book(definition(2), full_book(true))
        .expect("ordered");
    let mut receiver = BookReceiver::new();
    receiver
        .receive(&verify_packet(&poll(&mut publisher, 0)))
        .expect("initial partial");
    receiver
        .receive(&verify_packet(&poll(&mut publisher, 0)))
        .expect("initial complete");
    let key = BookKey {
        channel: 1,
        instrument_id: 2,
    };
    let original = receiver
        .book(key)
        .expect("book")
        .snapshot()
        .expect("snapshot")
        .clone();
    let dropped = poll(&mut publisher, 1);
    assert!(dropped.messages().is_empty());
    let gap = receiver
        .receive(&verify_packet(&poll(&mut publisher, 2)))
        .expect("next heartbeat reveals loss");
    assert!(
        gap.sequence_gap.is_some(),
        "lost packet must surface as gap"
    );
    assert_eq!(
        receiver.book(key).expect("book").status(),
        BookStatus::Stale
    );
    let refresh_first = verify_packet(&poll(&mut publisher, 5));
    let mut corrupt = refresh_first.clone();
    corrupt[20] ^= 1;
    let before = receiver.clone();
    assert!(
        receiver.receive(&corrupt).is_err(),
        "CRC failure rejects all changes"
    );
    assert_eq!(
        receiver, before,
        "CRC rejection includes sequence and pending state"
    );
    receiver
        .receive(&refresh_first)
        .expect("correct refresh prefix");
    assert_eq!(
        receiver.book(key).expect("book").status(),
        BookStatus::Recovering
    );
    assert_eq!(
        receiver.book(key).expect("book").snapshot(),
        Some(&original),
        "old snapshot retained until last L"
    );
    receiver
        .receive(&verify_packet(&poll(&mut publisher, 5)))
        .expect("refresh completes");
    assert_eq!(receiver.book(key).expect("book").status(), BookStatus::Live);
}

#[test]
fn real_monotonic_event_loop_autonomously_sends_heartbeat_and_refresh() {
    let start = std::time::Instant::now();
    let mut publisher = Publisher::new(1, 0, Duration::ZERO);
    publisher
        .set_book(definition(1), full_book(false))
        .expect("ordered");
    let initial = publisher
        .poll(start.elapsed(), 0)
        .expect("monotonic")
        .expect("initial refresh");
    assert_eq!(initial.messages().len(), 12);
    let mut refreshed = false;
    while !refreshed {
        std::thread::sleep(publisher.next_deadline().saturating_sub(start.elapsed()));
        let elapsed = start.elapsed();
        while let Some(packet) = publisher.poll(elapsed, 0).expect("Instant cannot regress") {
            verify_packet(&packet);
            if !packet.messages().is_empty() {
                assert!(elapsed >= REFRESH_INTERVAL, "refresh cannot be early");
                refreshed = true;
            } else {
                assert!(elapsed >= HEARTBEAT_INTERVAL, "heartbeat cannot be early");
            }
        }
    }
}

#[test]
fn representable_time_limit_saturates_deadline_without_panicking() {
    let mut publisher = Publisher::new(1, 0, Duration::MAX);
    assert_eq!(publisher.next_deadline(), Duration::MAX);
    assert_eq!(publisher.poll(Duration::MAX, 0).expect("time equal"), None);
    publisher
        .set_book(definition(1), [Quaternion::default(); 10])
        .expect("empty");
    assert!(
        publisher
            .poll(Duration::MAX, 0)
            .expect("time equal")
            .is_some()
    );
    assert_eq!(publisher.next_deadline(), Duration::MAX);
}
