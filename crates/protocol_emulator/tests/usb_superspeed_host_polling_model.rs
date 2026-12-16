// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-API integration tests for the bounded downstream SuperSpeed Gen 1x1 Polling model.

#![cfg(test)]

use std::error::Error;
use std::time::Duration;

use protocol_emulator::usb::superspeed::idle::{
    Gen1IdleContext, Gen1IdleError, Gen1IdleScrambling,
};
use protocol_emulator::usb::superspeed::link_commands::{
    Gen1HeaderSequenceNumber, Gen1LinkCommand, Gen1LinkDecoder, Gen1LinkScrambling,
};
use protocol_emulator::usb::superspeed::ordered_sets::{
    Gen1OrderedSet, Gen1TrainingEvent, LinkConfiguration, OrderedSetError,
};
use protocol_emulator::usb::superspeed::polling::{
    Gen1HostPolling, Gen1HostPollingError, Gen1HostPollingState as State, Gen1PollingDirective,
    Gen1PollingInput, Gen1PollingOperation as Operation, Gen1PollingRecoveryState as Recovery,
    Gen1PollingTimeoutCount as Timeouts, Gen1PollingTransition,
    Gen1PollingTransitionCause as Cause,
};
use protocol_emulator::usb::superspeed::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler,
    RunningDisparity, Symbol,
};

const ZERO: Duration = Duration::ZERO;
const NORMAL: LinkConfiguration = LinkConfiguration::from_bits(0);
const NEGATIVE: RunningDisparity = RunningDisparity::Negative;

const fn change(from: State, to: State, cause: Cause) -> Gen1PollingTransition {
    Gen1PollingTransition { from, to, cause }
}

fn received<T: std::fmt::Debug>(input: Gen1PollingInput<T>) -> (T, Option<Gen1PollingTransition>) {
    match input {
        Gen1PollingInput::Received { value, transition } => (value, transition),
        unexpected => panic!("the code group should have been consumed, got {unexpected:?}"),
    }
}

struct Link {
    host: Gen1HostPolling,
    encoder: Encoder,
    scrambler: Gen1Scrambler,
}

impl Link {
    fn new(timeouts: Timeouts, disparity: RunningDisparity, local: Gen1IdleScrambling) -> Self {
        let mut encoder = Encoder::new(disparity);
        let mut scrambler = Gen1Scrambler::new();
        let mut decoder = Decoder::new(disparity);
        let mut descrambler = Gen1Scrambler::new();
        // Model the external handoff after real training coding, not an assumed fresh LFSR.
        for word in Gen1OrderedSet::Tseq.encode(&mut encoder, &mut scrambler) {
            let symbol = decoder.decode(word).expect("external TSEQ must decode");
            descrambler.process(symbol, Gen1Context::Training);
        }
        Self {
            host: Gen1HostPolling::new(ZERO, timeouts, decoder, descrambler, local),
            encoder,
            scrambler,
        }
    }

    fn fresh() -> Self {
        Self::new(Timeouts::Zero, NEGATIVE, Gen1IdleScrambling::Enabled)
    }

    fn reacquired_coding(&mut self) -> (Decoder, Gen1Scrambler) {
        let mut decoder = Decoder::new(self.encoder.running_disparity());
        let mut descrambler = Gen1Scrambler::new();
        // A real COM/TSEQ observation establishes the new LFSR and running disparity.
        for word in Gen1OrderedSet::Tseq.encode(&mut self.encoder, &mut self.scrambler) {
            let symbol = decoder
                .decode(word)
                .expect("external TSEQ must establish coding");
            descrambler.process(symbol, Gen1Context::Training);
        }
        (decoder, descrambler)
    }

    fn lose_coding(&mut self, now: Duration) {
        let word = CodeWord10::new(0).expect("ten-bit invalid group");
        let cause = CodecError::InvalidCodeWord(0);
        match self.host.state() {
            State::Active | State::Configuration => assert_eq!(
                self.host.receive_training(now, word),
                Err(Gen1HostPollingError::Training(OrderedSetError::Codec(
                    cause
                ))),
                "coding fault must be reported before recovery"
            ),
            State::Idle => assert_eq!(
                self.host.receive_idle(now, word, Gen1IdleContext::Unframed),
                Err(Gen1HostPollingError::Idle(Gen1IdleError::Codec(cause))),
                "Idle coding fault must be reported before recovery"
            ),
            _ => panic!("fixture fault needs a modeled receive state"),
        }
        assert_eq!(
            self.host.recovery_state(),
            Recovery::AwaitingReceiveCoding(cause),
            "failure must explicitly await caller-established coding"
        );
    }

    fn set(&mut self, now: Duration, set: Gen1OrderedSet) -> Option<Gen1PollingTransition> {
        let mut transition = None;
        let words = set.encode(&mut self.encoder, &mut self.scrambler);
        for (index, word) in words.iter().copied().enumerate() {
            assert_eq!(
                transition, None,
                "a transition must not precede the set's final symbol"
            );
            let (event, progress) = received(
                self.host
                    .receive_training(now, word)
                    .expect("valid training set must be accepted"),
            );
            assert_eq!(
                event,
                if index + 1 == words.len() {
                    Gen1TrainingEvent::OrderedSet(set)
                } else {
                    Gen1TrainingEvent::Pending
                },
                "training must preserve the existing receiver's per-symbol events"
            );
            transition = progress;
        }
        assert_eq!(
            self.host.running_disparity(),
            Some(self.encoder.running_disparity()),
            "both training receivers must preserve wire disparity"
        );
        transition
    }

    fn configuration(&mut self, now: Duration) {
        for count in 1..=8 {
            assert_eq!(
                self.set(now, Gen1OrderedSet::Ts1(NORMAL)),
                if count == 8 {
                    Some(change(
                        State::Active,
                        State::Configuration,
                        Cause::ActiveHandshake,
                    ))
                } else {
                    None
                },
                "Active must require exactly eight matching sets"
            );
        }
    }

    fn receive_ts2(&mut self, now: Duration, count: usize, configuration: LinkConfiguration) {
        for _ in 0..count {
            assert_eq!(
                self.set(now, Gen1OrderedSet::Ts2(configuration)),
                None,
                "receive evidence alone must not complete Configuration"
            );
        }
    }

    fn send_ts2(&mut self, now: Duration, count: usize) -> Option<Gen1PollingTransition> {
        let mut transition = None;
        for _ in 0..count {
            assert_eq!(
                transition, None,
                "only the final completion may change state"
            );
            transition = self
                .host
                .ts2_transmitted(now)
                .expect("legal TS2 completion");
        }
        transition
    }

    fn idle(&mut self, now: Duration, configuration: LinkConfiguration) {
        self.receive_ts2(now, 8, configuration);
        assert_eq!(
            self.send_ts2(now, 16),
            Some(change(
                State::Configuration,
                State::Idle,
                Cause::ConfigurationHandshake
            )),
            "Configuration must wait for all sixteen completed sends"
        );
    }

    fn symbol(
        &mut self,
        now: Duration,
        symbol: Symbol,
        context: Gen1IdleContext,
    ) -> Option<Gen1PollingTransition> {
        let policy = self
            .host
            .idle_scrambling()
            .expect("Idle policy must be selected");
        let coding =
            if policy == Gen1IdleScrambling::Disabled || context == Gen1IdleContext::Training {
                Gen1Context::Training
            } else {
                Gen1Context::Normal
            };
        let word = self.encoder.encode(self.scrambler.process(symbol, coding));
        let (decoded, transition) = received(
            self.host
                .receive_idle(now, word, context)
                .expect("valid Idle-phase input must decode"),
        );
        assert_eq!(
            decoded, symbol,
            "every Idle-phase symbol must be returned to the caller"
        );
        transition
    }

    fn receive_idles(&mut self, now: Duration, count: usize) -> Option<Gen1PollingTransition> {
        let mut transition = None;
        for _ in 0..count {
            assert_eq!(transition, None, "only the final Idle may change state");
            transition = self.symbol(now, Symbol::Data(0), Gen1IdleContext::Unframed);
        }
        transition
    }

    fn send_idles(&mut self, now: Duration, count: usize) -> Option<Gen1PollingTransition> {
        let mut transition = None;
        for _ in 0..count {
            assert_eq!(transition, None, "only the final send may change state");
            transition = self
                .host
                .idle_transmitted(now)
                .expect("legal Idle completion");
        }
        transition
    }

    fn u0(&mut self, now: Duration) {
        assert_eq!(
            self.receive_idles(now, 8),
            None,
            "local sends are still required"
        );
        assert_eq!(
            self.send_idles(now, 16),
            Some(change(State::Idle, State::U0, Cause::IdleHandshake)),
            "both Idle conditions must complete U0 entry"
        );
    }
}

fn at_state(state: State) -> Link {
    let mut link = Link::fresh();
    match state {
        State::Active => {}
        State::Configuration => link.configuration(ZERO),
        State::Idle => {
            link.configuration(ZERO);
            link.idle(ZERO, NORMAL);
        }
        State::U0 => {
            link.configuration(ZERO);
            link.idle(ZERO, NORMAL);
            link.u0(ZERO);
        }
        State::RxDetect => {
            link.host
                .advance_time(Duration::from_millis(12))
                .expect("first timeout");
        }
        State::Inactive => {
            link.host = Gen1HostPolling::new(
                ZERO,
                Timeouts::Two,
                Decoder::new(NEGATIVE),
                Gen1Scrambler::new(),
                Gen1IdleScrambling::Enabled,
            );
            link.host
                .advance_time(Duration::from_millis(12))
                .expect("third timeout");
        }
        State::Disabled => {
            link.host
                .direct(ZERO, Gen1PollingDirective::Disable)
                .expect("disable exit");
        }
        _ => panic!("fixture must name an implemented state"),
    }
    assert_eq!(
        link.host.state(),
        state,
        "fixture must enter its requested state"
    );
    link
}

#[test]
fn active_and_configuration_have_independent_receive_windows() {
    let mut link = Link::fresh();
    link.configuration(ZERO);
    assert_eq!(
        link.send_ts2(ZERO, 20),
        None,
        "pre-receive sends earn no credit"
    );
    link.receive_ts2(ZERO, 7, NORMAL);
    assert_eq!(
        link.send_ts2(ZERO, 16),
        None,
        "seven new TS2s cannot inherit Active's eight sets"
    );
    assert_eq!(
        link.set(ZERO, Gen1OrderedSet::Ts2(NORMAL)),
        Some(change(
            State::Configuration,
            State::Idle,
            Cause::ConfigurationHandshake
        )),
        "the eighth new received set may complete last"
    );
}

#[test]
fn active_accepts_ts2_and_preserves_a_run_across_skp() {
    let mut link = Link::fresh();
    for _ in 0..4 {
        assert_eq!(
            link.set(ZERO, Gen1OrderedSet::Ts2(NORMAL)),
            None,
            "partial Active run"
        );
    }
    assert_eq!(
        link.set(ZERO, Gen1OrderedSet::Skp),
        None,
        "SKP must not qualify or break training"
    );
    for _ in 0..3 {
        assert_eq!(
            link.set(ZERO, Gen1OrderedSet::Ts2(NORMAL)),
            None,
            "still fewer than eight"
        );
    }
    assert_eq!(
        link.set(ZERO, Gen1OrderedSet::Ts2(NORMAL)),
        Some(change(
            State::Active,
            State::Configuration,
            Cause::ActiveHandshake
        )),
        "a peer that advanced first may supply TS2 during Active"
    );
}

#[test]
fn active_restarts_on_changed_controls_different_training_kind_or_tseq() {
    for interruption in [
        Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(8)),
        Gen1OrderedSet::Ts2(NORMAL),
        Gen1OrderedSet::Tseq,
    ] {
        let mut link = Link::fresh();
        for _ in 0..7 {
            assert_eq!(
                link.set(ZERO, Gen1OrderedSet::Ts1(NORMAL)),
                None,
                "initial partial run"
            );
        }
        assert_eq!(
            link.set(ZERO, interruption),
            None,
            "interruption cannot finish the old run"
        );
        link.configuration(ZERO);
    }
}

#[test]
fn configuration_requires_all_sixteen_post_receive_completions() {
    let mut link = at_state(State::Configuration);
    assert_eq!(
        link.send_ts2(ZERO, 16),
        None,
        "sends before first TS2 cannot count"
    );
    link.receive_ts2(ZERO, 8, NORMAL);
    assert_eq!(
        link.send_ts2(ZERO, 15),
        None,
        "fifteen credited sends are insufficient"
    );
    assert_eq!(
        link.host.state(),
        State::Configuration,
        "must not enter Idle early"
    );
    assert_eq!(
        link.send_ts2(ZERO, 1),
        Some(change(
            State::Configuration,
            State::Idle,
            Cause::ConfigurationHandshake
        )),
        "the sixteenth credited completion must enter Idle"
    );
}

#[test]
fn configuration_changed_controls_discard_the_prior_transmit_window() {
    let mut link = at_state(State::Configuration);
    link.receive_ts2(ZERO, 7, NORMAL);
    assert_eq!(
        link.send_ts2(ZERO, 16),
        None,
        "initial run is still incomplete"
    );
    let changed = LinkConfiguration::from_bits(8);
    link.receive_ts2(ZERO, 8, changed);
    assert_eq!(
        link.send_ts2(ZERO, 15),
        None,
        "old transmission credit must have been discarded"
    );
    assert_eq!(
        link.send_ts2(ZERO, 1),
        Some(change(
            State::Configuration,
            State::Idle,
            Cause::ConfigurationHandshake
        )),
        "the changed run needs its own sixteen completions"
    );
    assert_eq!(
        link.host.peer_configuration(),
        Some(changed),
        "retain the final qualifying controls"
    );
}

#[test]
fn configuration_skp_preserves_receive_and_transmit_evidence() {
    let mut link = at_state(State::Configuration);
    link.receive_ts2(ZERO, 4, NORMAL);
    assert_eq!(
        link.send_ts2(ZERO, 16),
        None,
        "receive run remains incomplete"
    );
    assert_eq!(
        link.set(ZERO, Gen1OrderedSet::Skp),
        None,
        "SKP preserves the run"
    );
    for _ in 0..3 {
        assert_eq!(
            link.set(ZERO, Gen1OrderedSet::Ts2(NORMAL)),
            None,
            "not yet eight sets"
        );
    }
    assert_eq!(
        link.set(ZERO, Gen1OrderedSet::Ts2(NORMAL)),
        Some(change(
            State::Configuration,
            State::Idle,
            Cause::ConfigurationHandshake
        )),
        "SKP must not require new transmit completions"
    );
}

#[test]
fn idle_requires_both_thresholds_and_excludes_pre_receive_sends() {
    let mut link = at_state(State::Idle);
    assert_eq!(
        link.send_idles(ZERO, 16),
        None,
        "pre-receive Idle sends do not count"
    );
    assert_eq!(
        link.receive_idles(ZERO, 7),
        None,
        "seven received Idles are insufficient"
    );
    assert_eq!(
        link.send_idles(ZERO, 15),
        None,
        "fifteen post-receive sends are insufficient"
    );
    assert_eq!(
        link.receive_idles(ZERO, 1),
        None,
        "receive evidence cannot replace the last send"
    );
    assert_eq!(
        link.send_idles(ZERO, 1),
        Some(change(State::Idle, State::U0, Cause::IdleHandshake)),
        "the final send completes the two-sided Idle handshake"
    );
}

#[test]
fn idle_can_complete_on_receive_after_an_interrupted_run() {
    let mut link = at_state(State::Idle);
    assert_eq!(
        link.receive_idles(ZERO, 1),
        None,
        "first Idle opens transmit credit"
    );
    assert_eq!(
        link.send_idles(ZERO, 16),
        None,
        "receive run has not qualified"
    );
    assert_eq!(
        link.symbol(ZERO, Symbol::Data(1), Gen1IdleContext::Unframed),
        None,
        "nonzero data interrupts"
    );
    assert_eq!(
        link.receive_idles(ZERO, 8),
        Some(change(State::Idle, State::U0, Cause::IdleHandshake)),
        "an interruption must not discard the first-Idle transmit window"
    );
}

#[test]
fn framed_zeroes_and_residual_training_do_not_open_the_idle_window() {
    let mut link = at_state(State::Idle);
    for context in [Gen1IdleContext::Framed, Gen1IdleContext::Training] {
        for _ in 0..8 {
            assert_eq!(
                link.symbol(ZERO, Symbol::Data(0), context),
                None,
                "only unframed zero is Idle"
            );
        }
    }
    assert_eq!(
        link.send_idles(ZERO, 16),
        None,
        "no real Idle has opened transmit credit"
    );
    assert_eq!(
        link.receive_idles(ZERO, 8),
        None,
        "the earlier framed zeroes earned no send credit"
    );
    assert_eq!(
        link.send_idles(ZERO, 16),
        Some(change(State::Idle, State::U0, Cause::IdleHandshake)),
        "normal unframed Idle must still complete"
    );
}

#[test]
fn early_lgood_is_returned_for_the_existing_link_command_parser() {
    let mut link = at_state(State::Idle);
    let command =
        Gen1LinkCommand::Lgood(Gen1HeaderSequenceNumber::new(7).expect("three-bit sequence"));
    let words = command.encode(
        &mut link.encoder,
        &mut link.scrambler,
        Gen1LinkScrambling::Enabled,
    );
    let mut symbols = Vec::new();
    for word in words {
        let (symbol, transition) = received(
            link.host
                .receive_idle(ZERO, word, Gen1IdleContext::Framed)
                .expect("early command must decode"),
        );
        assert_eq!(transition, None, "early command cannot complete Idle");
        symbols.push(symbol);
    }
    assert_eq!(
        Gen1LinkCommand::decode(&symbols),
        Ok(command),
        "no early advertisement symbol may be lost"
    );
    assert_eq!(
        link.send_idles(ZERO, 16),
        None,
        "framed command zeroes are not Idle"
    );
    link.u0(ZERO);
}

#[test]
fn u0_handoff_preserves_noninitial_coding_and_both_scrambling_modes() {
    for disparity in [RunningDisparity::Negative, RunningDisparity::Positive] {
        for (local, peer_bits, expected) in [
            (Gen1IdleScrambling::Enabled, 0, Gen1IdleScrambling::Enabled),
            (Gen1IdleScrambling::Enabled, 8, Gen1IdleScrambling::Disabled),
            (
                Gen1IdleScrambling::Disabled,
                0,
                Gen1IdleScrambling::Disabled,
            ),
        ] {
            let mut link = Link::new(Timeouts::Two, disparity, local);
            link.configuration(ZERO);
            link.idle(ZERO, LinkConfiguration::from_bits(peer_bits));
            assert_eq!(
                link.host.idle_scrambling(),
                Some(expected),
                "local or peer disable selects bypass"
            );
            link.u0(ZERO);
            assert_eq!(
                link.host.timeout_count(),
                Timeouts::Zero,
                "U0 clears cPollingTimeout"
            );
            let (decoder, descrambler, policy) =
                link.host.into_coding_state().expect("U0 coding handoff");
            assert_eq!(policy, expected, "handoff must carry the selected policy");
            let link_policy = if policy == Gen1IdleScrambling::Enabled {
                Gen1LinkScrambling::Enabled
            } else {
                Gen1LinkScrambling::Disabled
            };
            let mut receiver = Gen1LinkDecoder::new(decoder, descrambler, link_policy);
            let command = Gen1LinkCommand::Lup;
            let words = command.encode(&mut link.encoder, &mut link.scrambler, link_policy);
            assert_eq!(
                receiver.decode_command(&words),
                Ok(command),
                "handoff must not reseed coding state"
            );
        }
    }
}

#[test]
fn peer_reset_or_loopback_requires_external_policy_instead_of_u0_or_timeout() {
    for bits in [1, 4, 0xec] {
        let mut link = at_state(State::Configuration);
        let configuration = LinkConfiguration::from_bits(bits);
        link.idle(ZERO, configuration);
        let expected = Gen1HostPollingError::ExternalControlRequired { configuration };
        assert_eq!(
            link.host.advance_time(Duration::from_millis(20)),
            Err(expected),
            "unsupported branch must not become a fake timeout"
        );
        assert_eq!(
            link.host.idle_transmitted(ZERO),
            Err(expected),
            "unsupported branch cannot earn Idle sends"
        );
        let word = link.encoder.encode(Symbol::Data(0));
        assert_eq!(
            link.host
                .receive_idle(ZERO, word, Gen1IdleContext::Unframed),
            Err(expected),
            "unsupported branch cannot consume Idle"
        );

        assert_eq!(
            link.host.state(),
            State::Idle,
            "unsupported controls leave the handoff at Polling.Idle"
        );
        assert_eq!(
            link.host.peer_configuration(),
            Some(configuration),
            "retain raw controls for external policy"
        );
        let (_, _, policy) = link
            .host
            .into_coding_state()
            .expect("external control handoff must retain coding");
        assert_eq!(
            policy,
            if bits & 8 == 0 {
                Gen1IdleScrambling::Enabled
            } else {
                Gen1IdleScrambling::Disabled
            },
            "external policy gets selected scrambling"
        );
    }
}

#[test]
fn observers_report_only_the_state_retained_by_each_phase() {
    for state in [
        State::Active,
        State::Configuration,
        State::Idle,
        State::U0,
        State::RxDetect,
        State::Inactive,
        State::Disabled,
    ] {
        let link = at_state(state);
        let qualified = matches!(state, State::Idle | State::U0);
        assert_eq!(
            link.host.peer_configuration(),
            qualified.then_some(NORMAL),
            "only Idle and U0 retain the qualifying peer configuration"
        );
        assert_eq!(
            link.host.idle_scrambling(),
            qualified.then_some(Gen1IdleScrambling::Enabled),
            "scrambling policy is selected only after Configuration completes"
        );
        let has_coding = matches!(
            state,
            State::Active | State::Configuration | State::Idle | State::U0
        );
        assert_eq!(
            link.host.running_disparity(),
            has_coding.then_some(link.encoder.running_disparity()),
            "external exit states discard RX coding rather than reporting stale disparity"
        );
    }
}

#[test]
fn directives_remain_available_after_peer_controls_require_external_policy() {
    for bits in [1, 4, 0xec] {
        for prior in [Timeouts::Zero, Timeouts::One, Timeouts::Two] {
            for (directive, destination, cause) in [
                (
                    Gen1PollingDirective::Disable,
                    State::Disabled,
                    Cause::Disable,
                ),
                (
                    Gen1PollingDirective::WarmReset,
                    State::RxDetect,
                    Cause::WarmReset,
                ),
            ] {
                let mut link = Link::new(prior, NEGATIVE, Gen1IdleScrambling::Enabled);
                let configuration = LinkConfiguration::from_bits(bits);
                link.configuration(ZERO);
                link.idle(ZERO, configuration);
                assert_eq!(
                    link.host.advance_time(Duration::from_millis(1)),
                    Err(Gen1HostPollingError::ExternalControlRequired { configuration }),
                    "peer controls must request external policy before the administrative exit"
                );
                assert_eq!(
                    link.host.direct(Duration::from_millis(1), directive),
                    Ok(change(State::Idle, destination, cause)),
                    "pending peer policy must not block Disable or Warm Reset"
                );
                assert_eq!(
                    link.host.state(),
                    destination,
                    "the directive must take effect"
                );
                assert_eq!(
                    link.host.timeout_count(),
                    Timeouts::Zero,
                    "both administrative exits clear prior timeout history"
                );
            }
        }
    }
}

#[test]
fn peer_controls_do_not_change_directive_deadline_ordering() {
    for bits in [1, 4, 0xec] {
        for (prior, destination, after) in [
            (Timeouts::Zero, State::RxDetect, Timeouts::One),
            (Timeouts::One, State::RxDetect, Timeouts::Two),
            (Timeouts::Two, State::Inactive, Timeouts::Zero),
        ] {
            for directive in [
                Gen1PollingDirective::Disable,
                Gen1PollingDirective::WarmReset,
            ] {
                for now in [Duration::from_millis(2), Duration::from_millis(3)] {
                    let mut link = Link::new(prior, NEGATIVE, Gen1IdleScrambling::Enabled);
                    let configuration = LinkConfiguration::from_bits(bits);
                    link.configuration(ZERO);
                    link.idle(ZERO, configuration);
                    assert_eq!(
                        link.host.advance_time(now),
                        Err(Gen1HostPollingError::ExternalControlRequired { configuration }),
                        "ordinary timer service must still defer the unsupported peer branch"
                    );
                    assert_eq!(
                        link.host.direct(now, directive),
                        Ok(change(State::Idle, destination, Cause::Timeout)),
                        "an administrative call must retain the model's exact-or-late deadline convention"
                    );
                    assert_eq!(
                        link.host.state(),
                        destination,
                        "timeout must select its own exit"
                    );
                    assert_eq!(
                        link.host.timeout_count(),
                        after,
                        "a deadline wins without applying the directive's counter reset"
                    );
                }
            }
        }
    }
}

#[test]
fn backwards_directives_after_external_policy_requests_preserve_idle() {
    for bits in [1, 4, 0xec] {
        for directive in [
            Gen1PollingDirective::Disable,
            Gen1PollingDirective::WarmReset,
        ] {
            let mut link = Link::new(Timeouts::One, NEGATIVE, Gen1IdleScrambling::Enabled);
            let entry = Duration::from_millis(4);
            let configuration = LinkConfiguration::from_bits(bits);
            link.configuration(ZERO);
            link.idle(entry, configuration);
            assert_eq!(
                link.host.advance_time(Duration::from_millis(5)),
                Err(Gen1HostPollingError::ExternalControlRequired { configuration }),
                "external-policy error must leave the last accepted time unchanged"
            );
            assert_eq!(
                link.host.direct(Duration::from_millis(3), directive),
                Err(Gen1HostPollingError::NonMonotonicTime {
                    previous: entry,
                    received: Duration::from_millis(3),
                }),
                "administrative availability must not permit clock rollback"
            );
            assert_eq!(
                link.host.state(),
                State::Idle,
                "rejected directive must preserve Idle"
            );
            assert_eq!(
                link.host.timeout_count(),
                Timeouts::One,
                "rejected directive must preserve timeout history"
            );
            assert_eq!(
                link.host.peer_configuration(),
                Some(configuration),
                "rejected directive must preserve the peer policy request"
            );
            let (destination, cause) = match directive {
                Gen1PollingDirective::Disable => (State::Disabled, Cause::Disable),
                Gen1PollingDirective::WarmReset => (State::RxDetect, Cause::WarmReset),
                _ => panic!("fixture uses only the two supported directives"),
            };
            assert_eq!(
                link.host.direct(entry, directive),
                Ok(change(State::Idle, destination, cause)),
                "a valid directive at the last accepted time must still succeed"
            );
        }
    }
}

#[test]
fn directives_remain_available_after_coding_failure_in_each_polling_phase() {
    for state in [State::Active, State::Configuration, State::Idle] {
        for (directive, destination, cause) in [
            (
                Gen1PollingDirective::Disable,
                State::Disabled,
                Cause::Disable,
            ),
            (
                Gen1PollingDirective::WarmReset,
                State::RxDetect,
                Cause::WarmReset,
            ),
        ] {
            let mut link = at_state(state);
            let invalid = CodeWord10::new(0).expect("invalid coding is still a ten-bit value");
            if state == State::Idle {
                assert_eq!(
                    link.host
                        .receive_idle(ZERO, invalid, Gen1IdleContext::Unframed),
                    Err(Gen1HostPollingError::Idle(Gen1IdleError::Codec(
                        CodecError::InvalidCodeWord(0)
                    ))),
                    "Idle coding must fail before the directive"
                );
            } else {
                assert_eq!(
                    link.host.receive_training(ZERO, invalid),
                    Err(Gen1HostPollingError::Training(OrderedSetError::Codec(
                        CodecError::InvalidCodeWord(0)
                    ))),
                    "training coding must fail before the directive"
                );
            }
            assert_eq!(
                link.host.direct(ZERO, directive),
                Ok(change(state, destination, cause)),
                "lost RX coding must not block an administrative exit"
            );
        }
    }
}

#[test]
fn conflicting_reset_and_loopback_ignore_all_controls_but_preserve_the_raw_byte() {
    let mut link = at_state(State::Configuration);
    let raw = LinkConfiguration::from_bits(0xed);
    link.idle(ZERO, raw);
    assert_eq!(
        link.host.peer_configuration(),
        Some(raw),
        "raw reserved and conflicting bits remain inspectable"
    );
    assert_eq!(
        link.host.idle_scrambling(),
        Some(Gen1IdleScrambling::Enabled),
        "the conflicting Disable Scrambling bit must also be ignored"
    );
    link.u0(ZERO);
}

#[test]
fn host_ignores_retimer_only_and_reserved_controls_on_the_normal_path() {
    let mut link = at_state(State::Configuration);
    link.idle(ZERO, LinkConfiguration::from_bits(0xf2));
    link.u0(ZERO);
}

#[test]
fn active_deadline_is_inclusive_and_terminal_time_is_unbounded() {
    let start = Duration::from_secs(17);
    let mut host = Gen1HostPolling::new(
        start,
        Timeouts::Zero,
        Decoder::new(NEGATIVE),
        Gen1Scrambler::new(),
        Gen1IdleScrambling::Enabled,
    );
    assert_eq!(
        host.advance_time(start + Duration::from_nanos(11_999_999)),
        Ok(None),
        "Active must not expire before twelve milliseconds"
    );
    assert_eq!(
        host.advance_time(start + Duration::from_millis(12)),
        Ok(Some(change(State::Active, State::RxDetect, Cause::Timeout))),
        "the exact deadline expires"
    );
    assert_eq!(
        host.timeout_count(),
        Timeouts::One,
        "first timeout increments the counter"
    );
    assert_eq!(
        host.advance_time(Duration::MAX),
        Ok(None),
        "external states must not acquire another Polling timer"
    );
}

#[test]
fn configuration_restarts_its_own_twelve_ms_timer() {
    let mut link = Link::fresh();
    link.configuration(Duration::from_millis(7));
    assert_eq!(
        link.host.advance_time(Duration::from_nanos(18_999_999)),
        Ok(None),
        "Active's original deadline must not leak into Configuration"
    );
    assert_eq!(
        link.host.advance_time(Duration::from_millis(19)),
        Ok(Some(change(
            State::Configuration,
            State::RxDetect,
            Cause::Timeout
        ))),
        "Configuration deadline is measured from entry"
    );
}

#[test]
fn idle_restarts_its_own_two_ms_timer() {
    let mut link = Link::fresh();
    link.configuration(Duration::from_millis(3));
    link.idle(Duration::from_millis(7), NORMAL);
    assert_eq!(
        link.host.advance_time(Duration::from_nanos(8_999_999)),
        Ok(None),
        "Idle must retain its own full two milliseconds"
    );
    assert_eq!(
        link.host.advance_time(Duration::from_millis(9)),
        Ok(Some(change(State::Idle, State::RxDetect, Cause::Timeout))),
        "Idle expires at its own deadline"
    );
}

#[test]
fn three_strikes_are_shared_across_the_modeled_substates() {
    let mut link = Link::fresh();
    assert_eq!(
        link.host.advance_time(Duration::from_millis(12)),
        Ok(Some(change(State::Active, State::RxDetect, Cause::Timeout))),
        "first strike"
    );
    assert_eq!(
        link.host.timeout_count(),
        Timeouts::One,
        "first strike count"
    );
    link.host
        .resume_active_after_external_polling(
            Duration::from_millis(13),
            Decoder::new(link.encoder.running_disparity()),
            Gen1Scrambler::new(),
        )
        .expect("external reacquisition after first strike");
    link.configuration(Duration::from_millis(14));
    assert_eq!(
        link.host.advance_time(Duration::from_millis(26)),
        Ok(Some(change(
            State::Configuration,
            State::RxDetect,
            Cause::Timeout
        ))),
        "second strike in a different substate"
    );
    assert_eq!(
        link.host.timeout_count(),
        Timeouts::Two,
        "second strike count"
    );
    link.host
        .resume_active_after_external_polling(
            Duration::from_millis(27),
            Decoder::new(link.encoder.running_disparity()),
            Gen1Scrambler::new(),
        )
        .expect("external reacquisition after second strike");
    link.configuration(Duration::from_millis(28));
    link.idle(Duration::from_millis(29), NORMAL);
    assert_eq!(
        link.host.advance_time(Duration::from_millis(31)),
        Ok(Some(change(State::Idle, State::Inactive, Cause::Timeout))),
        "third strike must exit to eSS.Inactive"
    );
    assert_eq!(
        link.host.timeout_count(),
        Timeouts::Zero,
        "eSS.Inactive entry clears the counter"
    );
}

#[test]
fn constructor_can_import_timeouts_from_unmodeled_polling_substates() {
    for (prior, destination, after) in [
        (Timeouts::One, State::RxDetect, Timeouts::Two),
        (Timeouts::Two, State::Inactive, Timeouts::Zero),
    ] {
        let mut link = Link::new(prior, NEGATIVE, Gen1IdleScrambling::Enabled);
        assert_eq!(
            link.host.advance_time(Duration::from_millis(12)),
            Ok(Some(change(State::Active, destination, Cause::Timeout))),
            "imported timeout history must affect the next exit"
        );
        assert_eq!(
            link.host.timeout_count(),
            after,
            "counter must reflect the selected exit"
        );
    }
}

#[test]
fn directives_in_each_polling_substate_clear_timeout_history() {
    for state in [State::Active, State::Configuration, State::Idle] {
        for (directive, destination, cause) in [
            (
                Gen1PollingDirective::Disable,
                State::Disabled,
                Cause::Disable,
            ),
            (
                Gen1PollingDirective::WarmReset,
                State::RxDetect,
                Cause::WarmReset,
            ),
        ] {
            let mut link = Link::new(Timeouts::Two, NEGATIVE, Gen1IdleScrambling::Enabled);
            if state != State::Active {
                link.configuration(ZERO);
            }
            if state == State::Idle {
                link.idle(ZERO, NORMAL);
            }
            assert_eq!(
                link.host.direct(ZERO, directive),
                Ok(change(state, destination, cause)),
                "a legal downstream directive must select its external exit"
            );
            assert_eq!(
                link.host.timeout_count(),
                Timeouts::Zero,
                "Warm Reset and eSS.Disabled reset cPollingTimeout"
            );
        }
    }
}

#[test]
fn directives_at_a_deadline_do_not_override_the_timeout() {
    for (state, deadline) in [
        (State::Active, 12),
        (State::Configuration, 12),
        (State::Idle, 2),
    ] {
        let mut link = at_state(state);
        assert_eq!(
            link.host.direct(
                Duration::from_millis(deadline),
                Gen1PollingDirective::Disable
            ),
            Ok(change(state, State::RxDetect, Cause::Timeout)),
            "deadline ordering must be deterministic for directives too"
        );
        assert_eq!(
            link.host.timeout_count(),
            Timeouts::One,
            "the unconsumed directive must not clear timeout history"
        );
    }
}

#[test]
fn a_final_active_code_group_at_the_deadline_is_not_consumed() {
    let mut link = Link::fresh();
    for _ in 0..7 {
        assert_eq!(
            link.set(ZERO, Gen1OrderedSet::Ts1(NORMAL)),
            None,
            "partial run"
        );
    }
    let words = Gen1OrderedSet::Ts1(NORMAL).encode(&mut link.encoder, &mut link.scrambler);
    for word in &words[..15] {
        received(
            link.host
                .receive_training(ZERO, *word)
                .expect("valid final-set prefix"),
        );
    }
    assert_eq!(
        link.host
            .receive_training(Duration::from_millis(12), words[15]),
        Ok(Gen1PollingInput::TimedOut(change(
            State::Active,
            State::RxDetect,
            Cause::Timeout
        ))),
        "the documented deadline priority must prevent late qualification"
    );
}

#[test]
fn last_ts2_and_idle_completions_at_the_deadline_are_not_credited() {
    let mut configuration = at_state(State::Configuration);
    configuration.receive_ts2(ZERO, 8, NORMAL);
    assert_eq!(
        configuration.send_ts2(ZERO, 15),
        None,
        "one completion remains"
    );
    assert_eq!(
        configuration
            .host
            .ts2_transmitted(Duration::from_millis(12)),
        Ok(Some(change(
            State::Configuration,
            State::RxDetect,
            Cause::Timeout
        ))),
        "a late TS2 cannot authorize Idle"
    );
    let mut idle = at_state(State::Idle);
    assert_eq!(
        idle.receive_idles(ZERO, 8),
        None,
        "local sends are still required"
    );
    assert_eq!(
        idle.send_idles(ZERO, 15),
        None,
        "one Idle completion remains"
    );
    assert_eq!(
        idle.host.idle_transmitted(Duration::from_millis(2)),
        Ok(Some(change(State::Idle, State::RxDetect, Cause::Timeout))),
        "a late Idle completion cannot authorize U0"
    );
}

#[test]
fn last_received_idle_at_the_deadline_is_not_consumed() {
    let mut link = at_state(State::Idle);
    assert_eq!(
        link.receive_idles(ZERO, 7),
        None,
        "one received Idle remains"
    );
    assert_eq!(
        link.send_idles(ZERO, 16),
        None,
        "seven received Idles still block U0"
    );
    let word = link
        .encoder
        .encode(link.scrambler.process(Symbol::Data(0), Gen1Context::Normal));
    assert_eq!(
        link.host
            .receive_idle(Duration::from_millis(2), word, Gen1IdleContext::Unframed),
        Ok(Gen1PollingInput::TimedOut(change(
            State::Idle,
            State::RxDetect,
            Cause::Timeout
        ))),
        "the eighth Idle at the deadline must be left unconsumed"
    );
}

#[test]
fn invalid_operations_in_every_state_are_typed_and_do_not_advance_time() {
    for state in [
        State::Active,
        State::Configuration,
        State::Idle,
        State::U0,
        State::RxDetect,
        State::Inactive,
        State::Disabled,
    ] {
        let mut link = at_state(state);
        let future = Duration::from_secs(100);
        let word = CodeWord10::new(0).expect("ten-bit input");
        let error = |operation| Gen1HostPollingError::InvalidState { operation, state };
        if !matches!(state, State::Active | State::Configuration) {
            assert_eq!(
                link.host.receive_training(future, word),
                Err(error(Operation::ReceiveTraining)),
                "wrong-phase training must fail before touching the clock or decoder"
            );
        }
        if state != State::Configuration {
            assert_eq!(
                link.host.ts2_transmitted(future),
                Err(error(Operation::Ts2Transmitted)),
                "wrong-phase TS2 completion"
            );
        }
        if state != State::Idle {
            assert_eq!(
                link.host
                    .receive_idle(future, word, Gen1IdleContext::Unframed),
                Err(error(Operation::ReceiveIdle)),
                "wrong-phase Idle receive"
            );
            assert_eq!(
                link.host.idle_transmitted(future),
                Err(error(Operation::IdleTransmitted)),
                "wrong-phase Idle completion"
            );
        }
        if !matches!(state, State::Active | State::Configuration | State::Idle) {
            assert_eq!(
                link.host.direct(future, Gen1PollingDirective::Disable),
                Err(error(Operation::Direct)),
                "directives outside modeled Polling are not implemented"
            );
        }
        if state != State::RxDetect {
            assert_eq!(
                link.host.resume_active_after_external_polling(
                    future,
                    Decoder::new(NEGATIVE),
                    Gen1Scrambler::new()
                ),
                Err(error(Operation::ResumeActive)),
                "external resume is valid only after Rx.Detect exit"
            );
        }
        assert_eq!(
            link.host.state(),
            state,
            "invalid operations must preserve the state"
        );
        let unchanged_time = if matches!(state, State::RxDetect | State::Inactive) {
            Duration::from_millis(12)
        } else {
            ZERO
        };
        assert_eq!(
            link.host.advance_time(unchanged_time),
            Ok(None),
            "invalid operations must not advance time"
        );
    }
}

#[test]
fn wrong_phase_dispatch_precedes_backwards_time_and_latched_coding_errors() {
    for state in [
        State::Active,
        State::Configuration,
        State::Idle,
        State::U0,
        State::RxDetect,
        State::Inactive,
        State::Disabled,
    ] {
        let mut link = at_state(state);
        let now = if matches!(state, State::RxDetect | State::Inactive) {
            Duration::from_millis(13)
        } else {
            Duration::from_micros(1)
        };
        assert_eq!(link.host.advance_time(now), Ok(None), "establish the clock");
        let word = CodeWord10::new(0).expect("ten-bit invalid code group");
        let cause = CodecError::InvalidCodeWord(0);
        if matches!(state, State::Active | State::Configuration) {
            assert_eq!(
                link.host.receive_training(now, word),
                Err(Gen1HostPollingError::Training(OrderedSetError::Codec(
                    cause
                ))),
                "latch a training coding failure before the wrong-state calls"
            );
        } else if state == State::Idle {
            assert_eq!(
                link.host.receive_idle(now, word, Gen1IdleContext::Unframed),
                Err(Gen1HostPollingError::Idle(Gen1IdleError::Codec(cause))),
                "latch an Idle coding failure before the wrong-state calls"
            );
        }
        let disparity = link.host.running_disparity();
        let error = |operation| Gen1HostPollingError::InvalidState { operation, state };
        if !matches!(state, State::Active | State::Configuration) {
            assert_eq!(
                link.host.receive_training(ZERO, word),
                Err(error(Operation::ReceiveTraining)),
                "wrong-phase training outranks both backwards time and lost coding"
            );
        }
        if state != State::Configuration {
            assert_eq!(
                link.host.ts2_transmitted(ZERO),
                Err(error(Operation::Ts2Transmitted)),
                "wrong-phase TS2 completion outranks both other errors"
            );
        }
        if state != State::Idle {
            assert_eq!(
                link.host
                    .receive_idle(ZERO, word, Gen1IdleContext::Unframed),
                Err(error(Operation::ReceiveIdle)),
                "wrong-phase Idle receive outranks both other errors"
            );
            assert_eq!(
                link.host.idle_transmitted(ZERO),
                Err(error(Operation::IdleTransmitted)),
                "wrong-phase Idle completion outranks both other errors"
            );
        }
        assert_eq!(
            link.host.state(),
            state,
            "wrong-state calls preserve the phase"
        );
        assert_eq!(
            link.host.running_disparity(),
            disparity,
            "wrong-state calls must not decode their code group"
        );
        assert_eq!(
            link.host.advance_time(now - Duration::from_nanos(1)),
            Err(Gen1HostPollingError::NonMonotonicTime {
                previous: now,
                received: now - Duration::from_nanos(1),
            }),
            "wrong-state calls must not roll back the last accepted timestamp"
        );
    }
}

#[test]
fn coding_handoff_is_rejected_outside_idle_and_u0() {
    for state in [
        State::Active,
        State::Configuration,
        State::RxDetect,
        State::Inactive,
        State::Disabled,
    ] {
        let link = at_state(state);
        let error = link
            .host
            .into_coding_state()
            .expect_err("non-Idle coding handoff must be rejected");
        assert_eq!(
            error,
            Gen1HostPollingError::InvalidState {
                operation: Operation::TakeCodingState,
                state
            },
            "handoff error must identify the state"
        );
    }
}

#[test]
fn backwards_timestamps_are_rejected_before_decoding_or_counting() {
    for state in [State::Active, State::Configuration, State::Idle] {
        let mut link = at_state(state);
        let later = Duration::from_micros(100);
        assert_eq!(
            link.host.advance_time(later),
            Ok(None),
            "establish last accepted time"
        );
        let expected = Gen1HostPollingError::NonMonotonicTime {
            previous: later,
            received: ZERO,
        };
        let word = CodeWord10::new(0).expect("ten-bit invalid code group");
        assert_eq!(
            link.host.advance_time(ZERO),
            Err(expected),
            "timer cannot run backwards"
        );
        assert_eq!(
            link.host.direct(ZERO, Gen1PollingDirective::Disable),
            Err(expected),
            "backwards directive must not disable"
        );
        match state {
            State::Active => assert_eq!(
                link.host.receive_training(ZERO, word),
                Err(expected),
                "backwards input cannot poison coding"
            ),
            State::Configuration => {
                assert_eq!(
                    link.host.receive_training(ZERO, word),
                    Err(expected),
                    "backwards Configuration input cannot poison coding"
                );
                assert_eq!(
                    link.host.ts2_transmitted(ZERO),
                    Err(expected),
                    "backwards completion cannot count"
                );
            }
            State::Idle => {
                assert_eq!(
                    link.host
                        .receive_idle(ZERO, word, Gen1IdleContext::Unframed),
                    Err(expected),
                    "backwards Idle input cannot poison coding"
                );
                assert_eq!(
                    link.host.idle_transmitted(ZERO),
                    Err(expected),
                    "backwards Idle completion cannot count"
                );
            }
            _ => panic!("fixture only uses Polling substates"),
        }
        assert_eq!(
            link.host.state(),
            state,
            "backwards calls must preserve state"
        );
        assert_eq!(
            link.host.advance_time(later),
            Ok(None),
            "equal timestamps remain legal"
        );
    }
}

#[test]
fn backwards_external_resume_preserves_the_timeout_exit() {
    let mut link = at_state(State::RxDetect);
    assert_eq!(
        link.host.resume_active_after_external_polling(
            ZERO,
            Decoder::new(NEGATIVE),
            Gen1Scrambler::new()
        ),
        Err(Gen1HostPollingError::NonMonotonicTime {
            previous: Duration::from_millis(12),
            received: ZERO
        }),
        "external handoff cannot rewind time"
    );
    assert_eq!(
        link.host.state(),
        State::RxDetect,
        "invalid resume must preserve the exit"
    );
}

#[test]
fn active_reacquisition_discards_prior_training_and_preserves_coding_continuity() {
    let mut link = Link::fresh();
    assert_eq!(
        link.host.recovery_state(),
        Recovery::Ready,
        "fresh coding is available"
    );
    for _ in 0..7 {
        link.set(ZERO, Gen1OrderedSet::Ts1(NORMAL));
    }
    link.lose_coding(ZERO);
    let (decoder, descrambler) = link.reacquired_coding();
    assert_eq!(
        link.host
            .resume_after_receive_reacquisition(ZERO, decoder, descrambler),
        Ok(None),
        "reacquisition does not imply a substate transition"
    );
    assert_eq!(
        link.host.recovery_state(),
        Recovery::Ready,
        "fault latch is cleared"
    );
    for _ in 0..7 {
        assert_eq!(
            link.set(ZERO, Gen1OrderedSet::Ts1(NORMAL)),
            None,
            "old training evidence must not be reused after a gap"
        );
    }
    assert_eq!(
        link.set(ZERO, Gen1OrderedSet::Ts1(NORMAL)),
        Some(change(
            State::Active,
            State::Configuration,
            Cause::ActiveHandshake
        )),
        "a complete new run advances"
    );
    link.idle(ZERO, NORMAL);
    link.u0(ZERO);
}

#[test]
fn configuration_reacquisition_discards_qualified_receive_and_transmit_evidence() {
    let mut link = at_state(State::Configuration);
    link.receive_ts2(ZERO, 8, NORMAL);
    link.send_ts2(ZERO, 15);
    link.lose_coding(ZERO);
    let (decoder, descrambler) = link.reacquired_coding();
    assert_eq!(
        link.host
            .resume_after_receive_reacquisition(ZERO, decoder, descrambler),
        Ok(None),
        "Configuration can resume with actual coding state"
    );
    assert_eq!(
        link.send_ts2(ZERO, 16),
        None,
        "sends before a new receive earn no credit"
    );
    link.receive_ts2(ZERO, 8, NORMAL);
    assert_eq!(
        link.send_ts2(ZERO, 15),
        None,
        "old fifteen sends were discarded"
    );
    assert_eq!(
        link.send_ts2(ZERO, 1),
        Some(change(
            State::Configuration,
            State::Idle,
            Cause::ConfigurationHandshake
        )),
        "new bidirectional evidence is required"
    );
    link.u0(ZERO);
}

#[test]
fn idle_reacquisition_preserves_negotiated_policy_but_restarts_handshakes() {
    for bits in [0, 8] {
        let mut link = at_state(State::Configuration);
        let peer = LinkConfiguration::from_bits(bits);
        link.idle(ZERO, peer);
        link.receive_idles(ZERO, 8);
        link.send_idles(ZERO, 15);
        let policy = link.host.idle_scrambling();
        link.lose_coding(ZERO);
        let (decoder, descrambler) = link.reacquired_coding();
        assert_eq!(
            link.host
                .resume_after_receive_reacquisition(ZERO, decoder, descrambler),
            Ok(None),
            "Idle can resume without resetting negotiated controls"
        );
        assert_eq!(
            link.host.peer_configuration(),
            Some(peer),
            "raw peer controls survive"
        );
        assert_eq!(
            link.host.idle_scrambling(),
            policy,
            "scrambling policy survives"
        );
        assert_eq!(
            link.send_idles(ZERO, 16),
            None,
            "old receive qualification is discarded"
        );
        assert_eq!(
            link.receive_idles(ZERO, 8),
            None,
            "pre-receive sends earn no credit"
        );
        assert_eq!(
            link.send_idles(ZERO, 15),
            None,
            "old transmit evidence is discarded"
        );
        assert_eq!(
            link.send_idles(ZERO, 1),
            Some(change(State::Idle, State::U0, Cause::IdleHandshake)),
            "both new handshake conditions are needed"
        );
    }
}

#[test]
fn reacquisition_rejects_healthy_coding_and_all_external_exit_states() {
    for state in [
        State::Active,
        State::Configuration,
        State::Idle,
        State::U0,
        State::RxDetect,
        State::Inactive,
        State::Disabled,
    ] {
        let mut link = at_state(state);
        let now = if matches!(state, State::RxDetect | State::Inactive) {
            Duration::from_millis(12)
        } else {
            ZERO
        };
        let expected = if matches!(state, State::Active | State::Configuration | State::Idle) {
            Gen1HostPollingError::ReceiveCodingNotLost
        } else {
            Gen1HostPollingError::InvalidState {
                operation: Operation::RecoverReceiveCoding,
                state,
            }
        };
        assert_eq!(
            link.host.resume_after_receive_reacquisition(
                now,
                Decoder::new(NEGATIVE),
                Gen1Scrambler::new()
            ),
            Err(expected),
            "reacquisition is not an unguarded handshake reset"
        );
        assert_eq!(
            link.host.state(),
            state,
            "invalid recovery leaves state unchanged"
        );
        assert_eq!(
            link.host.advance_time(now),
            Ok(None),
            "invalid recovery leaves time unchanged"
        );
    }
    assert!(
        !Gen1HostPollingError::ReceiveCodingNotLost
            .to_string()
            .is_empty(),
        "healthy-state error has a useful diagnostic"
    );
}

#[test]
fn reacquisition_never_restarts_deadlines_or_erases_timeout_history() {
    for state in [State::Active, State::Configuration, State::Idle] {
        for at_deadline in [false, true] {
            let mut link = Link::new(Timeouts::One, NEGATIVE, Gen1IdleScrambling::Enabled);
            if state != State::Active {
                link.configuration(ZERO);
            }
            if state == State::Idle {
                link.idle(ZERO, NORMAL);
            }
            let observed = Duration::from_micros(1);
            link.lose_coding(observed);
            assert_eq!(
                link.host.resume_after_receive_reacquisition(
                    ZERO,
                    Decoder::new(NEGATIVE),
                    Gen1Scrambler::new()
                ),
                Err(Gen1HostPollingError::NonMonotonicTime {
                    previous: observed,
                    received: ZERO
                }),
                "backwards recovery must retain the fault and time"
            );
            let deadline = Duration::from_millis(if state == State::Idle { 2 } else { 12 });
            let now = if at_deadline { deadline } else { observed };
            let (decoder, descrambler) = link.reacquired_coding();
            let transition = change(state, State::RxDetect, Cause::Timeout);
            assert_eq!(
                link.host
                    .resume_after_receive_reacquisition(now, decoder, descrambler),
                Ok(if at_deadline { Some(transition) } else { None }),
                "original deadline wins over attempted recovery"
            );
            if !at_deadline {
                assert_eq!(
                    link.host.timeout_count(),
                    Timeouts::One,
                    "recovery retains prior count"
                );
                assert_eq!(
                    link.host.advance_time(deadline),
                    Ok(Some(transition)),
                    "recovery must not postpone the deadline"
                );
            }
            assert_eq!(
                link.host.timeout_count(),
                Timeouts::Two,
                "only timeout increments history"
            );
        }
    }
}

#[test]
fn malformed_training_layout_retains_its_typed_source_and_can_resynchronize() {
    let mut link = Link::fresh();
    let comma = link.encoder.encode(
        link.scrambler
            .process(Symbol::Control(ControlSymbol::K28_5), Gen1Context::Training),
    );
    received(
        link.host
            .receive_training(ZERO, comma)
            .expect("comma prefix"),
    );
    let bad_symbol = Symbol::Data(1);
    let word = link
        .encoder
        .encode(link.scrambler.process(bad_symbol, Gen1Context::Training));
    let cause = OrderedSetError::InvalidSymbol {
        index: 1,
        symbol: bad_symbol,
    };
    let error = link
        .host
        .receive_training(ZERO, word)
        .expect_err("malformed layout must be reported");
    assert_eq!(
        error,
        Gen1HostPollingError::Training(cause),
        "retain the ordered-set error"
    );
    assert_eq!(
        error.source().and_then(|source| source.downcast_ref()),
        Some(&cause),
        "standard source chain must retain the typed cause"
    );
    link.configuration(ZERO);
    link.idle(ZERO, NORMAL);
    link.u0(ZERO);
}

#[test]
fn training_codec_failure_requires_reacquisition_but_does_not_stop_the_timer() {
    let mut link = Link::fresh();
    let word = CodeWord10::new(0).expect("ten-bit invalid group");
    let cause = CodecError::InvalidCodeWord(0);
    let error = link
        .host
        .receive_training(ZERO, word)
        .expect_err("invalid code group");
    assert_eq!(
        error,
        Gen1HostPollingError::Training(OrderedSetError::Codec(cause)),
        "training codec cause must be typed"
    );
    assert_eq!(
        error
            .source()
            .and_then(Error::source)
            .and_then(|source| source.downcast_ref()),
        Some(&cause),
        "both wrapper layers must preserve the codec cause"
    );
    assert_eq!(
        link.host.receive_training(ZERO, word),
        Err(Gen1HostPollingError::CodingStateLost(cause)),
        "a second input must not reuse unknown coding state"
    );
    assert_eq!(
        link.host.advance_time(Duration::from_millis(12)),
        Ok(Some(change(State::Active, State::RxDetect, Cause::Timeout))),
        "coding failure must not silently disable the timer"
    );
    link.host
        .resume_active_after_external_polling(
            Duration::from_millis(13),
            Decoder::new(link.encoder.running_disparity()),
            Gen1Scrambler::new(),
        )
        .expect("external reacquisition clears the poisoned attempt");
    link.configuration(Duration::from_millis(13));
}

#[test]
fn configuration_codec_failure_blocks_an_otherwise_complete_handshake() {
    let mut link = at_state(State::Configuration);
    link.receive_ts2(ZERO, 8, NORMAL);
    assert_eq!(
        link.send_ts2(ZERO, 15),
        None,
        "one send remains after receive qualification"
    );
    let word = CodeWord10::new(0).expect("ten-bit invalid group");
    assert_eq!(
        link.host.receive_training(ZERO, word),
        Err(Gen1HostPollingError::Training(OrderedSetError::Codec(
            CodecError::InvalidCodeWord(0)
        ))),
        "qualified history must not hide a coding error"
    );
    assert_eq!(
        link.host.ts2_transmitted(ZERO),
        Err(Gen1HostPollingError::CodingStateLost(
            CodecError::InvalidCodeWord(0)
        )),
        "unknown LFSR state must block transition to Idle"
    );
    assert_eq!(
        link.host.state(),
        State::Configuration,
        "no success transition after a codec failure"
    );
}

#[test]
fn idle_codec_failure_blocks_u0_and_coding_handoff() {
    let mut link = at_state(State::Idle);
    assert_eq!(
        link.receive_idles(ZERO, 8),
        None,
        "receive evidence qualifies"
    );
    assert_eq!(link.send_idles(ZERO, 15), None, "one send remains");
    let word = CodeWord10::new(0).expect("ten-bit invalid group");
    let cause = CodecError::InvalidCodeWord(0);
    let error = link
        .host
        .receive_idle(ZERO, word, Gen1IdleContext::Unframed)
        .expect_err("invalid Idle coding");
    assert_eq!(
        error,
        Gen1HostPollingError::Idle(Gen1IdleError::Codec(cause)),
        "Idle must preserve its error boundary"
    );
    assert_eq!(
        error
            .source()
            .and_then(Error::source)
            .and_then(|source| source.downcast_ref()),
        Some(&cause),
        "Idle must retain the codec cause"
    );
    assert_eq!(
        link.host.idle_transmitted(ZERO),
        Err(Gen1HostPollingError::CodingStateLost(cause)),
        "qualified history is not permission to enter U0 with lost coding"
    );
    assert_eq!(
        link.host
            .receive_idle(ZERO, word, Gen1IdleContext::Unframed),
        Err(Gen1HostPollingError::CodingStateLost(cause)),
        "future receives must remain poisoned"
    );
    assert_eq!(
        link.host
            .into_coding_state()
            .expect_err("lost coding cannot be handed off"),
        Gen1HostPollingError::CodingStateLost(cause),
        "handoff must preserve the original failure"
    );
}

#[test]
fn running_disparity_failure_is_not_flattened_to_an_invalid_symbol() {
    let mut host = Gen1HostPolling::new(
        ZERO,
        Timeouts::Zero,
        Decoder::new(NEGATIVE),
        Gen1Scrambler::new(),
        Gen1IdleScrambling::Enabled,
    );
    let word =
        Encoder::new(RunningDisparity::Positive).encode(Symbol::Control(ControlSymbol::K28_5));
    let cause = CodecError::RunningDisparityMismatch {
        codeword: word.get(),
        expected: NEGATIVE,
    };
    assert_eq!(
        host.receive_training(ZERO, word),
        Err(Gen1HostPollingError::Training(OrderedSetError::Codec(
            cause
        ))),
        "the precise disparity mismatch must be returned"
    );
    assert_eq!(
        host.running_disparity(),
        Some(NEGATIVE),
        "failed decoding must not advance diagnostic disparity"
    );
}

#[test]
fn duration_arithmetic_does_not_overflow_near_the_clock_limit() {
    let start = Duration::MAX - Duration::from_millis(12);
    let mut host = Gen1HostPolling::new(
        start,
        Timeouts::Zero,
        Decoder::new(NEGATIVE),
        Gen1Scrambler::new(),
        Gen1IdleScrambling::Enabled,
    );
    assert_eq!(
        host.advance_time(Duration::MAX),
        Ok(Some(change(State::Active, State::RxDetect, Cause::Timeout))),
        "elapsed-time comparison must not overflow a deadline addition"
    );
    host.resume_active_after_external_polling(
        Duration::MAX,
        Decoder::new(NEGATIVE),
        Gen1Scrambler::new(),
    )
    .expect("a new entry at the final representable timestamp is legal");
    assert_eq!(
        host.advance_time(Duration::MAX),
        Ok(None),
        "zero elapsed time cannot time out merely because the clock is large"
    );
}

#[derive(Debug, PartialEq, Eq)]
struct TransportFailure;

fn send_complete_ts2(
    host: &mut Gen1HostPolling,
    words: &[CodeWord10],
    limit: usize,
) -> Result<(), TransportFailure> {
    for (sent, _) in words.iter().enumerate() {
        if sent == limit {
            return Err(TransportFailure);
        }
    }
    assert_eq!(
        host.ts2_transmitted(ZERO)
            .expect("complete transport send must be reported"),
        Some(change(
            State::Configuration,
            State::Idle,
            Cause::ConfigurationHandshake
        )),
        "only a completely sent sixteenth TS2 earns the final credit"
    );
    Ok(())
}

#[test]
fn partial_transport_sends_do_not_turn_encoding_into_completion_credit() {
    let mut link = at_state(State::Configuration);
    link.receive_ts2(ZERO, 8, NORMAL);
    assert_eq!(
        link.send_ts2(ZERO, 15),
        None,
        "one successful TS2 send remains"
    );
    let words =
        Gen1OrderedSet::Ts2(NORMAL).encode(&mut Encoder::new(NEGATIVE), &mut Gen1Scrambler::new());
    for limit in [0, 1, 15] {
        assert_eq!(
            send_complete_ts2(&mut link.host, &words, limit),
            Err(TransportFailure),
            "the simulated transport must report a partial failure"
        );
        assert_eq!(
            link.host.state(),
            State::Configuration,
            "failed transport must not call the completion API"
        );
    }
    assert_eq!(
        send_complete_ts2(&mut link.host, &words, 16),
        Ok(()),
        "a complete send earns the remaining credit"
    );
}
