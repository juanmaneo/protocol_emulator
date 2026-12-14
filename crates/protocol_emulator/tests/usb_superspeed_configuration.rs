// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-API checks for USB 3.2 Rev. 1.1 Section 7.5.4.9.2 handshake accounting.

use protocol_emulator::usb::superspeed::configuration::Gen1ConfigurationHandshake;
use protocol_emulator::usb::superspeed::ordered_sets::{
    Gen1OrderedSet, Gen1TrainingEvent, Gen1TrainingReceiver, LinkConfiguration, OrderedSetError,
};
use protocol_emulator::usb::superspeed::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Scrambler, RunningDisparity,
    Symbol,
};

const DISPARITIES: [RunningDisparity; 2] = [RunningDisparity::Negative, RunningDisparity::Positive];
const COM: Symbol = Symbol::Control(ControlSymbol::K28_5);
const TS2: Gen1OrderedSet = Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0));

fn receive_set(
    handshake: &mut Gen1ConfigurationHandshake,
    encoder: &mut Encoder,
    ordered_set: Gen1OrderedSet,
) {
    for (index, word) in ordered_set
        .encode(encoder, &mut Gen1Scrambler::new())
        .into_iter()
        .enumerate()
    {
        let expected = if index + 1 == ordered_set.symbol_count() {
            Gen1TrainingEvent::OrderedSet(ordered_set)
        } else {
            Gen1TrainingEvent::Pending
        };
        assert_eq!(
            handshake.receive(word),
            Ok(expected),
            "{ordered_set:?} must surface the receiver event at offset {index}"
        );
    }
    assert_eq!(
        handshake.running_disparity(),
        encoder.running_disparity(),
        "the wrapper must retain the receiver's coding state"
    );
}

fn receive_ts2_sets(
    handshake: &mut Gen1ConfigurationHandshake,
    encoder: &mut Encoder,
    count: usize,
) {
    for _ in 0..count {
        receive_set(handshake, encoder, TS2);
    }
}

fn transmit_ts2_sets(handshake: &mut Gen1ConfigurationHandshake, count: usize) {
    for _ in 0..count {
        handshake.ts2_transmitted();
    }
}

fn assert_counts(handshake: &Gen1ConfigurationHandshake, received: u8, transmitted: u8) {
    assert_eq!(
        handshake.received_ts2_sets(),
        received,
        "only complete matching receive sets may count"
    );
    assert_eq!(
        handshake.transmitted_ts2_sets(),
        transmitted,
        "only completed sends in the qualifying receive window may count"
    );
    assert_eq!(
        handshake.ready_for_idle(),
        received == 8 && transmitted == 16,
        "both Configuration exit conditions must be satisfied"
    );
}

#[test]
fn a_new_handshake_has_no_evidence_or_peer_configuration() {
    for disparity in DISPARITIES {
        let mut handshake = Gen1ConfigurationHandshake::new(disparity);
        assert_counts(&handshake, 0, 0);
        assert_eq!(
            handshake.peer_configuration(),
            None,
            "no peer has qualified"
        );
        assert_eq!(
            handshake.running_disparity(),
            disparity,
            "entry must use the caller-established receive disparity"
        );
        assert_eq!(handshake.finish(), Ok(()), "an empty stream is complete");
    }
}

#[test]
fn seven_received_sets_are_insufficient_even_after_sixteen_sends() {
    for disparity in DISPARITIES {
        let mut handshake = Gen1ConfigurationHandshake::new(disparity);
        let mut encoder = Encoder::new(disparity);
        receive_ts2_sets(&mut handshake, &mut encoder, 7);
        transmit_ts2_sets(&mut handshake, 16);
        assert_counts(&handshake, 7, 16);
        assert_eq!(
            handshake.peer_configuration(),
            None,
            "seven sets do not qualify"
        );
        receive_set(&mut handshake, &mut encoder, TS2);
        assert_counts(&handshake, 8, 16);
        assert_eq!(
            handshake.peer_configuration(),
            Some(LinkConfiguration::default()),
            "qualification must retain the received controls"
        );
    }
}

#[test]
fn fifteen_sends_are_insufficient_even_after_eight_received_sets() {
    for disparity in DISPARITIES {
        let mut handshake = Gen1ConfigurationHandshake::new(disparity);
        let mut encoder = Encoder::new(disparity);
        receive_ts2_sets(&mut handshake, &mut encoder, 8);
        assert_counts(&handshake, 8, 0);
        transmit_ts2_sets(&mut handshake, 15);
        assert_counts(&handshake, 8, 15);
        handshake.ts2_transmitted();
        assert_counts(&handshake, 8, 16);
    }
}

#[test]
fn sends_before_the_first_complete_received_set_are_excluded() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    transmit_ts2_sets(&mut handshake, 32);
    let words = TS2.encode(&mut encoder, &mut Gen1Scrambler::new());
    for word in &words[..15] {
        assert_eq!(
            handshake.receive(*word),
            Ok(Gen1TrainingEvent::Pending),
            "a prefix must not start the transmit window"
        );
        handshake.ts2_transmitted();
        assert_counts(&handshake, 0, 0);
    }
    assert_eq!(
        handshake.receive(words[15]),
        Ok(Gen1TrainingEvent::OrderedSet(TS2)),
        "only the final received symbol starts the window"
    );
    assert_counts(&handshake, 1, 0);
    handshake.ts2_transmitted();
    assert_counts(&handshake, 1, 1);
}

#[test]
fn the_last_receive_and_send_can_complete_in_either_order() {
    for sends_before_last_receive in 0..=16 {
        let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
        let mut encoder = Encoder::new(RunningDisparity::Negative);
        receive_ts2_sets(&mut handshake, &mut encoder, 7);
        transmit_ts2_sets(&mut handshake, sends_before_last_receive);
        assert!(
            !handshake.ready_for_idle(),
            "seven receive sets are insufficient"
        );
        receive_set(&mut handshake, &mut encoder, TS2);
        assert_eq!(
            handshake.ready_for_idle(),
            sends_before_last_receive == 16,
            "qualification may complete on either kind of event"
        );
        transmit_ts2_sets(&mut handshake, 16 - sends_before_last_receive);
        assert_counts(&handshake, 8, 16);
    }
}

#[test]
fn encoding_and_partial_delivery_do_not_report_a_completed_send() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut incoming = Encoder::new(RunningDisparity::Negative);
    receive_ts2_sets(&mut handshake, &mut incoming, 8);
    transmit_ts2_sets(&mut handshake, 15);
    let mut outgoing = Encoder::new(RunningDisparity::Positive);
    let words = TS2.encode(&mut outgoing, &mut Gen1Scrambler::new());
    let mut peer = Decoder::new(RunningDisparity::Positive);
    for (index, word) in words.into_iter().enumerate() {
        assert_eq!(
            peer.decode(word),
            Ok(TS2.symbols()[index]),
            "the existing codec must generate the entire local TS2"
        );
        assert_counts(&handshake, 8, 15);
    }
    handshake.ts2_transmitted();
    assert_counts(&handshake, 8, 16);
}

#[test]
fn a_send_started_before_first_receive_is_counted_by_its_completion_order() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut outgoing = Encoder::new(RunningDisparity::Positive);
    let words = TS2.encode(&mut outgoing, &mut Gen1Scrambler::new());
    let mut peer = Decoder::new(RunningDisparity::Positive);
    for word in &words[..15] {
        peer.decode(*word)
            .expect("the partial outgoing set must decode");
    }
    let mut incoming = Encoder::new(RunningDisparity::Negative);
    receive_set(&mut handshake, &mut incoming, TS2);
    assert_counts(&handshake, 1, 0);
    peer.decode(words[15])
        .expect("the final outgoing symbol must decode");
    handshake.ts2_transmitted();
    assert_counts(&handshake, 1, 1);
}

#[test]
fn changed_defined_configuration_restarts_receive_and_transmit_credit() {
    for bits in [0x01, 0x04, 0x08, 0x10, 0x20, 0x05] {
        let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
        let mut encoder = Encoder::new(RunningDisparity::Negative);
        receive_ts2_sets(&mut handshake, &mut encoder, 7);
        transmit_ts2_sets(&mut handshake, 15);
        let replacement = Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(bits));
        receive_set(&mut handshake, &mut encoder, replacement);
        assert_counts(&handshake, 1, 0);
        for _ in 0..7 {
            receive_set(&mut handshake, &mut encoder, replacement);
        }
        transmit_ts2_sets(&mut handshake, 15);
        assert_counts(&handshake, 8, 15);
        handshake.ts2_transmitted();
        assert_counts(&handshake, 8, 16);
        assert_eq!(
            handshake.peer_configuration(),
            Some(LinkConfiguration::from_bits(bits)),
            "the new run, even with conflicting controls, supplies the raw peer configuration"
        );
    }
}

#[test]
fn ts1_tseq_and_ordinary_traffic_interrupt_unqualified_runs() {
    for interruption in [
        Some(Gen1OrderedSet::Ts1(LinkConfiguration::default())),
        Some(Gen1OrderedSet::Tseq),
        None,
    ] {
        let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
        let mut encoder = Encoder::new(RunningDisparity::Negative);
        receive_ts2_sets(&mut handshake, &mut encoder, 7);
        transmit_ts2_sets(&mut handshake, 15);
        if let Some(ordered_set) = interruption {
            receive_set(&mut handshake, &mut encoder, ordered_set);
        } else {
            assert_eq!(
                handshake.receive(encoder.encode(Symbol::Data(0))),
                Ok(Gen1TrainingEvent::Other(Symbol::Data(0))),
                "ordinary traffic must still be surfaced"
            );
        }
        assert_counts(&handshake, 0, 0);
        transmit_ts2_sets(&mut handshake, 16);
        receive_set(&mut handshake, &mut encoder, TS2);
        assert_counts(&handshake, 1, 0);
    }
}

#[test]
fn eight_ts1_sets_never_qualify_configuration() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    for _ in 0..8 {
        receive_set(
            &mut handshake,
            &mut encoder,
            Gen1OrderedSet::Ts1(LinkConfiguration::default()),
        );
        handshake.ts2_transmitted();
    }
    assert_counts(&handshake, 0, 0);
    receive_set(&mut handshake, &mut encoder, TS2);
    assert_counts(&handshake, 1, 0);
}

#[test]
fn skp_preserves_the_receive_run_and_transmit_window_without_counting_as_ts2() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Positive);
    let mut encoder = Encoder::new(RunningDisparity::Positive);
    receive_set(&mut handshake, &mut encoder, Gen1OrderedSet::Skp);
    handshake.ts2_transmitted();
    assert_counts(&handshake, 0, 0);
    for count in 1..=8 {
        receive_set(&mut handshake, &mut encoder, TS2);
        handshake.ts2_transmitted();
        for _ in 0..3 {
            receive_set(&mut handshake, &mut encoder, Gen1OrderedSet::Skp);
        }
        assert_counts(&handshake, count, count);
    }
    transmit_ts2_sets(&mut handshake, 8);
    assert_counts(&handshake, 8, 16);
}

#[test]
fn reserved_byte_and_configuration_differences_do_not_restart_the_window() {
    for disparity in DISPARITIES {
        let mut handshake = Gen1ConfigurationHandshake::new(disparity);
        let mut encoder = Encoder::new(disparity);
        for (index, reserved_bits) in [0, 0x02, 0x40, 0x42, 0x80, 0x82, 0xc0, 0xc2]
            .into_iter()
            .enumerate()
        {
            let configuration = LinkConfiguration::from_bits(0x08 | reserved_bits);
            let ordered_set = Gen1OrderedSet::Ts2(configuration);
            let mut symbols = ordered_set.symbols();
            symbols[4] = Symbol::Data(u8::try_from(index * 31).expect("eight test bytes fit u8"));
            for (offset, symbol) in symbols.into_iter().enumerate() {
                let expected = if offset == 15 {
                    Gen1TrainingEvent::OrderedSet(ordered_set)
                } else {
                    Gen1TrainingEvent::Pending
                };
                assert_eq!(
                    handshake.receive(encoder.encode(symbol)),
                    Ok(expected),
                    "reserved fields must not hide events or break parsing"
                );
            }
            transmit_ts2_sets(&mut handshake, 2);
            assert_eq!(
                usize::from(handshake.received_ts2_sets()),
                index + 1,
                "only defined configuration bits affect matching"
            );
        }
        assert_counts(&handshake, 8, 16);
        assert_eq!(
            handshake.peer_configuration(),
            Some(LinkConfiguration::from_bits(0xca)),
            "the eighth set's raw reserved bits must be preserved"
        );
    }
}

#[test]
fn a_wrong_k_symbol_in_the_reserved_byte_breaks_the_candidate() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    receive_ts2_sets(&mut handshake, &mut encoder, 7);
    transmit_ts2_sets(&mut handshake, 15);
    for _ in 0..4 {
        assert_eq!(
            handshake.receive(encoder.encode(COM)),
            Ok(Gen1TrainingEvent::Pending),
            "the four COM prefix remains valid"
        );
    }
    let wrong = Symbol::Control(ControlSymbol::K28_7);
    assert_eq!(
        handshake.receive(encoder.encode(wrong)),
        Err(OrderedSetError::InvalidSymbol {
            index: 4,
            symbol: wrong
        }),
        "a reserved byte still requires a data symbol"
    );
    assert_counts(&handshake, 0, 0);
    receive_set(&mut handshake, &mut encoder, TS2);
    assert_counts(&handshake, 1, 0);
}

#[test]
fn codec_errors_clear_candidates_and_keep_the_typed_source_and_disparity() {
    for invalid_codeword in [false, true] {
        let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
        let mut encoder = Encoder::new(RunningDisparity::Negative);
        receive_ts2_sets(&mut handshake, &mut encoder, 7);
        transmit_ts2_sets(&mut handshake, 15);
        let before = handshake.running_disparity();
        let (word, expected) = if invalid_codeword {
            (
                CodeWord10::new(0).expect("zero fits ten bits"),
                CodecError::InvalidCodeWord(0),
            )
        } else {
            let opposite = match before {
                RunningDisparity::Negative => RunningDisparity::Positive,
                RunningDisparity::Positive => RunningDisparity::Negative,
            };
            let opposite_word = Encoder::new(opposite).encode(COM);
            (
                opposite_word,
                CodecError::RunningDisparityMismatch {
                    codeword: opposite_word.get(),
                    expected: before,
                },
            )
        };
        let error = handshake
            .receive(word)
            .expect_err("invalid coding must propagate");
        assert_eq!(
            error,
            OrderedSetError::Codec(expected),
            "the exact codec cause survives"
        );
        assert_eq!(
            std::error::Error::source(&error)
                .and_then(|source| source.downcast_ref::<CodecError>()),
            Some(&expected),
            "callers can inspect the typed codec source"
        );
        assert_counts(&handshake, 0, 0);
        assert_eq!(
            handshake.running_disparity(),
            before,
            "errors do not advance disparity"
        );
        receive_set(&mut handshake, &mut encoder, TS2);
        assert_counts(&handshake, 1, 0);
    }
}

#[test]
fn finish_reports_truncation_and_discards_an_unqualified_window() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    receive_ts2_sets(&mut handshake, &mut encoder, 7);
    transmit_ts2_sets(&mut handshake, 15);
    assert_eq!(
        handshake.receive(encoder.encode(COM)),
        Ok(Gen1TrainingEvent::Pending),
        "one COM is an unfinished set"
    );
    assert_eq!(
        handshake.finish(),
        Err(OrderedSetError::Truncated {
            received: 1,
            expected: 16
        }),
        "end of stream must report and drain the incomplete set"
    );
    assert_counts(&handshake, 0, 0);
    assert_eq!(
        handshake.finish(),
        Ok(()),
        "the failed finish drained the prefix"
    );
    receive_set(&mut handshake, &mut encoder, TS2);
    assert_counts(&handshake, 1, 0);
}

#[test]
fn a_qualified_receive_run_survives_peer_advancement_before_local_send_completion() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    receive_ts2_sets(&mut handshake, &mut encoder, 8);
    transmit_ts2_sets(&mut handshake, 15);
    assert_eq!(
        handshake.receive(encoder.encode(Symbol::Data(0))),
        Ok(Gen1TrainingEvent::Other(Symbol::Data(0))),
        "later traffic must still be surfaced without erasing qualified history"
    );
    receive_set(
        &mut handshake,
        &mut encoder,
        Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0x08)),
    );
    assert_counts(&handshake, 8, 15);
    assert_eq!(
        handshake.peer_configuration(),
        Some(LinkConfiguration::default()),
        "policy must see the qualified run, not subsequent traffic"
    );
    handshake.ts2_transmitted();
    assert_counts(&handshake, 8, 16);
}

#[test]
fn errors_after_qualification_still_propagate_without_retracting_history() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    receive_ts2_sets(&mut handshake, &mut encoder, 8);
    transmit_ts2_sets(&mut handshake, 15);
    assert_eq!(
        handshake.receive(CodeWord10::new(0).expect("zero fits ten bits")),
        Err(OrderedSetError::Codec(CodecError::InvalidCodeWord(0))),
        "qualification must not swallow a later coding error"
    );
    assert_counts(&handshake, 8, 15);
    assert_eq!(
        handshake.receive(encoder.encode(COM)),
        Ok(Gen1TrainingEvent::Pending),
        "decoding continues after qualification"
    );
    assert_eq!(
        handshake.finish(),
        Err(OrderedSetError::Truncated {
            received: 1,
            expected: 16
        }),
        "qualification must not hide a truncated later prefix"
    );
    assert_counts(&handshake, 8, 15);
    handshake.ts2_transmitted();
    assert_counts(&handshake, 8, 16);
    assert_eq!(
        handshake.finish(),
        Ok(()),
        "a clean finish retains completion"
    );
}

#[test]
fn completed_handshakes_and_counts_stay_latched_and_saturate() {
    let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Positive);
    let mut encoder = Encoder::new(RunningDisparity::Positive);
    receive_ts2_sets(&mut handshake, &mut encoder, 8);
    transmit_ts2_sets(&mut handshake, 16);
    for _ in 0..300 {
        receive_set(&mut handshake, &mut encoder, TS2);
        handshake.ts2_transmitted();
        assert_counts(&handshake, 8, 16);
    }
    receive_set(&mut handshake, &mut encoder, Gen1OrderedSet::Tseq);
    assert_counts(&handshake, 8, 16);
}

#[test]
fn reset_discards_candidates_qualification_completion_and_partial_sets() {
    for received in [1, 7, 8] {
        for transmitted in [0, 15, 16] {
            let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
            let mut encoder = Encoder::new(RunningDisparity::Negative);
            receive_ts2_sets(&mut handshake, &mut encoder, received);
            transmit_ts2_sets(&mut handshake, transmitted);
            assert_eq!(
                handshake.receive(encoder.encode(COM)),
                Ok(Gen1TrainingEvent::Pending),
                "reset must also clear a pending prefix"
            );
            handshake.reset(RunningDisparity::Positive);
            assert_counts(&handshake, 0, 0);
            assert_eq!(
                handshake.peer_configuration(),
                None,
                "reset removes peer evidence"
            );
            assert_eq!(
                handshake.finish(),
                Ok(()),
                "reset discards the pending prefix"
            );
            assert_eq!(
                handshake.running_disparity(),
                RunningDisparity::Positive,
                "reset establishes the new coding state"
            );
            handshake.ts2_transmitted();
            let mut new_encoder = Encoder::new(RunningDisparity::Positive);
            receive_set(&mut handshake, &mut new_encoder, TS2);
            assert_counts(&handshake, 1, 0);
        }
    }
}

#[test]
fn configuration_entry_does_not_inherit_active_state_receive_counts() {
    let mut active = Gen1TrainingReceiver::new(RunningDisparity::Negative);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    for _ in 0..8 {
        for word in TS2.encode(&mut encoder, &mut Gen1Scrambler::new()) {
            active
                .receive(word)
                .expect("valid Active training must decode");
        }
    }
    assert!(
        active.active_handshake_complete(),
        "Active must qualify before entry"
    );
    let mut configuration = Gen1ConfigurationHandshake::new(active.running_disparity());
    receive_set(&mut configuration, &mut encoder, TS2);
    transmit_ts2_sets(&mut configuration, 16);
    assert_counts(&configuration, 1, 16);
}

fn deliver_ts2(
    sender: &mut Gen1ConfigurationHandshake,
    receiver: &mut Gen1ConfigurationHandshake,
    encoder: &mut Encoder,
    scrambler: &mut Gen1Scrambler,
    configuration: LinkConfiguration,
) {
    let ordered_set = Gen1OrderedSet::Ts2(configuration);
    for (index, word) in ordered_set
        .encode(encoder, scrambler)
        .into_iter()
        .enumerate()
    {
        let expected = if index + 1 == ordered_set.symbol_count() {
            Gen1TrainingEvent::OrderedSet(ordered_set)
        } else {
            Gen1TrainingEvent::Pending
        };
        assert_eq!(
            receiver.receive(word),
            Ok(expected),
            "the partner must receive exactly one complete TS2"
        );
    }
    sender.ts2_transmitted();
}

#[test]
fn two_peers_complete_using_independent_existing_wire_coding_states() {
    let mut first = Gen1ConfigurationHandshake::new(RunningDisparity::Positive);
    let mut second = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
    let mut first_encoder = Encoder::new(RunningDisparity::Negative);
    let mut second_encoder = Encoder::new(RunningDisparity::Positive);
    let mut first_scrambler = Gen1Scrambler::new();
    let mut second_scrambler = Gen1Scrambler::new();
    for _ in 0..17 {
        deliver_ts2(
            &mut first,
            &mut second,
            &mut first_encoder,
            &mut first_scrambler,
            LinkConfiguration::from_bits(0),
        );
        deliver_ts2(
            &mut second,
            &mut first,
            &mut second_encoder,
            &mut second_scrambler,
            LinkConfiguration::from_bits(0x08),
        );
    }
    assert_counts(&first, 8, 16);
    assert_counts(&second, 8, 16);
    assert_eq!(
        first.peer_configuration(),
        Some(LinkConfiguration::from_bits(0x08)),
        "the first port must retain the second port's configuration"
    );
    assert_eq!(
        second.peer_configuration(),
        Some(LinkConfiguration::from_bits(0)),
        "local and peer configurations need not match"
    );
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("transport failed after {0} code groups")]
struct TransportError(usize);

fn send_with_fallible_transport(
    handshake: &mut Gen1ConfigurationHandshake,
    encoder: &mut Encoder,
    fail_after: usize,
) -> Result<(), TransportError> {
    for (index, _) in TS2
        .encode(encoder, &mut Gen1Scrambler::new())
        .into_iter()
        .enumerate()
    {
        if index == fail_after {
            return Err(TransportError(index));
        }
    }
    handshake.ts2_transmitted();
    Ok(())
}

#[test]
fn failed_or_partial_transport_sends_do_not_earn_completion_credit() {
    for fail_after in [0, 1, 8, 15] {
        let mut handshake = Gen1ConfigurationHandshake::new(RunningDisparity::Negative);
        let mut incoming = Encoder::new(RunningDisparity::Negative);
        let mut outgoing = Encoder::new(RunningDisparity::Positive);
        receive_ts2_sets(&mut handshake, &mut incoming, 8);
        transmit_ts2_sets(&mut handshake, 15);
        assert_eq!(
            send_with_fallible_transport(&mut handshake, &mut outgoing, fail_after),
            Err(TransportError(fail_after)),
            "the caller must propagate transport failure without reporting completion"
        );
        assert_counts(&handshake, 8, 15);
        handshake.reset(incoming.running_disparity());
        receive_ts2_sets(&mut handshake, &mut incoming, 8);
        transmit_ts2_sets(&mut handshake, 15);
        assert_eq!(
            send_with_fallible_transport(&mut handshake, &mut outgoing, 16),
            Ok(()),
            "only delivery of all sixteen code groups reports a successful send"
        );
        assert_counts(&handshake, 8, 16);
    }
}
