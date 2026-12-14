// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-API checks against USB 3.2 Rev. 1.1 Tables 6-3 through 6-6 and 6-12.

use protocol_emulator::usb::superspeed::ordered_sets::{
    Gen1OrderedSet, Gen1TrainingEvent, Gen1TrainingReceiver, LinkConfiguration, OrderedSetError,
};
use protocol_emulator::usb::superspeed::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler,
    RunningDisparity, Symbol,
};

const COM: Symbol = Symbol::Control(ControlSymbol::K28_5);
const SKP: Symbol = Symbol::Control(ControlSymbol::K28_1);
const DISPARITIES: [RunningDisparity; 2] = [RunningDisparity::Negative, RunningDisparity::Positive];
const SETS: [Gen1OrderedSet; 4] = [
    Gen1OrderedSet::Tseq,
    Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0x08)),
    Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0x04)),
    Gen1OrderedSet::Skp,
];

fn send_set(
    receiver: &mut Gen1TrainingReceiver,
    encoder: &mut Encoder,
    scrambler: &mut Gen1Scrambler,
    ordered_set: Gen1OrderedSet,
) {
    let words = ordered_set.encode(encoder, scrambler);
    for (index, word) in words.iter().copied().enumerate() {
        let expected = if index + 1 == words.len() {
            Gen1TrainingEvent::OrderedSet(ordered_set)
        } else {
            Gen1TrainingEvent::Pending
        };
        assert_eq!(
            receiver.receive(word),
            Ok(expected),
            "{ordered_set:?} must produce exactly one event, on its final symbol (offset {index})"
        );
    }
    assert_eq!(
        receiver.running_disparity(),
        encoder.running_disparity(),
        "coding disparity must survive ordered-set boundaries"
    );
}

#[test]
fn tseq_layout_matches_table_6_3() {
    let mut expected = vec![COM];
    expected.extend(
        [
            0xff, 0x17, 0xc0, 0x14, 0xb2, 0xe7, 0x02, 0x82, 0x72, 0x6e, 0x28, 0xa6, 0xbe, 0x6d,
            0xbf,
        ]
        .map(Symbol::Data),
    );
    expected.extend([Symbol::Data(0x4a); 16]);
    assert_eq!(
        Gen1OrderedSet::Tseq.symbols(),
        expected,
        "TSEQ must contain COM, the 15 specified bytes and sixteen D10.2 symbols"
    );
}

#[test]
fn ts1_ts2_layouts_match_tables_6_4_and_6_5() {
    for (ordered_set, identifier) in [
        (
            Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0x08)),
            0x4a,
        ),
        (
            Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0x08)),
            0x45,
        ),
    ] {
        let mut expected = vec![COM; 4];
        expected.extend([Symbol::Data(0), Symbol::Data(0x08)]);
        expected.extend([Symbol::Data(identifier); 10]);
        assert_eq!(
            ordered_set.symbols(),
            expected,
            "TS1/TS2 must preserve all four commas, the reserved byte and all ten identifiers"
        );
    }
}

#[test]
fn skp_layout_uses_two_k28_1_symbols_not_k28_0() {
    assert_eq!(
        Gen1OrderedSet::Skp.symbols(),
        [SKP, SKP],
        "Table 6-12 defines a two-K28.1 SKP ordered set"
    );
}

#[test]
fn all_link_configuration_bytes_are_preserved_but_invalid_controls_are_ignored() {
    for bits in u8::MIN..=u8::MAX {
        let configuration = LinkConfiguration::from_bits(bits);
        assert_eq!(
            configuration.bits(),
            bits,
            "raw configuration is wire evidence"
        );
        let conflicting = bits & 1 != 0 && bits & 4 != 0;
        let effective = if conflicting { 0 } else { bits & 0b0011_1101 };
        assert_eq!(
            configuration.effective_bits(),
            effective,
            "Reset+Loopback must suppress every control bit, and reserved bits must be ignored"
        );
        for ordered_set in [
            Gen1OrderedSet::Ts1(configuration),
            Gen1OrderedSet::Ts2(configuration),
        ] {
            assert_eq!(
                Gen1OrderedSet::decode(&ordered_set.symbols()),
                Ok(ordered_set),
                "parsing must preserve raw configuration for inspection and wire encoding"
            );
        }
    }
    assert_eq!(
        LinkConfiguration::default().bits(),
        0,
        "default means normal training"
    );
}

#[test]
fn each_ordered_set_round_trips_through_the_existing_coding_primitives() {
    for disparity in DISPARITIES {
        let mut encoder = Encoder::new(disparity);
        let mut scrambler = Gen1Scrambler::new();
        let mut receiver = Gen1TrainingReceiver::new(disparity);
        for ordered_set in SETS {
            send_set(&mut receiver, &mut encoder, &mut scrambler, ordered_set);
            assert_eq!(
                receiver.finish(),
                Ok(()),
                "complete sets must finish cleanly"
            );
        }
    }
}

#[test]
fn encoder_bypasses_training_data_and_retains_scrambler_state_for_normal_traffic() {
    for disparity in DISPARITIES {
        for ordered_set in SETS {
            let mut encoder = Encoder::new(disparity);
            let mut decoder = Decoder::new(disparity);
            let mut actual_scrambler = Gen1Scrambler::new();
            let mut expected_scrambler = Gen1Scrambler::new();
            for _ in 0..3 {
                actual_scrambler.process(Symbol::Data(0x81), Gen1Context::Normal);
                expected_scrambler.process(Symbol::Data(0x81), Gen1Context::Normal);
            }
            let encoded = ordered_set.encode(&mut encoder, &mut actual_scrambler);
            for (word, expected_symbol) in encoded.into_iter().zip(ordered_set.symbols()) {
                assert_eq!(
                    decoder.decode(word),
                    Ok(expected_symbol),
                    "training bytes must not scramble"
                );
                expected_scrambler.process(expected_symbol, Gen1Context::Training);
            }
            for byte in 0..16 {
                assert_eq!(
                    actual_scrambler.process(Symbol::Data(byte), Gen1Context::Normal),
                    expected_scrambler.process(Symbol::Data(byte), Gen1Context::Normal),
                    "ordered-set encoding must leave the LFSR ready for subsequent ordinary traffic"
                );
            }
        }
    }
}

#[test]
fn every_layout_position_rejects_a_wrong_control_symbol() {
    let wrong = Symbol::Control(ControlSymbol::K28_7);
    for ordered_set in SETS {
        let valid = ordered_set.symbols();
        for index in 0..valid.len() {
            let mut corrupted = valid.clone();
            corrupted[index] = wrong;
            assert_eq!(
                Gen1OrderedSet::decode(&corrupted),
                Err(OrderedSetError::InvalidSymbol {
                    index,
                    symbol: wrong
                }),
                "{ordered_set:?} must validate offset {index}, not just recognize its prefix"
            );
        }
    }
}

#[test]
fn decoder_accepts_every_reserved_byte_and_transmits_it_as_zero() {
    for ordered_set in [SETS[1], SETS[2]] {
        for reserved in u8::MIN..=u8::MAX {
            let mut received = ordered_set.symbols();
            received[4] = Symbol::Data(reserved);
            let decoded = Gen1OrderedSet::decode(&received)
                .expect("a reserved data byte must be ignored on reception");
            assert_eq!(
                decoded, ordered_set,
                "symbol 4 must not change the parsed set"
            );

            let mut encoder = Encoder::new(RunningDisparity::Negative);
            let mut scrambler = Gen1Scrambler::new();
            let mut decoder = Decoder::new(RunningDisparity::Negative);
            let transmitted: Vec<_> = decoded
                .encode(&mut encoder, &mut scrambler)
                .into_iter()
                .map(|word| {
                    decoder
                        .decode(word)
                        .expect("transmitted set must be valid 8b/10b")
                })
                .collect();
            assert_eq!(
                transmitted,
                ordered_set.symbols(),
                "retransmission must clear the ignored reserved byte without changing other symbols"
            );
            assert_eq!(
                transmitted[4],
                Symbol::Data(0),
                "transmit symbol 4 must always be zero"
            );
        }
    }
}

#[test]
fn reserved_byte_changes_do_not_interrupt_consecutive_training() {
    for disparity in DISPARITIES {
        for ordered_set in [SETS[1], SETS[2]] {
            let mut encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = Gen1TrainingReceiver::new(disparity);
            for reserved in u8::MIN..=u8::MAX {
                let mut symbols = ordered_set.symbols();
                symbols[4] = Symbol::Data(reserved);
                for (index, symbol) in symbols.into_iter().enumerate() {
                    let expected = if index == 15 {
                        Gen1TrainingEvent::OrderedSet(ordered_set)
                    } else {
                        Gen1TrainingEvent::Pending
                    };
                    assert_eq!(
                        receiver.receive(encoder.encode(symbol)),
                        Ok(expected),
                        "reserved byte {reserved:#04x} must not invalidate a training set"
                    );
                }
                send_set(
                    &mut receiver,
                    &mut encoder,
                    &mut scrambler,
                    Gen1OrderedSet::Skp,
                );
                assert_eq!(
                    receiver.consecutive_training_sets(),
                    reserved.saturating_add(1).min(8),
                    "symbol 4 and intervening SKP must not reset the training run"
                );
                assert_eq!(
                    receiver.active_handshake_complete(),
                    reserved >= 7,
                    "eight sets must complete the handshake regardless of reserved bytes"
                );
            }
            assert_eq!(
                receiver.finish(),
                Ok(()),
                "all received sets must be complete"
            );
        }
    }
}

#[test]
fn reserved_configuration_bits_are_preserved_but_ignored_for_training_comparisons() {
    for disparity in DISPARITIES {
        for ts2 in [false, true] {
            let mut encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = Gen1TrainingReceiver::new(disparity);
            for (count, reserved) in [0, 0x02, 0x40, 0x42, 0x80, 0x82, 0xc0, 0xc2]
                .into_iter()
                .enumerate()
            {
                let configuration = LinkConfiguration::from_bits(0x08 | reserved);
                let ordered_set = if ts2 {
                    Gen1OrderedSet::Ts2(configuration)
                } else {
                    Gen1OrderedSet::Ts1(configuration)
                };
                send_set(&mut receiver, &mut encoder, &mut scrambler, ordered_set);
                assert_eq!(
                    usize::from(receiver.consecutive_training_sets()),
                    count + 1,
                    "reserved configuration bits must not affect identical-set detection"
                );
            }
            assert!(
                receiver.active_handshake_complete(),
                "eight sets differing only in reserved configuration bits must complete the handshake"
            );
        }
    }
}

#[test]
fn reserved_symbol_still_rejects_control_characters_and_clears_the_training_run() {
    for ordered_set in [SETS[1], SETS[2]] {
        for wrong in [COM, SKP, Symbol::Control(ControlSymbol::K28_7)] {
            let mut encoder = Encoder::new(RunningDisparity::Negative);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
            for _ in 0..7 {
                send_set(&mut receiver, &mut encoder, &mut scrambler, ordered_set);
            }
            let mut symbols = ordered_set.symbols();
            symbols[4] = wrong;
            assert_eq!(
                Gen1OrderedSet::decode(&symbols),
                Err(OrderedSetError::InvalidSymbol {
                    index: 4,
                    symbol: wrong
                }),
                "ignoring a reserved byte must not permit a K-symbol in its place"
            );
            for symbol in symbols.into_iter().take(4) {
                assert_eq!(
                    receiver.receive(encoder.encode(symbol)),
                    Ok(Gen1TrainingEvent::Pending),
                    "the four commas must remain a valid prefix"
                );
            }
            assert_eq!(
                receiver.receive(encoder.encode(wrong)),
                Err(OrderedSetError::InvalidSymbol {
                    index: 4,
                    symbol: wrong
                }),
                "streaming reception must also reject a K-symbol in reserved symbol 4"
            );
            assert_eq!(
                receiver.consecutive_training_sets(),
                0,
                "a wrong symbol type must interrupt the run"
            );
            assert!(
                !receiver.active_handshake_complete(),
                "seven sets plus a malformed set must not complete the handshake"
            );
        }
    }
}

#[test]
fn decoder_rejects_nonexact_lengths() {
    for length in 0..=40 {
        if !matches!(length, 2 | 16 | 32) {
            assert_eq!(
                Gen1OrderedSet::decode(&vec![COM; length]),
                Err(OrderedSetError::InvalidLength(length)),
                "a frame must have one of the exact supported lengths"
            );
        }
    }
    for length in [2, 16] {
        assert_eq!(
            Gen1OrderedSet::decode(&Gen1OrderedSet::Tseq.symbols()[..length]),
            Err(OrderedSetError::InvalidLength(length)),
            "a valid TSEQ prefix must not be accepted as a shorter ordered set"
        );
    }
}

#[test]
fn decoder_rejects_trailing_sets_and_mixed_identifiers() {
    let mut doubled = Gen1OrderedSet::Ts1(LinkConfiguration::default()).symbols();
    doubled.extend(Gen1OrderedSet::Ts2(LinkConfiguration::default()).symbols());
    assert_eq!(
        Gen1OrderedSet::decode(&doubled),
        Err(OrderedSetError::InvalidSymbol {
            index: 16,
            symbol: COM
        }),
        "a slice parser must not silently consume only its first set"
    );
    for (ordered_set, symbol) in [(SETS[1], Symbol::Data(0x45)), (SETS[2], Symbol::Data(0x4a))] {
        let index = 15;
        let mut corrupted = ordered_set.symbols();
        corrupted[index] = symbol;
        assert_eq!(
            Gen1OrderedSet::decode(&corrupted),
            Err(OrderedSetError::InvalidSymbol { index, symbol }),
            "the final identifier must still match the ordered-set kind"
        );
    }
}

#[test]
fn data_bytes_cannot_impersonate_control_symbols() {
    for (symbols, index) in [
        (vec![Symbol::Data(0xbc); 16], 0),
        (vec![SKP, Symbol::Data(0x3c)], 1),
    ] {
        assert_eq!(
            Gen1OrderedSet::decode(&symbols),
            Err(OrderedSetError::InvalidSymbol {
                index,
                symbol: symbols[index]
            }),
            "data and control symbol identity must not be collapsed to an eight-bit value"
        );
    }
}

#[test]
fn active_handshake_requires_eight_complete_identical_sets_and_saturates() {
    for disparity in DISPARITIES {
        for ordered_set in [SETS[1], SETS[2]] {
            let mut encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = Gen1TrainingReceiver::new(disparity);
            for count in 1_u8..=20 {
                send_set(&mut receiver, &mut encoder, &mut scrambler, ordered_set);
                assert_eq!(
                    receiver.consecutive_training_sets(),
                    count.min(8),
                    "only whole sets count"
                );
                assert_eq!(
                    receiver.active_handshake_complete(),
                    count >= 8,
                    "seven is not sufficient"
                );
            }
            assert_eq!(
                receiver.finish(),
                Ok(()),
                "finishing must preserve a complete handshake"
            );
            assert!(
                receiver.active_handshake_complete(),
                "finish must not discard completed evidence"
            );
        }
    }
}

#[test]
fn skp_between_sets_preserves_the_active_handshake_run() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let mut scrambler = Gen1Scrambler::new();
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
    for count in 1..=8 {
        send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[1]);
        for _ in 0..3 {
            send_set(
                &mut receiver,
                &mut encoder,
                &mut scrambler,
                Gen1OrderedSet::Skp,
            );
        }
        assert_eq!(
            receiver.consecutive_training_sets(),
            count,
            "complete SKP sets are not interruptions"
        );
    }
    assert!(
        receiver.active_handshake_complete(),
        "SKP spacing must not prevent handshake recognition"
    );
}

#[test]
fn ordered_set_kind_or_defined_configuration_changes_restart_the_run() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let mut scrambler = Gen1Scrambler::new();
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
    let initial = Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0));
    for replacement in [
        Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0)),
        Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0x01)),
        Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0x08)),
        Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0x05)),
    ] {
        for _ in 0..7 {
            send_set(&mut receiver, &mut encoder, &mut scrambler, initial);
        }
        send_set(&mut receiver, &mut encoder, &mut scrambler, replacement);
        assert_eq!(
            receiver.consecutive_training_sets(),
            1,
            "identical means kind and defined configuration bits match, even if controls conflict"
        );
        assert!(
            !receiver.active_handshake_complete(),
            "different sets cannot combine into a handshake"
        );
    }
}

#[test]
fn ordinary_traffic_and_tseq_break_the_training_run() {
    let mut encoder = Encoder::new(RunningDisparity::Positive);
    let mut scrambler = Gen1Scrambler::new();
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Positive);
    for other in [Symbol::Data(0), Symbol::Control(ControlSymbol::K28_0)] {
        send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[1]);
        assert_eq!(
            receiver.receive(encoder.encode(other)),
            Ok(Gen1TrainingEvent::Other(other)),
            "unrelated traffic must be surfaced"
        );
        assert_eq!(
            receiver.consecutive_training_sets(),
            0,
            "unrelated traffic interrupts the run"
        );
    }
    send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[1]);
    send_set(
        &mut receiver,
        &mut encoder,
        &mut scrambler,
        Gen1OrderedSet::Tseq,
    );
    assert_eq!(
        receiver.consecutive_training_sets(),
        0,
        "TSEQ is not a TS1/TS2 handshake set"
    );
}

#[test]
fn arbitrary_chunk_boundaries_do_not_finish_partial_sets() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let mut scrambler = Gen1Scrambler::new();
    let stream: Vec<_> = SETS
        .into_iter()
        .flat_map(|ordered_set| ordered_set.encode(&mut encoder, &mut scrambler))
        .collect();
    for chunk_size in 1..=stream.len() {
        let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
        let mut received = Vec::new();
        for chunk in stream.chunks(chunk_size) {
            for word in chunk {
                match receiver
                    .receive(*word)
                    .expect("valid stream must decode at every chunk boundary")
                {
                    Gen1TrainingEvent::OrderedSet(ordered_set) => received.push(ordered_set),
                    other => assert_eq!(
                        other,
                        Gen1TrainingEvent::Pending,
                        "an ordered-set-only stream must not produce unrelated traffic"
                    ),
                }
            }
        }
        assert_eq!(
            received, SETS,
            "each layout must complete exactly once for chunk size {chunk_size}"
        );
        assert_eq!(receiver.finish(), Ok(()), "the entire stream is complete");
    }
}

#[test]
fn every_truncated_prefix_is_reported_and_discarded() {
    for ordered_set in SETS {
        for length in 1..ordered_set.symbol_count() {
            let mut encoder = Encoder::new(RunningDisparity::Negative);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
            send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[1]);
            for symbol in ordered_set.symbols().into_iter().take(length) {
                assert_eq!(
                    receiver.receive(encoder.encode(symbol)),
                    Ok(Gen1TrainingEvent::Pending),
                    "prefix must remain pending"
                );
            }
            let expected = if ordered_set == Gen1OrderedSet::Tseq && length == 1 {
                16
            } else {
                ordered_set.symbol_count()
            };
            assert_eq!(
                receiver.finish(),
                Err(OrderedSetError::Truncated {
                    received: length,
                    expected
                }),
                "finish must report the shortest remaining layout length"
            );
            assert_eq!(
                receiver.consecutive_training_sets(),
                0,
                "truncation discards prior training evidence"
            );
            assert_eq!(
                receiver.finish(),
                Ok(()),
                "failed finish must drain the partial frame"
            );
            send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[2]);
            assert_eq!(
                receiver.consecutive_training_sets(),
                1,
                "the parser must accept a new set after truncation"
            );
        }
    }
}

#[test]
fn malformed_identifier_reports_its_offset_and_recovers_at_the_next_set() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let mut scrambler = Gen1Scrambler::new();
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
    send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[1]);
    for symbol in SETS[1].symbols().into_iter().take(15) {
        assert_eq!(
            receiver.receive(encoder.encode(symbol)),
            Ok(Gen1TrainingEvent::Pending),
            "the damaged set still has a valid prefix"
        );
    }
    let wrong = Symbol::Data(0x45);
    assert_eq!(
        receiver.receive(encoder.encode(wrong)),
        Err(OrderedSetError::InvalidSymbol {
            index: 15,
            symbol: wrong
        }),
        "the final identifier must not escape validation"
    );
    assert_eq!(
        receiver.consecutive_training_sets(),
        0,
        "malformed sets interrupt the run"
    );
    send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[2]);
}

#[test]
fn a_new_comma_prefix_resynchronizes_an_interrupted_training_set() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
    for symbol in SETS[1].symbols().into_iter().take(9) {
        assert_eq!(
            receiver.receive(encoder.encode(symbol)),
            Ok(Gen1TrainingEvent::Pending),
            "original prefix must buffer"
        );
    }
    let replacement = SETS[2].symbols();
    assert_eq!(
        receiver.receive(encoder.encode(replacement[0])),
        Err(OrderedSetError::InvalidSymbol {
            index: 9,
            symbol: COM
        }),
        "the new COM must report the interrupted old layout"
    );
    for (index, symbol) in replacement.into_iter().enumerate().skip(1) {
        let expected = if index == 15 {
            Gen1TrainingEvent::OrderedSet(SETS[2])
        } else {
            Gen1TrainingEvent::Pending
        };
        assert_eq!(
            receiver.receive(encoder.encode(symbol)),
            Ok(expected),
            "the offending COM must be retained for the new set"
        );
    }
    assert_eq!(
        receiver.consecutive_training_sets(),
        1,
        "only the replacement set counts"
    );
}

#[test]
fn receiver_recovers_when_a_new_set_overlaps_an_interrupted_comma_prefix() {
    for disparity in DISPARITIES {
        for extra_commas in 1..=12 {
            let mut encoder = Encoder::new(disparity);
            let mut receiver = Gen1TrainingReceiver::new(disparity);
            let symbols = std::iter::repeat_n(COM, extra_commas).chain(SETS[2].symbols());
            let events: Vec<_> = symbols
                .map(|symbol| receiver.receive(encoder.encode(symbol)))
                .collect();
            assert_eq!(
                events.last(),
                Some(&Ok(Gen1TrainingEvent::OrderedSet(SETS[2]))),
                "the final four commas must resynchronize even after {extra_commas} extra commas"
            );
            for event in &events[..events.len() - 1] {
                if *event != Ok(Gen1TrainingEvent::Pending) {
                    assert_eq!(
                        *event,
                        Err(OrderedSetError::InvalidSymbol {
                            index: 4,
                            symbol: COM
                        }),
                        "each excess comma must report a layout error, not silently disappear"
                    );
                }
            }
            assert_eq!(
                receiver.consecutive_training_sets(),
                1,
                "only the intact set counts"
            );
        }
    }
}

#[test]
fn reset_discards_a_completed_handshake_and_accepts_a_new_disparity() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let mut scrambler = Gen1Scrambler::new();
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
    for _ in 0..8 {
        send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[1]);
    }
    assert!(
        receiver.active_handshake_complete(),
        "precondition: the old link is trained"
    );
    receiver.reset(RunningDisparity::Positive);
    assert!(
        !receiver.active_handshake_complete(),
        "new symbol lock must not reuse a past handshake"
    );
    assert_eq!(
        receiver.consecutive_training_sets(),
        0,
        "reset must clear the completed run"
    );
    let mut new_encoder = Encoder::new(RunningDisparity::Positive);
    send_set(&mut receiver, &mut new_encoder, &mut scrambler, SETS[2]);
    assert_eq!(
        receiver.consecutive_training_sets(),
        1,
        "new link starts with a fresh run"
    );
}

#[test]
fn skp_inside_training_is_an_error_even_when_the_skp_pair_is_valid() {
    let mut encoder = Encoder::new(RunningDisparity::Positive);
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Positive);
    for symbol in SETS[1].symbols().into_iter().take(8) {
        assert_eq!(
            receiver.receive(encoder.encode(symbol)),
            Ok(Gen1TrainingEvent::Pending),
            "prefix must buffer before illegal SKP"
        );
    }
    assert_eq!(
        receiver.receive(encoder.encode(SKP)),
        Err(OrderedSetError::InvalidSymbol {
            index: 8,
            symbol: SKP
        }),
        "SKP is legal between sets, not inside them"
    );
    assert_eq!(
        receiver.receive(encoder.encode(SKP)),
        Ok(Gen1TrainingEvent::OrderedSet(Gen1OrderedSet::Skp)),
        "a fresh SKP pair may resynchronize parsing"
    );
    assert_eq!(
        receiver.consecutive_training_sets(),
        0,
        "the interrupted set must not count"
    );
}

#[test]
fn coding_error_keeps_disparity_but_clears_partial_set_and_run() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let mut scrambler = Gen1Scrambler::new();
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
    send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[1]);
    assert_eq!(
        receiver.receive(encoder.encode(COM)),
        Ok(Gen1TrainingEvent::Pending),
        "prefix must exist before injected code error"
    );
    let before = receiver.running_disparity();
    assert_eq!(
        receiver.receive(CodeWord10::new(0).expect("zero fits ten bits")),
        Err(OrderedSetError::Codec(CodecError::InvalidCodeWord(0))),
        "8b/10b errors must retain their typed cause"
    );
    assert_eq!(
        receiver.running_disparity(),
        before,
        "an invalid code group must not advance disparity"
    );
    assert_eq!(
        receiver.consecutive_training_sets(),
        0,
        "a code error breaks the handshake run"
    );
    assert_eq!(
        receiver.finish(),
        Ok(()),
        "a code error must drain buffered symbols"
    );
    send_set(&mut receiver, &mut encoder, &mut scrambler, SETS[2]);
}

#[test]
fn disparity_errors_are_typed_and_reset_reestablishes_symbol_lock() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let word = encoder.encode(COM);
    let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Positive);
    let error = receiver
        .receive(word)
        .expect_err("wrong initial disparity must reject COM");
    assert_eq!(
        error,
        OrderedSetError::Codec(CodecError::RunningDisparityMismatch {
            codeword: word.get(),
            expected: RunningDisparity::Positive
        }),
        "the underlying mismatch must remain inspectable"
    );
    assert!(
        std::error::Error::source(&error).is_some(),
        "wrapped coding errors must preserve the source chain"
    );
    assert_eq!(
        receiver.running_disparity(),
        RunningDisparity::Positive,
        "a mismatch must not mutate disparity"
    );
    receiver.reset(RunningDisparity::Negative);
    assert_eq!(
        receiver.consecutive_training_sets(),
        0,
        "reset must clear training history"
    );
    assert_eq!(
        receiver.receive(word),
        Ok(Gen1TrainingEvent::Pending),
        "newly acquired disparity must be used"
    );
    receiver.reset(RunningDisparity::Positive);
    assert_eq!(
        receiver.finish(),
        Ok(()),
        "reset must discard a partial set"
    );
    let mut fresh_encoder = Encoder::new(RunningDisparity::Positive);
    send_set(
        &mut receiver,
        &mut fresh_encoder,
        &mut Gen1Scrambler::new(),
        SETS[1],
    );
}
