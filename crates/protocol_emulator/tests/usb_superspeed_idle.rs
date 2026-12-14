// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-API checks for the bounded USB 3.2 Rev. 1.1 Section 7.5.4.10 handshake.

use protocol_emulator::usb::superspeed::configuration::Gen1ConfigurationHandshake;
use protocol_emulator::usb::superspeed::idle::{
    Gen1IdleContext, Gen1IdleError, Gen1IdleHandshake, Gen1IdleScrambling,
};
use protocol_emulator::usb::superspeed::ordered_sets::{Gen1OrderedSet, LinkConfiguration};
use protocol_emulator::usb::superspeed::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler,
    RunningDisparity, Symbol,
};
use std::error::Error;

const DISPARITIES: [RunningDisparity; 2] = [RunningDisparity::Negative, RunningDisparity::Positive];
const MODES: [Gen1IdleScrambling; 2] = [Gen1IdleScrambling::Enabled, Gen1IdleScrambling::Disabled];
const IDLE: Symbol = Symbol::Data(0);
const COM: Symbol = Symbol::Control(ControlSymbol::K28_5);
const SKP: Symbol = Symbol::Control(ControlSymbol::K28_1);

struct Wire {
    encoder: Encoder,
    scrambler: Gen1Scrambler,
    mode: Gen1IdleScrambling,
}

impl Wire {
    const fn new(disparity: RunningDisparity, mode: Gen1IdleScrambling) -> Self {
        Self {
            encoder: Encoder::new(disparity),
            scrambler: Gen1Scrambler::new(),
            mode,
        }
    }

    fn encode(&mut self, symbol: Symbol, context: Gen1IdleContext) -> CodeWord10 {
        let coding_context = match (self.mode, context) {
            (Gen1IdleScrambling::Enabled, Gen1IdleContext::Unframed | Gen1IdleContext::Framed) => {
                Gen1Context::Normal
            }
            _ => Gen1Context::Training,
        };
        self.encoder
            .encode(self.scrambler.process(symbol, coding_context))
    }

    fn deliver(
        &mut self,
        handshake: &mut Gen1IdleHandshake,
        symbol: Symbol,
        context: Gen1IdleContext,
    ) {
        let word = self.encode(symbol, context);
        assert_eq!(
            handshake.receive(word, context),
            Ok(symbol),
            "the original symbol must be surfaced without losing framing data"
        );
        assert_eq!(
            handshake.running_disparity(),
            self.encoder.running_disparity(),
            "receive disparity must follow every successful code group"
        );
    }

    fn idles(&mut self, handshake: &mut Gen1IdleHandshake, count: usize) {
        for _ in 0..count {
            self.deliver(handshake, IDLE, Gen1IdleContext::Unframed);
        }
    }
}

const fn fresh(disparity: RunningDisparity, mode: Gen1IdleScrambling) -> Gen1IdleHandshake {
    Gen1IdleHandshake::new(Decoder::new(disparity), Gen1Scrambler::new(), mode)
}

fn transmit(handshake: &mut Gen1IdleHandshake, count: usize) {
    for _ in 0..count {
        handshake.idle_transmitted();
    }
}

fn assert_counts(handshake: &Gen1IdleHandshake, received: u8, transmitted: u8) {
    assert_eq!(handshake.received_idle_symbols(), received, "receive count");
    assert_eq!(
        handshake.transmitted_idle_symbols(),
        transmitted,
        "send count"
    );
    assert_eq!(
        handshake.handshake_complete(),
        received == 8 && transmitted == 16,
        "both historical handshake conditions must hold"
    );
}

#[test]
fn seven_received_idles_are_insufficient_even_with_sixteen_sends() {
    for disparity in DISPARITIES {
        for mode in MODES {
            let mut handshake = fresh(disparity, mode);
            let mut wire = Wire::new(disparity, mode);
            assert_counts(&handshake, 0, 0);
            wire.idles(&mut handshake, 7);
            transmit(&mut handshake, 16);
            assert_counts(&handshake, 7, 16);
            wire.idles(&mut handshake, 1);
            assert_counts(&handshake, 8, 16);
        }
    }
}

#[test]
fn fifteen_sends_are_insufficient_even_with_eight_received_idles() {
    for mode in MODES {
        let mut handshake = fresh(RunningDisparity::Negative, mode);
        let mut wire = Wire::new(RunningDisparity::Negative, mode);
        wire.idles(&mut handshake, 8);
        transmit(&mut handshake, 15);
        assert_counts(&handshake, 8, 15);
        handshake.idle_transmitted();
        assert_counts(&handshake, 8, 16);
    }
}

#[test]
fn sends_before_first_received_idle_are_excluded_and_completion_order_matters() {
    let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut peer = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut local = Wire::new(RunningDisparity::Positive, Gen1IdleScrambling::Enabled);
    transmit(&mut handshake, 20);
    let queued = local.encode(IDLE, Gen1IdleContext::Unframed);
    assert_eq!(queued.bits().len(), 10, "encoding is not send completion");
    assert_counts(&handshake, 0, 0);
    peer.idles(&mut handshake, 1);
    assert_counts(&handshake, 1, 0);
    handshake.idle_transmitted();
    assert_counts(&handshake, 1, 1);
    peer.idles(&mut handshake, 7);
    transmit(&mut handshake, 15);
    assert_counts(&handshake, 8, 16);
}

#[test]
fn the_final_receive_or_send_can_complete_last() {
    for receive_last in [false, true] {
        let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
        let mut wire = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
        wire.idles(&mut handshake, 7);
        transmit(&mut handshake, 15);
        if receive_last {
            handshake.idle_transmitted();
            assert_counts(&handshake, 7, 16);
            wire.idles(&mut handshake, 1);
        } else {
            wire.idles(&mut handshake, 1);
            assert_counts(&handshake, 8, 15);
            handshake.idle_transmitted();
        }
        assert_counts(&handshake, 8, 16);
    }
}

#[test]
fn interrupted_receive_runs_do_not_reopen_or_discard_the_first_idle_transmit_window() {
    for mode in MODES {
        let mut handshake = fresh(RunningDisparity::Negative, mode);
        let mut wire = Wire::new(RunningDisparity::Negative, mode);
        wire.idles(&mut handshake, 7);
        transmit(&mut handshake, 5);
        wire.deliver(&mut handshake, Symbol::Data(1), Gen1IdleContext::Unframed);
        assert_counts(&handshake, 0, 5);
        transmit(&mut handshake, 6);
        assert_counts(&handshake, 0, 11);
        wire.idles(&mut handshake, 7);
        assert_counts(&handshake, 7, 11);
        wire.idles(&mut handshake, 1);
        transmit(&mut handshake, 5);
        assert_counts(&handshake, 8, 16);
    }
}

#[test]
fn every_nonzero_unframed_data_byte_breaks_an_unqualified_run() {
    let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut wire = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    for byte in 1..=u8::MAX {
        wire.idles(&mut handshake, 1);
        wire.deliver(
            &mut handshake,
            Symbol::Data(byte),
            Gen1IdleContext::Unframed,
        );
        assert_counts(&handshake, 0, 0);
    }
}

#[test]
fn control_symbols_never_count_as_idle_and_com_still_resets_coding_state() {
    let controls = [
        ControlSymbol::K28_0,
        ControlSymbol::K28_1,
        ControlSymbol::K28_2,
        ControlSymbol::K28_3,
        ControlSymbol::K28_4,
        ControlSymbol::K28_5,
        ControlSymbol::K28_6,
        ControlSymbol::K28_7,
        ControlSymbol::K23_7,
        ControlSymbol::K27_7,
        ControlSymbol::K29_7,
        ControlSymbol::K30_7,
    ];
    for mode in MODES {
        let mut handshake = fresh(RunningDisparity::Positive, mode);
        let mut wire = Wire::new(RunningDisparity::Positive, mode);
        for control in controls {
            wire.idles(&mut handshake, 7);
            wire.deliver(
                &mut handshake,
                Symbol::Control(control),
                Gen1IdleContext::Unframed,
            );
            assert_counts(&handshake, 0, 0);
        }
        wire.idles(&mut handshake, 8);
        assert_counts(&handshake, 8, 0);
    }
}

#[test]
fn presented_skp_interrupts_a_candidate_without_advancing_the_lfsr_or_counting_as_a_send() {
    let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut wire = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    wire.idles(&mut handshake, 7);
    transmit(&mut handshake, 15);
    wire.deliver(&mut handshake, SKP, Gen1IdleContext::Unframed);
    assert_counts(&handshake, 0, 15);
    wire.deliver(&mut handshake, SKP, Gen1IdleContext::Unframed);
    assert_counts(&handshake, 0, 15);
    wire.idles(&mut handshake, 8);
    assert_counts(&handshake, 8, 15);
    handshake.idle_transmitted();
    assert_counts(&handshake, 8, 16);
}

#[test]
fn framed_zeroes_and_residual_training_zeroes_are_not_idle() {
    for mode in MODES {
        for context in [Gen1IdleContext::Framed, Gen1IdleContext::Training] {
            let mut handshake = fresh(RunningDisparity::Negative, mode);
            let mut wire = Wire::new(RunningDisparity::Negative, mode);
            for _ in 0..32 {
                wire.deliver(&mut handshake, IDLE, context);
            }
            transmit(&mut handshake, 16);
            assert_counts(&handshake, 0, 0);
            wire.idles(&mut handshake, 7);
            wire.deliver(&mut handshake, IDLE, context);
            assert_counts(&handshake, 0, 0);
            wire.idles(&mut handshake, 8);
            assert_counts(&handshake, 8, 0);
        }
    }
}

#[test]
fn residual_ts2_reserved_fields_are_returned_but_never_count_as_idle() {
    let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut wire = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    for reserved in [0, 0x80, 0xff] {
        wire.idles(&mut handshake, 7);
        let mut symbols = Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0xc2)).symbols();
        symbols[4] = Symbol::Data(reserved);
        for symbol in symbols {
            wire.deliver(&mut handshake, symbol, Gen1IdleContext::Training);
        }
        assert_counts(&handshake, 0, 0);
    }
    wire.idles(&mut handshake, 8);
    assert_counts(&handshake, 8, 0);
}

#[test]
fn enabled_scrambling_counts_descrambled_zero_not_wire_data_zero() {
    let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    assert_eq!(
        handshake.receive(encoder.encode(IDLE), Gen1IdleContext::Unframed),
        Ok(Symbol::Data(0xff)),
        "with the documented initial seed, wire data zero is logical 0xff"
    );
    assert_counts(&handshake, 0, 0);
    let mut initial = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut other_encoder = Encoder::new(RunningDisparity::Negative);
    assert_eq!(
        initial.receive(
            other_encoder.encode(Symbol::Data(0xff)),
            Gen1IdleContext::Unframed
        ),
        Ok(IDLE),
        "wire data 0xff is the first scrambled Idle at the initial seed"
    );
    assert_counts(&initial, 1, 0);
}

#[test]
fn disabled_scrambling_bypasses_xor_but_preserves_lfsr_advancement_for_handoff() {
    let mut handshake = fresh(RunningDisparity::Positive, Gen1IdleScrambling::Disabled);
    let mut wire = Wire::new(RunningDisparity::Positive, Gen1IdleScrambling::Disabled);
    wire.idles(&mut handshake, 8);
    wire.deliver(&mut handshake, SKP, Gen1IdleContext::Unframed);
    let (mut decoder, mut descrambler) = handshake.into_coding_state().expect("valid handoff");
    wire.mode = Gen1IdleScrambling::Enabled;
    let word = wire.encode(Symbol::Data(0xa5), Gen1IdleContext::Framed);
    let raw = decoder.decode(word).expect("continuing disparity");
    assert_eq!(
        descrambler.process(raw, Gen1Context::Normal),
        Symbol::Data(0xa5),
        "disabled mode must retain the continuing LFSR, not freeze or reseed it"
    );
}

#[test]
fn configuration_handoff_preserves_noninitial_coding_and_accepts_explicit_disabled_policy() {
    for disparity in DISPARITIES {
        for mode in MODES {
            let mut wire = Wire::new(disparity, mode);
            let mut decoder = Decoder::new(disparity);
            let mut descrambler = Gen1Scrambler::new();
            let mut configuration = Gen1ConfigurationHandshake::new(disparity);
            let bits = match mode {
                Gen1IdleScrambling::Disabled => 0x08,
                _ => 0,
            };
            let ts2 = Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(bits));
            for _ in 0..8 {
                for word in ts2.encode(&mut wire.encoder, &mut wire.scrambler) {
                    configuration
                        .receive(word)
                        .expect("valid Configuration TS2");
                    let symbol = decoder
                        .decode(word)
                        .expect("mirror Configuration disparity");
                    assert_eq!(descrambler.process(symbol, Gen1Context::Training), symbol);
                }
                configuration.ts2_transmitted();
                configuration.ts2_transmitted();
            }
            assert!(
                configuration.ready_for_idle(),
                "Configuration must qualify first"
            );
            assert_eq!(
                configuration.peer_configuration(),
                Some(LinkConfiguration::from_bits(bits))
            );
            assert_eq!(
                decoder.running_disparity(),
                configuration.running_disparity()
            );
            let mut idle = Gen1IdleHandshake::new(decoder, descrambler, mode);
            wire.idles(&mut idle, 8);
            transmit(&mut idle, 16);
            assert_counts(&idle, 8, 16);
            let (mut next_decoder, mut next_descrambler) =
                idle.into_coding_state().expect("handoff");
            for byte in [0, 0x5a, 0xff, 0xa5] {
                let word = wire.encode(Symbol::Data(byte), Gen1IdleContext::Framed);
                let raw = next_decoder
                    .decode(word)
                    .expect("handoff retains disparity");
                let context = if mode == Gen1IdleScrambling::Enabled {
                    Gen1Context::Normal
                } else {
                    Gen1Context::Training
                };
                assert_eq!(next_descrambler.process(raw, context), Symbol::Data(byte));
            }
        }
    }
}

#[test]
fn qualified_receive_evidence_survives_framed_traffic_and_counts_saturate() {
    let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut wire = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    wire.idles(&mut handshake, 8);
    // Command interpretation/CRC is outside this unit; every framed symbol must survive.
    for symbol in [COM, Symbol::Data(0), Symbol::Data(0x12), SKP] {
        wire.deliver(&mut handshake, symbol, Gen1IdleContext::Framed);
        assert_counts(&handshake, 8, 0);
    }
    transmit(&mut handshake, 100);
    wire.idles(&mut handshake, 100);
    assert_counts(&handshake, 8, 16);
}

#[test]
fn coding_errors_preserve_sources_and_require_external_state_reestablishment() {
    for qualified in [false, true] {
        for disparity_error in [false, true] {
            let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
            let mut wire = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
            wire.idles(&mut handshake, if qualified { 8 } else { 7 });
            transmit(&mut handshake, 5);
            let prior_disparity = handshake.running_disparity();
            let (word, cause) = if disparity_error {
                let opposite = match prior_disparity {
                    RunningDisparity::Negative => RunningDisparity::Positive,
                    RunningDisparity::Positive => RunningDisparity::Negative,
                };
                let bad_com = Encoder::new(opposite).encode(COM);
                (
                    bad_com,
                    CodecError::RunningDisparityMismatch {
                        codeword: bad_com.get(),
                        expected: prior_disparity,
                    },
                )
            } else {
                (
                    CodeWord10::new(0).expect("ten-bit value"),
                    CodecError::InvalidCodeWord(0),
                )
            };
            let failure = handshake
                .receive(word, Gen1IdleContext::Unframed)
                .expect_err("bad coding");
            assert_eq!(failure, Gen1IdleError::Codec(cause));
            assert_eq!(
                failure
                    .source()
                    .and_then(|source| source.downcast_ref::<CodecError>()),
                Some(&cause)
            );
            assert_eq!(
                handshake.running_disparity(),
                prior_disparity,
                "failed decode does not advance disparity"
            );
            assert_counts(&handshake, if qualified { 8 } else { 0 }, 5);
            let valid = wire.encode(IDLE, Gen1IdleContext::Unframed);
            let blocked = handshake
                .receive(valid, Gen1IdleContext::Unframed)
                .expect_err("state is unknown");
            assert_eq!(blocked, Gen1IdleError::CodingStateLost(cause));
            assert_eq!(
                blocked
                    .source()
                    .and_then(|source| source.downcast_ref::<CodecError>()),
                Some(&cause)
            );
            assert_eq!(
                handshake.running_disparity(),
                prior_disparity,
                "blocked input is not consumed"
            );
            transmit(&mut handshake, 11);
            assert_counts(&handshake, if qualified { 8 } else { 0 }, 16);
            assert_eq!(
                handshake
                    .into_coding_state()
                    .expect_err("unsafe state handoff"),
                Gen1IdleError::CodingStateLost(cause)
            );
        }
    }
}

#[test]
fn reset_clears_candidate_completion_and_poison_and_replaces_policy_and_coding_state() {
    for qualified in [false, true] {
        for poison in [false, true] {
            let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
            let mut initial_wire =
                Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
            initial_wire.idles(&mut handshake, if qualified { 8 } else { 7 });
            transmit(&mut handshake, 16);
            if poison {
                assert_eq!(
                    handshake.receive(
                        CodeWord10::new(0).expect("ten bits"),
                        Gen1IdleContext::Unframed
                    ),
                    Err(Gen1IdleError::Codec(CodecError::InvalidCodeWord(0)))
                );
            }
            let mut replacement_wire =
                Wire::new(RunningDisparity::Positive, Gen1IdleScrambling::Disabled);
            let mut replacement_decoder = Decoder::new(RunningDisparity::Positive);
            let mut replacement_scrambler = Gen1Scrambler::new();
            for symbol in [COM, Symbol::Data(0xa5), Symbol::Data(0xff)] {
                let word = replacement_wire.encode(symbol, Gen1IdleContext::Training);
                let raw = replacement_decoder
                    .decode(word)
                    .expect("replacement coding");
                assert_eq!(
                    replacement_scrambler.process(raw, Gen1Context::Training),
                    symbol
                );
            }
            handshake.reset(
                replacement_decoder,
                replacement_scrambler,
                Gen1IdleScrambling::Disabled,
            );
            assert_counts(&handshake, 0, 0);
            transmit(&mut handshake, 16);
            assert_counts(&handshake, 0, 0);
            replacement_wire.idles(&mut handshake, 8);
            transmit(&mut handshake, 16);
            assert_counts(&handshake, 8, 16);
        }
    }
}

#[test]
fn valid_coding_can_be_handed_off_before_handshake_completion() {
    let handshake = fresh(RunningDisparity::Positive, Gen1IdleScrambling::Enabled);
    let (mut decoder, mut descrambler) = handshake
        .into_coding_state()
        .expect("handoff is not a transition");
    let mut wire = Wire::new(RunningDisparity::Positive, Gen1IdleScrambling::Enabled);
    let word = wire.encode(Symbol::Data(0x5a), Gen1IdleContext::Unframed);
    let raw = decoder.decode(word).expect("same disparity");
    assert_eq!(
        descrambler.process(raw, Gen1Context::Normal),
        Symbol::Data(0x5a)
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("injected bit transport failure")]
struct TransportError;

fn send_idle(
    handshake: &mut Gen1IdleHandshake,
    wire: &mut Wire,
    fail_at: Option<usize>,
) -> Result<(), TransportError> {
    let word = wire.encode(IDLE, Gen1IdleContext::Unframed);
    for (index, _bit) in word.bits().into_iter().enumerate() {
        if fail_at == Some(index) {
            return Err(TransportError);
        }
    }
    handshake.idle_transmitted();
    Ok(())
}

#[test]
fn failed_and_partial_transport_sends_do_not_earn_completion_credit() {
    let mut handshake = fresh(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut peer = Wire::new(RunningDisparity::Negative, Gen1IdleScrambling::Enabled);
    let mut local = Wire::new(RunningDisparity::Positive, Gen1IdleScrambling::Enabled);
    peer.idles(&mut handshake, 8);
    for index in 0..10 {
        assert_eq!(
            send_idle(&mut handshake, &mut local, Some(index)),
            Err(TransportError)
        );
        assert_counts(&handshake, 8, 0);
    }
    for _ in 0..15 {
        assert_eq!(send_idle(&mut handshake, &mut local, None), Ok(()));
    }
    assert_counts(&handshake, 8, 15);
    assert_eq!(send_idle(&mut handshake, &mut local, None), Ok(()));
    assert_counts(&handshake, 8, 16);
}

#[test]
fn two_peers_exchange_idle_with_independent_disparities_and_complete_send_events() {
    for mode in MODES {
        let mut first = fresh(RunningDisparity::Positive, mode);
        let mut second = fresh(RunningDisparity::Negative, mode);
        let mut first_tx = Wire::new(RunningDisparity::Negative, mode);
        let mut second_tx = Wire::new(RunningDisparity::Positive, mode);
        for _ in 0..16 {
            first_tx.deliver(&mut second, IDLE, Gen1IdleContext::Unframed);
            first.idle_transmitted();
            second_tx.deliver(&mut first, IDLE, Gen1IdleContext::Unframed);
            second.idle_transmitted();
        }
        assert_counts(&first, 8, 15);
        assert_counts(&second, 8, 16);
        first_tx.deliver(&mut second, IDLE, Gen1IdleContext::Unframed);
        first.idle_transmitted();
        assert_counts(&first, 8, 16);
        assert_counts(&second, 8, 16);
    }
}
