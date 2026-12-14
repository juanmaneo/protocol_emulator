// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public coding-state integration and failure-path tests for bounded Gen 1 link codecs.

use protocol_emulator::usb::superspeed::framing::{Gen1Framing, Gen1FramingError};
use protocol_emulator::usb::superspeed::idle::{
    Gen1IdleContext, Gen1IdleHandshake, Gen1IdleScrambling,
};
use protocol_emulator::usb::superspeed::link_commands::{
    Gen1HeaderCredit, Gen1HeaderSequenceNumber, Gen1LinkCommand, Gen1LinkDecoder, Gen1LinkError,
    Gen1LinkScrambling,
};
use protocol_emulator::usb::superspeed::ordered_sets::{Gen1OrderedSet, LinkConfiguration};
use protocol_emulator::usb::superspeed::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler,
    RunningDisparity, Symbol,
};
use std::error::Error;

const DISPARITIES: [RunningDisparity; 2] = [RunningDisparity::Negative, RunningDisparity::Positive];
const MODES: [Gen1LinkScrambling; 2] = [Gen1LinkScrambling::Enabled, Gen1LinkScrambling::Disabled];
const FRAMINGS: [Gen1Framing; 5] = [
    Gen1Framing::HeaderPacketStart,
    Gen1Framing::DataPacketStart,
    Gen1Framing::DataPacketEnd,
    Gen1Framing::DataPacketAbort,
    Gen1Framing::LinkCommandStart,
];
const COM: Symbol = Symbol::Control(ControlSymbol::K28_5);
const SKP: Symbol = Symbol::Control(ControlSymbol::K28_1);
const SLC: Symbol = Symbol::Control(ControlSymbol::K30_7);
const EPF: Symbol = Symbol::Control(ControlSymbol::K23_7);

const fn context(mode: Gen1LinkScrambling) -> Gen1Context {
    match mode {
        Gen1LinkScrambling::Enabled => Gen1Context::Normal,
        _ => Gen1Context::Training,
    }
}

const fn fresh(disparity: RunningDisparity, mode: Gen1LinkScrambling) -> Gen1LinkDecoder {
    Gen1LinkDecoder::new(Decoder::new(disparity), Gen1Scrambler::new(), mode)
}

fn encode_symbols<const COUNT: usize>(
    symbols: [Symbol; COUNT],
    encoder: &mut Encoder,
    scrambler: &mut Gen1Scrambler,
    mode: Gen1LinkScrambling,
) -> [CodeWord10; COUNT] {
    symbols.map(|symbol| encoder.encode(scrambler.process(symbol, context(mode))))
}

fn commands() -> Result<Vec<Gen1LinkCommand>, Gen1LinkError> {
    let mut values = (0..8)
        .map(|number| Gen1HeaderSequenceNumber::new(number).map(Gen1LinkCommand::Lgood))
        .collect::<Result<Vec<_>, _>>()?;
    values.extend(
        [
            Gen1HeaderCredit::A,
            Gen1HeaderCredit::B,
            Gen1HeaderCredit::C,
            Gen1HeaderCredit::D,
        ]
        .map(Gen1LinkCommand::Lcrd),
    );
    values.extend([
        Gen1LinkCommand::Lrty,
        Gen1LinkCommand::Lbad,
        Gen1LinkCommand::LgoU1,
        Gen1LinkCommand::LgoU2,
        Gen1LinkCommand::LgoU3,
        Gen1LinkCommand::Lau,
        Gen1LinkCommand::Lxu,
        Gen1LinkCommand::Lpma,
        Gen1LinkCommand::Lup,
        Gen1LinkCommand::Ldn,
    ]);
    Ok(values)
}

fn assert_handoff(
    receiver: Gen1LinkDecoder,
    encoder: &mut Encoder,
    scrambler: &mut Gen1Scrambler,
) -> Result<(), Gen1LinkError> {
    let (mut decoder, mut descrambler) = receiver.into_coding_state()?;
    // Use XOR even after disabled-mode traffic to detect missed LFSR advancement.
    for byte in 0..32 {
        let expected = Symbol::Data(byte);
        let word = encoder.encode(scrambler.process(expected, Gen1Context::Normal));
        let decoded = decoder.decode(word)?;
        assert_eq!(
            descrambler.process(decoded, Gen1Context::Normal),
            expected,
            "handed-off coding state must neither reset nor skip an LFSR advancement"
        );
    }
    assert_eq!(
        decoder.running_disparity(),
        encoder.running_disparity(),
        "disparity must remain continuous after handoff"
    );
    Ok(())
}

const fn raw_command(first: u16, second: u16) -> [Symbol; 8] {
    let [first_low, first_high] = first.to_le_bytes();
    let [second_low, second_high] = second.to_le_bytes();
    [
        SLC,
        SLC,
        SLC,
        EPF,
        Symbol::Data(first_low),
        Symbol::Data(first_high),
        Symbol::Data(second_low),
        Symbol::Data(second_high),
    ]
}

fn semantic_errors() -> Vec<([Symbol; 8], Gen1LinkError)> {
    let mut wrong_framing = raw_command(0x0203, 0x0203);
    wrong_framing[..4].copy_from_slice(&Gen1Framing::HeaderPacketStart.symbols());
    let mut invalid_framing = raw_command(0x0203, 0x0203);
    invalid_framing[0] = Symbol::Data(0);
    invalid_framing[1] = Symbol::Data(0);
    let mut non_data = raw_command(0x0203, 0x0203);
    non_data[4] = COM;
    vec![
        (
            raw_command(0x1203, 0x0203),
            Gen1LinkError::Crc5Mismatch {
                word: 0x1203,
                expected: 0x0203,
            },
        ),
        (
            raw_command(0x0203, 0x1203),
            Gen1LinkError::Crc5Mismatch {
                word: 0x1203,
                expected: 0x0203,
            },
        ),
        (
            raw_command(0x0203, 0xba01),
            Gen1LinkError::MismatchedWords {
                first: 0x0203,
                second: 0xba01,
            },
        ),
        (
            raw_command(0xe600, 0xe600),
            Gen1LinkError::ReservedCommand(0x600),
        ),
        (
            raw_command(0x9884, 0x9884),
            Gen1LinkError::ReservedCommand(0x084),
        ),
        (
            wrong_framing,
            Gen1LinkError::UnexpectedFraming(Gen1Framing::HeaderPacketStart),
        ),
        (
            invalid_framing,
            Gen1LinkError::Framing(Gen1FramingError::InvalidSymbols([
                Symbol::Data(0),
                Symbol::Data(0),
                SLC,
                EPF,
            ])),
        ),
        (
            non_data,
            Gen1LinkError::ExpectedData {
                index: 4,
                symbol: COM,
            },
        ),
    ]
}

#[test]
fn all_commands_round_trip_back_to_back_in_both_disparities_and_scrambling_modes() {
    for disparity in DISPARITIES {
        for mode in MODES {
            let mut encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = fresh(disparity, mode);
            for command in commands().expect("command fixtures must have valid sequence numbers") {
                let encoded = command.encode(&mut encoder, &mut scrambler, mode);
                assert_eq!(
                    receiver.decode_command(&encoded),
                    Ok(command),
                    "every defined command must survive scrambling and 8b/10b coding"
                );
                assert_eq!(
                    receiver.running_disparity(),
                    encoder.running_disparity(),
                    "back-to-back commands must not reset disparity"
                );
            }
            assert_handoff(receiver, &mut encoder, &mut scrambler)
                .expect("command decoding must leave usable coding state");
        }
    }
}

#[test]
fn command_encoding_scrambles_both_copies_normally_and_never_restarts_coding() {
    let command = Gen1LinkCommand::Lgood(
        Gen1HeaderSequenceNumber::new(0).expect("zero is a valid sequence number"),
    );
    for disparity in DISPARITIES {
        for mode in MODES {
            let mut encoder = Encoder::new(disparity);
            let mut reference_encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut reference_scrambler = Gen1Scrambler::new();
            let encoded = command.encode(&mut encoder, &mut scrambler, mode);
            let expected = encode_symbols(
                command.symbols(),
                &mut reference_encoder,
                &mut reference_scrambler,
                mode,
            );
            assert_eq!(
                encoded, expected,
                "command encoding must be the ordinary per-symbol scrambling/coding pipeline"
            );
            let mut raw_decoder = Decoder::new(disparity);
            let raw_symbols = encoded.map(|word| {
                raw_decoder
                    .decode(word)
                    .expect("encoded commands must be valid 8b/10b")
            });
            if mode == Gen1LinkScrambling::Enabled {
                assert_ne!(
                    raw_symbols[4..],
                    command.symbols()[4..],
                    "command words are not training data and must be scrambled"
                );
                assert_ne!(
                    raw_symbols[4..6],
                    raw_symbols[6..8],
                    "the scrambler must continue across the repeated command word"
                );
            } else {
                assert_eq!(
                    raw_symbols,
                    command.symbols(),
                    "directed disabled scrambling bypasses XOR, not symbol encoding"
                );
            }
            for byte in 0..32 {
                assert_eq!(
                    scrambler.process(Symbol::Data(byte), Gen1Context::Normal),
                    reference_scrambler.process(Symbol::Data(byte), Gen1Context::Normal),
                    "all eight symbols must advance the LFSR in either scrambling mode"
                );
            }
        }
    }
}

#[test]
fn existing_idle_state_can_move_to_link_coding_and_back_without_reseeding() {
    for disparity in DISPARITIES {
        for mode in MODES {
            let idle_mode = if mode == Gen1LinkScrambling::Enabled {
                Gen1IdleScrambling::Enabled
            } else {
                Gen1IdleScrambling::Disabled
            };
            let mut encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut idle =
                Gen1IdleHandshake::new(Decoder::new(disparity), Gen1Scrambler::new(), idle_mode);
            let training = Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0));
            for (word, expected) in training
                .encode(&mut encoder, &mut scrambler)
                .into_iter()
                .zip(training.symbols())
            {
                assert_eq!(
                    idle.receive(word, Gen1IdleContext::Training),
                    Ok(expected),
                    "residual training must establish continuing pre-Idle coding state"
                );
            }
            for _ in 0..8 {
                let [word] = encode_symbols([Symbol::Data(0)], &mut encoder, &mut scrambler, mode);
                assert_eq!(
                    idle.receive(word, Gen1IdleContext::Unframed),
                    Ok(Symbol::Data(0)),
                    "ordinary Idle must be processed before handing state to the link codec"
                );
            }
            for _ in 0..16 {
                idle.idle_transmitted();
            }
            assert!(idle.handshake_complete(), "the fixture must complete Idle");
            let (decoder, descrambler) = idle
                .into_coding_state()
                .expect("completed Idle must transfer its established coding state");
            let mut receiver = Gen1LinkDecoder::new(decoder, descrambler, mode);
            let advertisement = Gen1LinkCommand::Lgood(
                Gen1HeaderSequenceNumber::new(7).expect("seven is a valid sequence number"),
            );
            assert_eq!(
                receiver.decode_command(&advertisement.encode(&mut encoder, &mut scrambler, mode)),
                Ok(advertisement),
                "the first post-Idle advertisement must not assume a fresh scrambler seed"
            );
            assert_eq!(
                receiver.decode_framing(
                    &Gen1Framing::HeaderPacketStart.encode(&mut encoder, &mut scrambler)
                ),
                Ok(Gen1Framing::HeaderPacketStart),
                "link and packet framing must share the continuing coding pipeline"
            );
            let (next_decoder, next_descrambler) = receiver
                .into_coding_state()
                .expect("packet/framing consumers must be able to take over coding state");
            let mut next_idle = Gen1IdleHandshake::new(next_decoder, next_descrambler, idle_mode);
            for _ in 0..8 {
                let [next_word] =
                    encode_symbols([Symbol::Data(0)], &mut encoder, &mut scrambler, mode);
                assert_eq!(
                    next_idle.receive(next_word, Gen1IdleContext::Unframed),
                    Ok(Symbol::Data(0)),
                    "link handoff must preserve state for subsequent ordinary traffic"
                );
            }
            assert_eq!(
                next_idle.received_idle_symbols(),
                8,
                "the existing Idle API must remain usable after link-codec handoff"
            );
        }
    }
}

#[test]
fn all_framings_use_the_same_continuing_receive_coding_state() {
    for disparity in DISPARITIES {
        for mode in MODES {
            let mut encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = fresh(disparity, mode);
            for framing in FRAMINGS {
                let encoded = framing.encode(&mut encoder, &mut scrambler);
                assert_eq!(
                    receiver.decode_framing(&encoded),
                    Ok(framing),
                    "bounded framing recognition must work in either scrambling policy"
                );
                assert_eq!(
                    receiver.running_disparity(),
                    encoder.running_disparity(),
                    "framing decode must preserve the actual final disparity"
                );
            }
            assert_handoff(receiver, &mut encoder, &mut scrambler)
                .expect("framing decoding must leave usable coding state");
        }
    }
}

#[test]
fn tolerated_framing_substitutions_apply_actual_com_skp_data_and_control_semantics() {
    for disparity in DISPARITIES {
        for mode in MODES {
            for framing in FRAMINGS {
                for position in 0..4 {
                    for substitution in [
                        COM,
                        SKP,
                        Symbol::Data(0x73),
                        Symbol::Control(ControlSymbol::K28_4),
                    ] {
                        let mut encoder = Encoder::new(disparity);
                        let mut scrambler = Gen1Scrambler::new();
                        let mut receiver = fresh(disparity, mode);
                        let mut symbols = framing.symbols();
                        symbols[position] = substitution;
                        let encoded = encode_symbols(symbols, &mut encoder, &mut scrambler, mode);
                        assert_eq!(
                            receiver.decode_framing(&encoded),
                            Ok(framing),
                            "framing must tolerate one substituted decoded symbol"
                        );
                        let next = Gen1LinkCommand::LgoU2;
                        assert_eq!(
                            receiver.decode_command(&next.encode(
                                &mut encoder,
                                &mut scrambler,
                                mode
                            )),
                            Ok(next),
                            "framing correction must not replay canonical symbols into coding state"
                        );
                        assert_handoff(receiver, &mut encoder, &mut scrambler)
                            .expect("tolerated framing substitutions must preserve coding state");
                    }
                }
            }
        }
    }
}

#[test]
fn every_command_validation_error_consumes_the_entire_coded_input_without_losing_state() {
    for disparity in DISPARITIES {
        for mode in MODES {
            for (symbols, expected_error) in semantic_errors() {
                let mut encoder = Encoder::new(disparity);
                let mut scrambler = Gen1Scrambler::new();
                let mut receiver = fresh(disparity, mode);
                let encoded = encode_symbols(symbols, &mut encoder, &mut scrambler, mode);
                assert_eq!(
                    receiver.decode_command(&encoded),
                    Err(expected_error),
                    "symbol-level validation errors must propagate through the wire API"
                );
                assert_eq!(
                    receiver.running_disparity(),
                    encoder.running_disparity(),
                    "even early validation failures must consume all eight valid code groups"
                );
                let next = Gen1LinkCommand::Ldn;
                assert_eq!(
                    receiver.decode_command(&next.encode(&mut encoder, &mut scrambler, mode)),
                    Ok(next),
                    "a malformed command is not an 8b/10b state-loss event"
                );
                assert_handoff(receiver, &mut encoder, &mut scrambler)
                    .expect("link-level validation errors must preserve coding state");
            }
        }
    }
}

#[test]
fn failed_framing_validation_preserves_state_and_permits_immediate_handoff() {
    for disparity in DISPARITIES {
        for mode in MODES {
            let mut encoder = Encoder::new(disparity);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = fresh(disparity, mode);
            let symbols = [COM, Symbol::Data(0), Symbol::Data(0), EPF];
            let encoded = encode_symbols(symbols, &mut encoder, &mut scrambler, mode);
            assert_eq!(
                receiver.decode_framing(&encoded),
                Err(Gen1LinkError::Framing(Gen1FramingError::InvalidSymbols(
                    symbols
                ))),
                "framing errors must be reported after all actual coding effects are applied"
            );
            assert_handoff(receiver, &mut encoder, &mut scrambler)
                .expect("invalid framing must permit immediate coding-state handoff");
        }
    }
}

#[test]
fn wrong_command_lengths_consume_no_code_groups_or_scrambler_steps() {
    for mode in MODES {
        for length in 0..=12 {
            if length == 8 {
                continue;
            }
            let mut encoder = Encoder::new(RunningDisparity::Positive);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = fresh(RunningDisparity::Positive, mode);
            let command = Gen1LinkCommand::LgoU1;
            let encoded = command.encode(&mut encoder, &mut scrambler, mode);
            let wrong: Vec<_> = encoded.into_iter().cycle().take(length).collect();
            assert_eq!(
                receiver.decode_command(&wrong),
                Err(Gen1LinkError::InvalidLength {
                    received: length,
                    expected: 8
                }),
                "a non-exact bounded command input must be rejected before decoding"
            );
            assert_eq!(
                receiver.running_disparity(),
                RunningDisparity::Positive,
                "a length error must not advance disparity"
            );
            assert_eq!(
                receiver.decode_command(&encoded),
                Ok(command),
                "retrying the actual complete input must use the untouched LFSR"
            );
            assert_handoff(receiver, &mut encoder, &mut scrambler)
                .expect("invalid command lengths must preserve coding state");
        }
    }
}

#[test]
fn wrong_framing_lengths_consume_no_code_groups_or_scrambler_steps() {
    for mode in MODES {
        for length in 0..=8 {
            if length == 4 {
                continue;
            }
            let mut encoder = Encoder::new(RunningDisparity::Negative);
            let mut scrambler = Gen1Scrambler::new();
            let mut receiver = fresh(RunningDisparity::Negative, mode);
            let framing = Gen1Framing::DataPacketStart;
            let encoded = framing.encode(&mut encoder, &mut scrambler);
            let wrong: Vec<_> = encoded.into_iter().cycle().take(length).collect();
            assert_eq!(
                receiver.decode_framing(&wrong),
                Err(Gen1LinkError::InvalidLength {
                    received: length,
                    expected: 4
                }),
                "framing code-group inputs must also be exactly bounded"
            );
            assert_eq!(
                receiver.decode_framing(&encoded),
                Ok(framing),
                "a length error must leave the complete frame decodable"
            );
            assert_handoff(receiver, &mut encoder, &mut scrambler)
                .expect("invalid framing lengths must preserve coding state");
        }
    }
}

#[test]
fn invalid_codewords_at_every_offset_latch_the_cause_and_block_both_apis_and_handoff() {
    for disparity in DISPARITIES {
        for mode in MODES {
            for framing_only in [false, true] {
                let count = if framing_only { 4 } else { 8 };
                for failure_index in 0..count {
                    let mut encoder = Encoder::new(disparity);
                    let mut scrambler = Gen1Scrambler::new();
                    let mut receiver = fresh(disparity, mode);
                    let mut encoded = if framing_only {
                        Gen1Framing::LinkCommandStart
                            .encode(&mut encoder, &mut scrambler)
                            .to_vec()
                    } else {
                        Gen1LinkCommand::LgoU2
                            .encode(&mut encoder, &mut scrambler, mode)
                            .to_vec()
                    };
                    let mut prefix_decoder = Decoder::new(disparity);
                    for word in &encoded[..failure_index] {
                        prefix_decoder
                            .decode(*word)
                            .expect("the prefix is valid coding");
                    }
                    encoded[failure_index] = CodeWord10::new(0).expect("zero fits in ten bits");
                    let cause = CodecError::InvalidCodeWord(0);
                    let first_error = if framing_only {
                        receiver.decode_framing(&encoded).map(|_| ())
                    } else {
                        receiver.decode_command(&encoded).map(|_| ())
                    };
                    assert_eq!(
                        first_error,
                        Err(Gen1LinkError::Codec(cause)),
                        "the first coding failure must be reported, not hidden as framing damage"
                    );
                    assert_eq!(
                        receiver.running_disparity(),
                        prefix_decoder.running_disparity(),
                        "the rejected code group and suffix must not advance disparity"
                    );
                    assert_eq!(
                        receiver.decode_command(&[]),
                        Err(Gen1LinkError::CodingStateLost(cause)),
                        "state loss must take precedence over subsequent command input"
                    );
                    assert_eq!(
                        receiver.decode_framing(&[]),
                        Err(Gen1LinkError::CodingStateLost(cause)),
                        "framing decode must not bypass a latched coding failure"
                    );
                    assert_eq!(
                        receiver
                            .into_coding_state()
                            .expect_err("unknown LFSR state cannot be handed off"),
                        Gen1LinkError::CodingStateLost(cause),
                        "handoff must preserve the original cause of state loss"
                    );
                }
            }
        }
    }
}

#[test]
fn wrong_disparity_is_a_typed_coding_failure_with_its_source_preserved() {
    let mut opposite = Encoder::new(RunningDisparity::Positive);
    let word = opposite.encode(Symbol::Data(0));
    let cause = CodecError::RunningDisparityMismatch {
        codeword: word.get(),
        expected: RunningDisparity::Negative,
    };
    let mut receiver = fresh(RunningDisparity::Negative, Gen1LinkScrambling::Enabled);
    let error = receiver
        .decode_command(&[word; 8])
        .expect_err("an opposite-disparity code group must fail before command parsing");
    assert_eq!(error, Gen1LinkError::Codec(cause), "typed disparity cause");
    assert_eq!(
        error.source().and_then(|source| source.downcast_ref()),
        Some(&cause),
        "the first codec failure must retain its source"
    );
    let latched = receiver
        .decode_framing(&[word; 4])
        .expect_err("a latched coding failure must block the framing API");
    assert_eq!(
        latched,
        Gen1LinkError::CodingStateLost(cause),
        "latched cause"
    );
    assert_eq!(
        latched.source().and_then(|source| source.downcast_ref()),
        Some(&cause),
        "state-loss errors must retain the original codec source"
    );
}

#[test]
fn reset_requires_replacement_state_and_can_change_the_explicit_scrambling_policy() {
    let invalid = CodeWord10::new(0).expect("zero is representable but invalid 8b/10b");
    let mut receiver = fresh(RunningDisparity::Negative, Gen1LinkScrambling::Enabled);
    assert_eq!(
        receiver.decode_command(&[invalid; 8]),
        Err(Gen1LinkError::Codec(CodecError::InvalidCodeWord(0))),
        "the fixture must first lose coding state"
    );
    let mut encoder = Encoder::new(RunningDisparity::Positive);
    let mut scrambler = Gen1Scrambler::new();
    let mut decoder = Decoder::new(RunningDisparity::Positive);
    let mut descrambler = Gen1Scrambler::new();
    for symbol in [COM, Symbol::Data(0x51), SKP, SKP, Symbol::Data(0xa3)] {
        let word = encoder.encode(scrambler.process(symbol, Gen1Context::Training));
        let decoded = decoder
            .decode(word)
            .expect("external reacquisition fixture is valid");
        assert_eq!(
            descrambler.process(decoded, Gen1Context::Training),
            symbol,
            "replacement state must be established by processing actual prior wire symbols"
        );
    }
    receiver.reset(decoder, descrambler, Gen1LinkScrambling::Disabled);
    let command = Gen1LinkCommand::Lcrd(Gen1HeaderCredit::D);
    let encoded = command.encode(&mut encoder, &mut scrambler, Gen1LinkScrambling::Disabled);
    assert_eq!(
        receiver.decode_command(&encoded),
        Ok(command),
        "reset must clear the error and adopt supplied non-initial state and scrambling policy"
    );
    assert_handoff(receiver, &mut encoder, &mut scrambler)
        .expect("externally replaced coding state must permit handoff");
}
