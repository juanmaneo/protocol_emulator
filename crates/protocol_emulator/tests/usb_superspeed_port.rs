// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Polling -> U0 -> packets -> Recovery via public APIs and a code-group PHY fixture.
#![cfg(test)]
use protocol_emulator::usb::superspeed::framing::Gen1Framing;
use protocol_emulator::usb::superspeed::header_link::HeaderLinkError;
use protocol_emulator::usb::superspeed::idle::{Gen1IdleContext, Gen1IdleScrambling};
use protocol_emulator::usb::superspeed::link_commands::{
    Gen1HeaderCredit as Credit, Gen1HeaderSequenceNumber as Seq, Gen1LinkCommand as Cmd,
};
use protocol_emulator::usb::superspeed::ordered_sets::{Gen1OrderedSet, LinkConfiguration};
use protocol_emulator::usb::superspeed::packet::{
    DataPayload, HeaderPacket, LinkControl, PacketError,
};
use protocol_emulator::usb::superspeed::polling::{Gen1HostPolling, Gen1PollingTimeoutCount};
use protocol_emulator::usb::superspeed::port::{
    Gen1Port, PortError as E, PortState as State, ReceivedTransfer, TransmissionKind as Kind,
};
use protocol_emulator::usb::superspeed::power::{
    EntryPolicy, LowPowerState as Low, PowerError, PowerEvent as Event, PowerState as Power,
};
use protocol_emulator::usb::superspeed::transfer::{Gen1Transfer, TransferError};
use protocol_emulator::usb::superspeed::{
    CodeWord10, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler, RunningDisparity,
    Symbol,
};
use std::time::Duration;
const ZERO: Duration = Duration::ZERO;
const RD: RunningDisparity = RunningDisparity::Negative;
const fn ns(value: u64) -> Duration {
    Duration::from_nanos(value)
}
fn seq(value: u8) -> Seq {
    Seq::new(value).expect("sequence")
}
fn ack(value: u8) -> Cmd {
    Cmd::Lgood(seq(value))
}
fn header(kind: u8, length: u16, sequence: u8, delayed: bool, deferred: bool) -> HeaderPacket {
    let mut info = [0; 12];
    info[0] = kind;
    info[6..8].copy_from_slice(&length.to_le_bytes());
    HeaderPacket::new(
        info,
        LinkControl::new(seq(sequence), 0, delayed, deferred).expect("control"),
    )
}
fn transfer() -> Gen1Transfer {
    Gen1Transfer::new(header(4, 0, 0, false, false), None).expect("transaction header")
}
fn polling() -> Gen1HostPolling {
    Gen1HostPolling::new(
        ZERO,
        Gen1PollingTimeoutCount::Zero,
        Decoder::new(RD),
        Gen1Scrambler::new(),
        Gen1IdleScrambling::Disabled,
    )
}
struct Phy {
    port: Gen1Port,
    tx: Encoder,
    tx_scrambler: Gen1Scrambler,
    rx: Decoder,
    rx_scrambler: Gen1Scrambler,
    context: Gen1Context,
}
impl Phy {
    fn new(enabled: bool) -> Self {
        let policy = if enabled {
            Gen1IdleScrambling::Enabled
        } else {
            Gen1IdleScrambling::Disabled
        };
        let context = if enabled {
            Gen1Context::Normal
        } else {
            Gen1Context::Training
        };
        let mut host = Gen1HostPolling::new(
            ZERO,
            Gen1PollingTimeoutCount::Zero,
            Decoder::new(RD),
            Gen1Scrambler::new(),
            policy,
        );
        let mut tx = Encoder::new(RD);
        let mut tx_scrambler = Gen1Scrambler::new();
        let configuration = LinkConfiguration::from_bits(if enabled { 0 } else { 8 });
        for set in [
            Gen1OrderedSet::Ts1(configuration),
            Gen1OrderedSet::Ts2(configuration),
        ] {
            for _ in 0..8 {
                for word in set.encode(&mut tx, &mut tx_scrambler) {
                    host.receive_training(ZERO, word)
                        .expect("real TS handshake");
                }
            }
        }
        for _ in 0..16 {
            host.ts2_transmitted(ZERO).expect("PHY completed TS2");
        }
        for _ in 0..8 {
            let word = tx.encode(tx_scrambler.process(Symbol::Data(0), context));
            host.receive_idle(ZERO, word, Gen1IdleContext::Unframed)
                .expect("received Idle");
        }
        for _ in 0..16 {
            host.idle_transmitted(ZERO).expect("PHY completed Idle");
        }
        Self {
            port: Gen1Port::from_polling(host, Encoder::new(RD), Gen1Scrambler::new(), ZERO)
                .expect("handoff"),
            tx,
            tx_scrambler,
            rx: Decoder::new(RD),
            rx_scrambler: Gen1Scrambler::new(),
            context,
        }
    }
    fn words(&mut self, symbols: &[Symbol]) -> Vec<CodeWord10> {
        symbols
            .iter()
            .map(|s| self.tx.encode(self.tx_scrambler.process(*s, self.context)))
            .collect()
    }
    fn receive(&mut self, now: Duration, symbols: &[Symbol]) -> Result<Option<Cmd>, E> {
        let words = self.words(symbols);
        self.port.receive(now, &words)
    }
    fn command(&mut self, now: Duration, command: Cmd) {
        assert_eq!(self.receive(now, &command.symbols()), Ok(None));
    }
    fn take(&mut self, now: Duration) -> (Kind, Vec<Symbol>) {
        let output = self
            .port
            .next_transmission(now)
            .expect("schedule")
            .expect("work");
        let symbols = output
            .codewords
            .iter()
            .map(|w| {
                self.rx_scrambler
                    .process(self.rx.decode(*w).expect("wire coding"), self.context)
            })
            .collect();
        (output.kind, symbols)
    }
    fn sent_command(&mut self, now: Duration) -> Cmd {
        let (kind, symbols) = self.take(now);
        assert_eq!(kind, Kind::Command);
        let command = Cmd::decode(&symbols).expect("wire command");
        self.port
            .transmission_complete(now)
            .expect("command complete");
        command
    }
    fn idle_sent(&mut self, now: Duration, symbols: &[Symbol]) {
        let output = self
            .port
            .idle_transmission(now, symbols)
            .expect("caller-scheduled Idle/SKP");
        assert_eq!(output.kind, Kind::Idle);
        let decoded: Vec<_> = output
            .codewords
            .iter()
            .map(|word| {
                self.rx_scrambler.process(
                    self.rx.decode(*word).expect("Idle/SKP wire coding"),
                    self.context,
                )
            })
            .collect();
        assert_eq!(decoded, symbols, "Idle/SKP preserves continuing coding");
        self.port
            .transmission_complete(now)
            .expect("Idle/SKP connector completion");
    }
    fn advertise(&mut self) {
        self.command(ZERO, ack(7));
        for credit in [Credit::A, Credit::B, Credit::C, Credit::D] {
            self.command(ZERO, Cmd::Lcrd(credit));
        }
        assert_eq!(self.sent_command(ZERO), ack(7));
        for credit in [Credit::A, Credit::B, Credit::C, Credit::D] {
            assert_eq!(self.sent_command(ZERO), Cmd::Lcrd(credit));
        }
    }
    fn packet_sent(&mut self, now: Duration) -> HeaderPacket {
        let (kind, symbols) = self.take(now);
        assert_eq!(kind, Kind::Packet);
        self.port.header_transmitted(now).expect("header complete");
        self.port
            .transmission_complete(now)
            .expect("packet complete");
        HeaderPacket::decode(&symbols[..20]).expect("header integrity")
    }
    fn reacquire(&mut self, now: Duration, policy: Gen1IdleScrambling) {
        self.tx = Encoder::new(RD);
        self.tx_scrambler = Gen1Scrambler::new();
        self.rx = Decoder::new(RD);
        self.rx_scrambler = Gen1Scrambler::new();
        self.context = if policy == Gen1IdleScrambling::Enabled {
            Gen1Context::Normal
        } else {
            Gen1Context::Training
        };
        self.port
            .recovery_complete(
                now,
                Decoder::new(RD),
                Gen1Scrambler::new(),
                Encoder::new(RD),
                Gen1Scrambler::new(),
                policy,
            )
            .expect("external PHY reacquisition");
    }
}

#[test]
fn local_power_entry_serializes_handshakes_and_preserves_queued_packets_for_wakeup() {
    for target in [Low::U1, Low::U2, Low::U3] {
        let mut phy = Phy::new(true);
        assert!(!phy.port.power_ready());
        assert_eq!(
            phy.port.request_low_power(ZERO, target),
            Err(E::PowerNotReady)
        );
        phy.advertise();
        assert!(phy.port.power_ready());
        assert_eq!(phy.port.power_state(), Power::U0);
        phy.port
            .request_low_power(ZERO, target)
            .expect("approved entry");
        assert_eq!(phy.port.power_retry_request(), Some(target));
        let command = match target {
            Low::U1 => Cmd::LgoU1,
            Low::U2 => Cmd::LgoU2,
            Low::U3 => Cmd::LgoU3,
        };
        assert_eq!(phy.sent_command(ZERO), command);
        phy.port
            .enqueue(transfer())
            .expect("new work waits for wakeup");
        assert!(
            phy.port
                .next_transmission(ZERO)
                .expect("no packets after LGO")
                .is_none()
        );
        phy.command(ZERO, Cmd::LgoU1);
        assert_eq!(
            phy.sent_command(ZERO),
            Cmd::Lxu,
            "downstream wins concurrent entry"
        );
        phy.command(ZERO, Cmd::Lau);
        assert_eq!(phy.sent_command(ZERO), Cmd::Lpma);
        assert_eq!(phy.port.state(), State::Power(Power::LowPower(target)));
        assert!(!phy.port.receiver_detection_due());
        assert_eq!(phy.port.next_transmission(ZERO).err(), Some(E::NotU0));
        let exit = ns(3000);
        assert_eq!(
            phy.port.power_event(exit, Event::LocalExit),
            Ok(State::Power(Power::Exiting(target)))
        );
        assert_eq!(
            phy.port.power_event(exit, Event::LfpsComplete),
            Ok(State::Recovery)
        );
        phy.reacquire(exit, Gen1IdleScrambling::Enabled);
        assert_eq!(phy.port.power_state(), Power::U0);
        phy.command(exit, ack(7));
        for credit in [Credit::A, Credit::B, Credit::C, Credit::D] {
            phy.command(exit, Cmd::Lcrd(credit));
        }
        for _ in 0..5 {
            phy.sent_command(exit);
        }
        assert_eq!(
            phy.packet_sent(exit).control().sequence(),
            0,
            "wakeup preserves queued transfers"
        );
        assert_eq!(phy.port.request_low_power(ZERO, target), Err(E::Time));
    }
}

#[test]
fn local_lgo_rechecks_received_acknowledgements_and_credits_at_issuance() {
    for (target, command) in [
        (Low::U1, Cmd::LgoU1),
        (Low::U2, Cmd::LgoU2),
        (Low::U3, Cmd::LgoU3),
    ] {
        for dequeue_before_send in [false, true] {
            let mut phy = Phy::new(true);
            phy.advertise();
            phy.port
                .request_low_power(ZERO, target)
                .expect("ready at request time");
            assert_eq!(phy.receive(ZERO, &transfer().symbols()), Ok(None));
            if dequeue_before_send {
                assert!(phy.port.dequeue().expect("racing packet").is_some());
            }
            assert_eq!(
                phy.sent_command(ns(10)),
                ack(0),
                "LGOOD for the racing packet must precede the unsent LGO"
            );
            if !dequeue_before_send {
                assert!(
                    phy.port
                        .next_transmission(ns(5000))
                        .expect("await RX buffer release")
                        .is_none(),
                    "LGO must wait until the receive buffer is released and credited"
                );
                assert!(phy.port.dequeue().expect("release racing packet").is_some());
            }
            assert_eq!(
                phy.sent_command(ns(5000)),
                Cmd::Lcrd(Credit::A),
                "dequeue queues credit; only its connector completion satisfies entry readiness"
            );
            assert_eq!(phy.port.power_state(), Power::Requesting(target));
            assert!(
                !phy.port.power_ready(),
                "the existing request is still pending"
            );
            assert_eq!(
                phy.sent_command(ns(5001)),
                command,
                "quiescence releases the original request"
            );
        }
    }
}

#[test]
fn local_lgo_drains_new_transmit_work_and_waits_for_peer_ack_and_credit() {
    for (target, command) in [
        (Low::U1, Cmd::LgoU1),
        (Low::U2, Cmd::LgoU2),
        (Low::U3, Cmd::LgoU3),
    ] {
        let mut phy = Phy::new(false);
        phy.advertise();
        phy.port
            .request_low_power(ZERO, target)
            .expect("ready at request time");
        phy.port
            .enqueue(transfer())
            .expect("new work before LGO issuance");
        assert_eq!(
            phy.packet_sent(ns(100)).control().sequence(),
            0,
            "new work must drain before LGO"
        );
        assert!(
            phy.port
                .next_transmission(ns(100))
                .expect("await endpoint-independent link ACK")
                .is_none()
        );
        phy.command(ns(110), ack(0));
        assert!(
            phy.port
                .next_transmission(ns(110))
                .expect("LGOOD does not return credit")
                .is_none()
        );
        phy.command(ns(120), Cmd::Lcrd(Credit::A));
        assert_eq!(
            phy.sent_command(ns(120)),
            command,
            "peer ACK and credit release the original request"
        );
    }
}

#[test]
fn peer_power_entry_timeout_and_receive_errors_do_not_invent_early_recovery() {
    let mut phy = Phy::new(false);
    phy.advertise();
    phy.port.set_entry_policy(EntryPolicy::Allow);
    phy.command(ZERO, Cmd::LgoU2);
    assert_eq!(phy.port.power_state(), Power::Accepting(Low::U2));
    assert_eq!(phy.sent_command(ZERO), Cmd::Lau);
    assert!(
        phy.port
            .next_transmission(ZERO)
            .expect("LAU forbids further commands")
            .is_none()
    );
    assert!(matches!(
        phy.port
            .receive(ns(1), &[CodeWord10::new(0).expect("raw coding"); 4]),
        Err(E::Coding(_))
    ));
    assert_eq!(
        phy.port.state(),
        State::U0,
        "lost bit lock while waiting for LPMA must not trigger early Recovery"
    );
    assert_eq!(
        phy.port.advance_time(ns(8000)),
        Ok(State::Power(Power::LowPower(Low::U2)))
    );
    phy.port
        .advance_time(ns(100_008_000))
        .expect("periodic PHY receiver detection");
    assert!(phy.port.receiver_detection_due());
    assert_eq!(
        phy.port
            .power_event(ns(100_008_000), Event::ReceiverDetected(false)),
        Ok(State::Power(Power::RxDetect))
    );
    let mut lpma = Phy::new(false);
    lpma.advertise();
    lpma.port.set_entry_policy(EntryPolicy::ForceAccept);
    lpma.command(ZERO, Cmd::LgoU1);
    assert_eq!(lpma.sent_command(ZERO), Cmd::Lau);
    lpma.command(ZERO, Cmd::Lpma);
    assert_eq!(
        lpma.port.power_event(ZERO, Event::LocalExit),
        Err(E::Power(PowerError::Residency))
    );
    assert_eq!(
        lpma.port.power_event(ZERO, Event::PeerExit),
        Ok(State::Power(Power::Exiting(Low::U1)))
    );
}

#[test]
fn administrative_ltssm_exit_drains_and_recovery_exit_deadline_is_enforced() {
    let mut phy = Phy::new(false);
    phy.advertise();
    phy.port.enqueue(transfer()).expect("queued packet");
    phy.take(ZERO);
    assert_eq!(
        phy.port.power_event(ZERO, Event::Disable),
        Ok(State::Draining)
    );
    phy.port
        .header_transmitted(ZERO)
        .expect("finish complete header");
    assert_eq!(
        phy.port.transmission_complete(ZERO),
        Ok(State::Power(Power::Disabled))
    );
    assert_eq!(
        phy.port.power_event(ZERO, Event::WarmReset),
        Ok(State::Power(Power::RxDetect))
    );
    assert_eq!(
        phy.port.power_event(ZERO, Event::Ping),
        Err(E::Power(PowerError::State))
    );
    let mut slow = Phy::new(false);
    slow.advertise();
    slow.port
        .request_low_power(ZERO, Low::U2)
        .expect("U2 entry");
    slow.sent_command(ZERO);
    slow.command(ZERO, Cmd::Lau);
    slow.sent_command(ZERO);
    slow.port.power_event(ZERO, Event::LocalExit).expect("LFPS");
    slow.port
        .power_event(ns(1), Event::LfpsComplete)
        .expect("Recovery training");
    assert_eq!(
        slow.port.recovery_complete(
            ns(6_000_000),
            Decoder::new(RD),
            Gen1Scrambler::new(),
            Encoder::new(RD),
            Gen1Scrambler::new(),
            Gen1IdleScrambling::Disabled
        ),
        Err(E::NotU0)
    );
    assert_eq!(slow.port.state(), State::Power(Power::Inactive));
    assert_eq!(
        slow.port.power_event(ZERO, Event::Disable),
        Err(E::Time),
        "backwards power callbacks must preserve the current LTSSM boundary"
    );
}

#[test]
fn fourth_pending_timeout_becomes_inactive_and_successful_ack_resets_the_streak() {
    let mut phy = Phy::new(false);
    for attempt in 1..=4 {
        let time = ns(attempt * 10000);
        let expected = if attempt == 4 {
            State::Power(Power::Inactive)
        } else {
            State::Recovery
        };
        assert_eq!(phy.port.advance_time(time), Ok(expected));
        if attempt != 4 {
            phy.reacquire(time, Gen1IdleScrambling::Disabled);
        }
    }
    let mut reset = Phy::new(false);
    reset.port.advance_time(ns(10000)).expect("first timeout");
    reset.reacquire(ns(10000), Gen1IdleScrambling::Disabled);
    reset.command(ns(10000), ack(7));
    for credit in [Credit::A, Credit::B, Credit::C, Credit::D] {
        reset.command(ns(10000), Cmd::Lcrd(credit));
    }
    for _ in 0..5 {
        reset.sent_command(ns(10000));
    }
    reset.port.enqueue(transfer()).expect("data packet");
    reset.packet_sent(ns(10000));
    reset.command(ns(10000), ack(0));
    reset.command(ns(10000), Cmd::Lcrd(Credit::A));
    assert_eq!(
        reset.port.power_event(ns(10000), Event::Recovery),
        Ok(State::Recovery)
    );
    reset.reacquire(ns(10000), Gen1IdleScrambling::Disabled);
    for attempt in 1..=3 {
        let time = ns(10000 + attempt * 10000);
        assert_eq!(
            reset.port.advance_time(time),
            Ok(State::Recovery),
            "successful endpoint-independent link ACK reset pending-timeout streak"
        );
        reset.reacquire(time, Gen1IdleScrambling::Disabled);
    }
}

#[test]
fn downstream_presence_is_idle_driven_and_link_commands_restart_silence_timer() {
    let mut phy = Phy::new(false);
    phy.advertise();
    assert!(
        phy.port
            .next_transmission(ns(9999))
            .expect("idle before deadline")
            .is_none()
    );
    assert_eq!(phy.sent_command(ns(10000)), Cmd::Ldn);
    assert!(
        phy.port
            .next_transmission(ns(19999))
            .expect("LDN completion restarts idle timer")
            .is_none()
    );
    assert_eq!(
        phy.receive(ns(900000), &Cmd::Lup.symbols()),
        Ok(Some(Cmd::Lup))
    );
    assert_eq!(phy.port.advance_time(ns(1899999)), Ok(State::U0));
    assert_eq!(phy.port.advance_time(ns(1900000)), Ok(State::Recovery));
}

#[test]
fn u3_request_discards_racing_packets_but_power_failures_and_ts1_still_require_recovery() {
    let mut phy = Phy::new(false);
    phy.advertise();
    phy.port
        .request_low_power(ZERO, Low::U3)
        .expect("suspend requested");
    phy.sent_command(ZERO);
    assert_eq!(phy.receive(ZERO, &transfer().symbols()), Ok(None));
    assert_eq!(
        phy.port.dequeue(),
        Ok(None),
        "after LGO_U3 downstream ignores racing packets"
    );
    assert_eq!(phy.port.advance_time(ns(4000)), Ok(State::Recovery));
    assert_eq!(phy.port.power_retry_request(), Some(Low::U3));
    let mut accepting = Phy::new(false);
    accepting.advertise();
    accepting.port.set_entry_policy(EntryPolicy::Allow);
    accepting.command(ZERO, Cmd::LgoU1);
    accepting.sent_command(ZERO);
    assert_eq!(accepting.port.receive(ZERO, &[]), Err(E::Length(0)));
    assert_eq!(
        accepting.port.state(),
        State::U0,
        "LPMA corruption is tolerated until PM_ENTRY timeout"
    );
    assert_eq!(
        accepting.port.power_event(ns(1), Event::Recovery),
        Ok(State::Recovery),
        "real TS1 overrides missing LPMA"
    );
}

#[test]
fn public_endpoint_burst_engine_uses_actual_port_transfers_and_endpoint_responses() {
    use protocol_emulator::usb::superspeed::endpoint::{
        BulkEndpointConfig, BulkReceiver, BulkSender, EndpointDirection,
    };
    let config = BulkEndpointConfig::new(0, 17, 2, EndpointDirection::Out, 2).expect("bulk config");
    let mut sender = BulkSender::new(config);
    let mut receiver = BulkReceiver::new(config);
    let mut phy = Phy::new(true);
    phy.advertise();
    sender.enqueue(&[0xa5; 1024]).expect("first DP");
    sender.enqueue(&[]).expect("short DP");
    sender.resume_out().expect("host schedules OUT burst");
    for sequence in 0..2 {
        let packet = sender
            .next_packet(false)
            .expect("burst schedule")
            .expect("credit");
        phy.port.enqueue(packet).expect("link queue");
        let (_, symbols) = phy.take(ZERO);
        phy.port
            .header_transmitted(ZERO)
            .expect("actual header boundary");
        phy.port
            .transmission_complete(ZERO)
            .expect("actual DPP end");
        phy.command(ZERO, ack(sequence));
        phy.command(
            ZERO,
            Cmd::Lcrd(if sequence == 0 { Credit::A } else { Credit::B }),
        );
        let peer_dp = Gen1Transfer::new(
            HeaderPacket::decode(&symbols[..20]).expect("header CRC"),
            Some(DataPayload::decode(&symbols[20..]).expect("data CRC")),
        )
        .expect("association");
        let response = receiver
            .receive(&ReceivedTransfer::Packet(peer_dp), 2)
            .expect("device endpoint processing");
        let response_symbols = response.response.symbols();
        let peer_header = HeaderPacket::decode(&response_symbols).expect("ACK TP wire integrity");
        let peer_header_sequenced = HeaderPacket::new(
            *peer_header.information(),
            LinkControl::new(seq(sequence), 0, false, false).expect("peer link sequence"),
        );
        phy.receive(ZERO, &peer_header_sequenced.symbols())
            .expect("ACK TP over real link");
        let tp = match phy
            .port
            .dequeue()
            .expect("received ACK TP")
            .expect("ACK TP delivered")
        {
            ReceivedTransfer::Packet(packet) => Ok(packet),
            ReceivedTransfer::Rejected { error, .. } => Err(error),
        }
        .expect("ACK TP must pass link integrity");
        assert_eq!(
            sender.transaction(tp.header()),
            Ok(1),
            "only endpoint ACK retires payload storage"
        );
        phy.sent_command(ZERO);
        phy.sent_command(ZERO);
    }
    assert_eq!(sender.retained(), 0);
    assert!(
        phy.port.power_ready(),
        "all endpoint and link work can now permit low-power entry"
    );
}

#[test]
fn power_requests_require_peer_advertisements_and_rejections_obey_the_command_queue_bound() {
    let mut uninitialized = Phy::new(false);
    assert_eq!(
        uninitialized.receive(ZERO, &Cmd::LgoU1.symbols()),
        Err(E::Initialization)
    );
    assert_eq!(uninitialized.port.state(), State::Recovery);
    let mut partial = Phy::new(false);
    partial.command(ZERO, ack(7));
    partial.command(ZERO, Cmd::Lcrd(Credit::A));
    assert_eq!(
        partial.receive(ZERO, &Cmd::LgoU2.symbols()),
        Err(E::Initialization)
    );
    let mut peer_first = Phy::new(false);
    peer_first.advertise();
    assert!(peer_first.port.power_ready());
    for _ in 0..16 {
        peer_first.command(ZERO, Cmd::LgoU1);
    }
    assert_eq!(
        peer_first.receive(ZERO, &Cmd::LgoU1.symbols()),
        Err(E::QueueFull)
    );
    assert_eq!(peer_first.port.state(), State::Recovery);
}

#[test]
fn idle_and_skp_batches_preserve_both_coding_directions_and_do_not_reset_presence_timer() {
    for enabled in [false, true] {
        let mut phy = Phy::new(enabled);
        phy.idle_sent(ZERO, &[Symbol::Control(ControlSymbol::K28_1); 2]);
        phy.advertise();
        phy.idle_sent(ZERO, &[Symbol::Data(0); 1024]);
        let symbols = [
            Symbol::Data(0),
            Symbol::Control(ControlSymbol::K28_1),
            Symbol::Control(ControlSymbol::K28_1),
            Symbol::Data(0),
        ];
        for invalid in [Vec::new(), vec![Symbol::Data(0); 1025]] {
            assert_eq!(
                phy.port.idle_transmission(ZERO, &invalid).err(),
                Some(E::IdleLength(invalid.len()))
            );
        }
        for invalid in [
            vec![Symbol::Data(1)],
            vec![Symbol::Control(ControlSymbol::K28_1)],
            vec![Symbol::Control(ControlSymbol::K28_1), Symbol::Data(0)],
        ] {
            assert_eq!(
                phy.port.idle_transmission(ZERO, &invalid).err(),
                Some(E::IdleSymbol {
                    offset: 0,
                    symbol: invalid[0]
                })
            );
        }
        let output = phy
            .port
            .idle_transmission(ns(9000), &symbols)
            .expect("real PHY Idle/SKP batch");
        assert_eq!(output.kind, Kind::Idle);
        assert_eq!(
            phy.port.idle_transmission(ns(9000), &symbols).err(),
            Some(E::Busy)
        );
        assert_eq!(phy.port.header_transmitted(ns(9000)), Err(E::Callback));
        let decoded: Vec<_> = output
            .codewords
            .iter()
            .map(|word| {
                phy.rx_scrambler
                    .process(phy.rx.decode(*word).expect("Idle coding"), phy.context)
            })
            .collect();
        assert_eq!(
            decoded, symbols,
            "TX idle and packets must use the same continuing coding state"
        );
        phy.port
            .transmission_complete(ns(10000))
            .expect("Idle PHY boundary");
        assert_eq!(
            phy.sent_command(ns(10000)),
            Cmd::Ldn,
            "logical Idle is not link activity for tU0LTimeout"
        );
        let peer_words = phy.words(&symbols);
        phy.port
            .receive_idle(ns(10000), &peer_words)
            .expect("RX continuing Idle/SKP coding");
        assert_eq!(phy.port.receive_idle(ZERO, &peer_words), Err(E::Time));
        assert_eq!(
            phy.port.idle_transmission(ZERO, &symbols).err(),
            Some(E::Time)
        );
        phy.port.enqueue(transfer()).expect("packet after Idle");
        assert_eq!(phy.packet_sent(ns(10000)).information()[0] & 31, 4);
        assert_eq!(
            phy.receive(ns(10000), &transfer().symbols()),
            Ok(None),
            "RX packet follows unstripped coding state"
        );
    }
}

#[test]
fn idle_receive_errors_and_power_gating_have_public_typed_paths() {
    for length in [0, 1025] {
        let mut phy = Phy::new(false);
        assert_eq!(
            phy.port
                .receive_idle(ZERO, &vec![CodeWord10::new(0).expect("word"); length]),
            Err(E::IdleLength(length))
        );
        assert_eq!(phy.port.receive_idle(ZERO, &[]), Err(E::NotU0));
        assert_eq!(
            phy.port.idle_transmission(ZERO, &[Symbol::Data(0)]).err(),
            Some(E::NotU0)
        );
    }
    let mut coding = Phy::new(false);
    assert!(matches!(
        coding
            .port
            .receive_idle(ZERO, &[CodeWord10::new(0).expect("invalid 8b10b")]),
        Err(E::Coding(_))
    ));
    let mut wrong = Phy::new(true);
    let bad_words = wrong.words(&[Symbol::Data(3)]);
    assert_eq!(
        wrong.port.receive_idle(ZERO, &bad_words),
        Err(E::IdleSymbol {
            offset: 0,
            symbol: Symbol::Data(3)
        })
    );
    let mut wait = Phy::new(false);
    wait.advertise();
    wait.port
        .request_low_power(ZERO, Low::U1)
        .expect("LGO pending");
    wait.idle_sent(ZERO, &[Symbol::Control(ControlSymbol::K28_1); 2]);
    wait.sent_command(ZERO);
    wait.command(ZERO, Cmd::Lxu);
    wait.port.set_entry_policy(EntryPolicy::Allow);
    wait.command(ZERO, Cmd::LgoU1);
    wait.sent_command(ZERO);
    wait.idle_sent(ZERO, &[Symbol::Data(0)]);
    assert_eq!(wait.port.receive_idle(ZERO, &[]), Err(E::IdleLength(0)));
    assert_eq!(
        wait.port.state(),
        State::U0,
        "corrupt LPMA wait does not cause early Recovery"
    );
}

#[test]
fn transfer_association_exact_length_and_bounds() {
    assert_eq!(
        Gen1Transfer::new(header(8, 1, 0, false, false), None),
        Err(TransferError::MissingPayload)
    );
    let data = DataPayload::new(&[42]).expect("payload");
    for (kind, delayed, deferred) in [(4, false, false), (8, false, true)] {
        assert_eq!(
            Gen1Transfer::new(header(kind, 1, 0, delayed, deferred), Some(data.clone())),
            Err(TransferError::UnexpectedPayload)
        );
        Gen1Transfer::new(header(kind, 1, 0, delayed, deferred), None).expect("header without DPP");
    }
    Gen1Transfer::new(header(8, 1, 0, true, false), None).expect("DL permits omitted DPP");
    Gen1Transfer::new(header(8, 1, 0, true, false), Some(data.clone()))
        .expect("DL does not forbid DPP");
    assert_eq!(
        Gen1Transfer::new(header(8, 2, 0, false, false), Some(data)),
        Err(TransferError::DataLength {
            declared: 2,
            actual: 1
        })
    );
    for length in [0, 1, 1024] {
        let bytes = vec![0xa5; usize::from(length)];
        let hdr = header(8, length, 0, false, false);
        let value = Gen1Transfer::new(hdr, Some(DataPayload::new(&bytes).expect("bounded data")))
            .expect("DPH/DPP");
        assert_eq!(value.header(), hdr);
        assert_eq!(value.payload().expect("DPP").bytes(), bytes);
        assert_eq!(value.symbols().len(), 32 + usize::from(length));
    }
}

#[test]
fn polling_handoff_and_phy_callback_guards() {
    assert!(matches!(
        Gen1Port::from_polling(polling(), Encoder::new(RD), Gen1Scrambler::new(), ZERO),
        Err(E::Polling(_))
    ));
    let mut phy = Phy::new(false);
    assert_eq!(phy.port.state(), State::U0);
    assert_eq!(phy.port.header_transmitted(ZERO), Err(E::Callback));
    assert_eq!(phy.port.transmission_complete(ZERO), Err(E::Callback));
    phy.take(ns(1));
    assert_eq!(phy.port.next_transmission(ns(1)).err(), Some(E::Busy));
    assert_eq!(phy.port.header_transmitted(ns(1)), Err(E::Callback));
    assert_eq!(phy.port.transmission_complete(ZERO), Err(E::Time));
    phy.port
        .transmission_complete(ns(1))
        .expect("invalid callback retained flight");
    assert_eq!(phy.port.advance_time(ZERO), Err(E::Time));
    assert_eq!(phy.port.receive(ZERO, &[]), Err(E::Time));
    assert_eq!(
        phy.port.recovery_complete(
            ns(1),
            Decoder::new(RD),
            Gen1Scrambler::new(),
            Encoder::new(RD),
            Gen1Scrambler::new(),
            Gen1IdleScrambling::Disabled
        ),
        Err(E::NotU0)
    );
}

#[test]
fn complete_bidirectional_data_and_independent_credit_sequence_wrap() {
    for enabled in [false, true] {
        let mut phy = Phy::new(enabled);
        phy.advertise();
        assert!(phy.port.next_transmission(ZERO).expect("idle").is_none());
        for number in 0..10 {
            let sequence = number & 7;
            let length = if number == 0 { 1024 } else { 1 };
            let data = vec![number; usize::from(length)];
            let value = Gen1Transfer::new(
                header(8, length, sequence, false, false),
                Some(DataPayload::new(&data).expect("DPP")),
            )
            .expect("association");
            phy.port.enqueue(value.clone()).expect("enqueue");
            let (kind, symbols) = phy.take(ZERO);
            assert_eq!(kind, Kind::Packet);
            assert_eq!(
                symbols,
                value.symbols(),
                "link SN wraps independently of payload"
            );
            assert_eq!(
                phy.port.transmission_complete(ZERO),
                Err(E::HeaderNotReported)
            );
            phy.port
                .header_transmitted(ZERO)
                .expect("real header boundary");
            assert_eq!(phy.port.header_transmitted(ZERO), Err(E::Callback));
            phy.command(ZERO, ack(sequence));
            phy.port
                .transmission_complete(ZERO)
                .expect("real DPP boundary");
            phy.command(
                ZERO,
                Cmd::Lcrd([Credit::A, Credit::B, Credit::C, Credit::D][usize::from(number % 4)]),
            );
            assert_eq!(phy.receive(ZERO, &value.symbols()), Ok(None));
            assert_eq!(phy.sent_command(ZERO), ack(sequence));
            assert_eq!(
                phy.port.dequeue(),
                Ok(Some(ReceivedTransfer::Packet(value)))
            );
            assert_eq!(
                phy.sent_command(ZERO),
                Cmd::Lcrd([Credit::A, Credit::B, Credit::C, Credit::D][usize::from(number % 4)])
            );
        }
        assert_eq!(phy.port.dequeue(), Ok(None));
    }
}

#[test]
fn queues_and_credit_do_not_follow_acknowledgement() {
    let mut phy = Phy::new(false);
    for _ in 0..4 {
        phy.port.enqueue(transfer()).expect("bounded queue");
    }
    assert_eq!(phy.port.enqueue(transfer()), Err(E::QueueFull));
    for _ in 0..5 {
        phy.sent_command(ZERO);
    }
    assert!(
        phy.port
            .next_transmission(ZERO)
            .expect("not advertised")
            .is_none()
    );
    phy.command(ZERO, ack(7));
    assert!(
        phy.port
            .next_transmission(ZERO)
            .expect("no credits")
            .is_none()
    );
    for (index, credit) in [Credit::A, Credit::B, Credit::C, Credit::D]
        .into_iter()
        .enumerate()
    {
        phy.command(ZERO, Cmd::Lcrd(credit));
        assert_eq!(
            usize::from(phy.packet_sent(ZERO).control().sequence()),
            index
        );
    }
    phy.port.enqueue(transfer()).expect("fifth waits");
    assert!(
        phy.port
            .next_transmission(ZERO)
            .expect("four pending")
            .is_none()
    );
    phy.command(ZERO, ack(0));
    assert!(
        phy.port
            .next_transmission(ZERO)
            .expect("LGOOD is not credit")
            .is_none()
    );
    phy.command(ZERO, Cmd::Lcrd(Credit::A));
    assert_eq!(phy.packet_sent(ZERO).control().sequence(), 4);
}

#[test]
fn pending_timer_drains_dpp_and_credit_timer_is_separate() {
    let mut phy = Phy::new(false);
    phy.advertise();
    phy.port.enqueue(transfer()).expect("queue");
    phy.take(ns(1));
    assert_eq!(phy.port.header_transmitted(ZERO), Err(E::Time));
    phy.port.header_transmitted(ns(1)).expect("header");
    assert_eq!(phy.port.advance_time(ns(10_000)), Ok(State::U0));
    assert_eq!(phy.port.advance_time(ns(10_001)), Ok(State::Draining));
    assert_eq!(
        phy.port.recovery_complete(
            ns(10_001),
            Decoder::new(RD),
            Gen1Scrambler::new(),
            Encoder::new(RD),
            Gen1Scrambler::new(),
            Gen1IdleScrambling::Enabled
        ),
        Err(E::NotU0)
    );
    assert_eq!(
        phy.port.transmission_complete(ns(10_002)),
        Ok(State::Recovery)
    );
    assert_eq!(phy.port.next_transmission(ns(10_002)).err(), Some(E::NotU0));
    assert_eq!(phy.port.receive(ns(10_002), &[]), Err(E::NotU0));
    let mut credit = Phy::new(false);
    credit.advertise();
    credit.port.enqueue(transfer()).expect("queue");
    credit.packet_sent(ZERO);
    credit.command(ZERO, ack(0));
    for time in [900_000, 1_800_000, 2_700_000, 3_600_000, 4_500_000] {
        assert_eq!(
            credit.receive(ns(time), &Cmd::Lup.symbols()),
            Ok(Some(Cmd::Lup)),
            "presence commands isolate the 5ms credit deadline from 1ms link silence"
        );
    }
    assert_eq!(credit.port.advance_time(ns(4_999_999)), Ok(State::U0));
    assert_eq!(credit.port.advance_time(ns(5_000_000)), Ok(State::Recovery));
    let mut initial = Phy::new(false);
    assert_eq!(initial.port.advance_time(ns(9_999)), Ok(State::U0));
    assert_eq!(initial.port.advance_time(ns(10_000)), Ok(State::Recovery));
}

#[test]
fn ack_restarts_pending_and_credit_restarts_credit_deadline() {
    let mut phy = Phy::new(false);
    phy.advertise();
    for _ in 0..2 {
        phy.port.enqueue(transfer()).expect("queue");
        phy.packet_sent(ZERO);
    }
    phy.command(ns(9_000), ack(0));
    assert_eq!(phy.port.advance_time(ns(18_999)), Ok(State::U0));
    phy.command(ns(18_999), ack(1));
    phy.command(ns(1_000_000), Cmd::Lcrd(Credit::A));
    for time in [1_900_000, 2_800_000, 3_700_000, 4_600_000, 5_500_000] {
        assert_eq!(
            phy.receive(ns(time), &Cmd::Lup.symbols()),
            Ok(Some(Cmd::Lup)),
            "presence must not restart header credit deadline"
        );
    }
    assert_eq!(phy.port.advance_time(ns(5_999_999)), Ok(State::U0));
    assert_eq!(phy.port.advance_time(ns(6_000_000)), Ok(State::Recovery));
}

#[test]
fn ack_before_the_next_header_completion_does_not_start_its_pending_timer() {
    let mut phy = Phy::new(true);
    phy.advertise();
    phy.port.enqueue(transfer()).expect("first header");
    phy.take(ZERO);
    phy.port
        .header_transmitted(ns(40))
        .expect("first connector boundary");
    phy.port
        .transmission_complete(ns(40))
        .expect("first packet complete");
    phy.port.enqueue(transfer()).expect("second header");
    phy.take(ns(100));
    phy.command(ns(110), ack(0));
    phy.port
        .header_transmitted(ns(140))
        .expect("second connector boundary");
    phy.port
        .transmission_complete(ns(140))
        .expect("second packet complete");
    assert_eq!(
        phy.port.advance_time(ns(10_110)),
        Ok(State::U0),
        "reservation is not header completion"
    );
    assert_eq!(phy.port.advance_time(ns(10_139)), Ok(State::U0));
    assert_eq!(
        phy.port.advance_time(ns(10_140)),
        Ok(State::Recovery),
        "the timer starts at the actual 140ns connector boundary"
    );
}

#[test]
fn ack_still_restarts_pending_for_a_completed_header_behind_an_inflight_header() {
    let mut phy = Phy::new(false);
    phy.advertise();
    for time in [40, 80] {
        phy.port
            .enqueue(transfer())
            .expect("completed outstanding header");
        phy.packet_sent(ns(time));
    }
    phy.port.enqueue(transfer()).expect("third header");
    phy.take(ns(100));
    phy.command(ns(110), ack(0));
    phy.port
        .header_transmitted(ns(140))
        .expect("third connector boundary");
    phy.port
        .transmission_complete(ns(140))
        .expect("third packet complete");
    assert_eq!(phy.port.advance_time(ns(10_109)), Ok(State::U0));
    assert_eq!(
        phy.port.advance_time(ns(10_110)),
        Ok(State::Recovery),
        "header 1 was already complete when header 0 was acknowledged"
    );
}

#[test]
fn recovery_replay_reservations_do_not_count_as_connector_completed_headers() {
    let mut phy = Phy::new(false);
    phy.advertise();
    for time in [40, 80] {
        phy.port.enqueue(transfer()).expect("retained header");
        phy.packet_sent(ns(time));
    }
    phy.port
        .power_event(ns(90), Event::Recovery)
        .expect("physical Recovery required");
    phy.reacquire(ns(100), Gen1IdleScrambling::Disabled);
    phy.command(ns(100), ack(7));
    for credit in [Credit::A, Credit::B, Credit::C, Credit::D] {
        phy.command(ns(100), Cmd::Lcrd(credit));
    }
    for _ in 0..5 {
        phy.sent_command(ns(100));
    }
    assert!(phy.packet_sent(ns(140)).control().delayed());
    let (kind, symbols) = phy.take(ns(200));
    assert_eq!(kind, Kind::Packet);
    let replay = HeaderPacket::decode(&symbols).expect("header-only replay");
    assert_eq!(replay.control().sequence(), 1);
    assert!(replay.control().delayed());
    phy.command(ns(210), ack(0));
    phy.port
        .header_transmitted(ns(240))
        .expect("second replay connector boundary");
    phy.port
        .transmission_complete(ns(240))
        .expect("second replay complete");
    assert_eq!(
        phy.port.advance_time(ns(10_210)),
        Ok(State::U0),
        "old-epoch completions and new replay reservations cannot arm the timer"
    );
    assert_eq!(phy.port.advance_time(ns(10_239)), Ok(State::U0));
    assert_eq!(phy.port.advance_time(ns(10_240)), Ok(State::Recovery));
}

#[test]
fn lbads_original_inflight_header_cannot_restart_the_suspended_pending_timer() {
    for enabled in [false, true] {
        let mut phy = Phy::new(enabled);
        phy.advertise();
        phy.port
            .enqueue(transfer())
            .expect("oldest retained header");
        phy.packet_sent(ns(40));
        phy.port
            .enqueue(transfer())
            .expect("original second header");
        phy.take(ns(100));
        phy.command(ns(110), Cmd::Lbad);
        phy.port
            .header_transmitted(ns(140))
            .expect("finish original header after LBAD");
        phy.port
            .transmission_complete(ns(140))
            .expect("finish original packet");
        assert_eq!(phy.sent_command(ns(160)), Cmd::Lrty);
        let oldest = phy.packet_sent(ns(220));
        assert_eq!(
            oldest.control().sequence(),
            0,
            "retry starts with oldest retained header"
        );
        assert!(oldest.control().delayed());
        let following = phy.packet_sent(ns(280));
        assert_eq!(following.control().sequence(), 1);
        assert!(following.control().delayed());
        assert_eq!(
            phy.port.advance_time(ns(10_140)),
            Ok(State::U0),
            "original completion cannot arm the retry timer"
        );
        assert_eq!(
            phy.port.advance_time(ns(10_160)),
            Ok(State::U0),
            "LRTY completion cannot arm the retry timer"
        );
        assert_eq!(phy.port.advance_time(ns(10_219)), Ok(State::U0));
        assert_eq!(
            phy.port.advance_time(ns(10_220)),
            Ok(State::Recovery),
            "oldest replay completion arms the timer; later replays do not postpone it"
        );
    }
}

#[test]
fn lgood_during_lbad_suspension_preserves_the_current_oldest_replay_boundary() {
    let mut phy = Phy::new(false);
    phy.advertise();
    for time in [40, 80] {
        phy.port
            .enqueue(transfer())
            .expect("completed retained header");
        phy.packet_sent(ns(time));
    }
    phy.port.enqueue(transfer()).expect("original third header");
    phy.take(ns(100));
    phy.command(ns(110), Cmd::Lbad);
    phy.command(ns(120), ack(0));
    phy.port
        .header_transmitted(ns(140))
        .expect("finish original third header");
    phy.port
        .transmission_complete(ns(140))
        .expect("finish original packet");
    assert_eq!(phy.sent_command(ns(160)), Cmd::Lrty);
    let (kind, symbols) = phy.take(ns(180));
    assert_eq!(kind, Kind::Packet);
    assert_eq!(
        HeaderPacket::decode(&symbols)
            .expect("retained replay")
            .control()
            .sequence(),
        1
    );
    phy.command(ns(190), ack(1));
    phy.port
        .header_transmitted(ns(220))
        .expect("old replay already acknowledged from its original attempt");
    phy.port
        .transmission_complete(ns(220))
        .expect("replay completes");
    let oldest = phy.packet_sent(ns(280));
    assert_eq!(
        oldest.control().sequence(),
        2,
        "LGOOD advances the oldest retained header"
    );
    assert!(oldest.control().delayed());
    assert_eq!(
        phy.port.advance_time(ns(10_120)),
        Ok(State::U0),
        "LGOOD cannot lift LBAD suspension"
    );
    assert_eq!(
        phy.port.advance_time(ns(10_220)),
        Ok(State::U0),
        "an acknowledged replay is no longer the oldest retained header"
    );
    assert_eq!(phy.port.advance_time(ns(10_279)), Ok(State::U0));
    assert_eq!(phy.port.advance_time(ns(10_280)), Ok(State::Recovery));
}

#[test]
fn repeated_lbad_invalidates_a_retry_timer_candidate_already_inflight() {
    let mut phy = Phy::new(true);
    phy.advertise();
    phy.port.enqueue(transfer()).expect("retained header");
    phy.packet_sent(ns(40));
    phy.command(ns(100), Cmd::Lbad);
    assert_eq!(phy.sent_command(ns(120)), Cmd::Lrty);
    phy.take(ns(140));
    phy.command(ns(150), Cmd::Lbad);
    phy.port
        .header_transmitted(ns(180))
        .expect("finish prior retry attempt");
    phy.port
        .transmission_complete(ns(180))
        .expect("prior retry complete");
    assert_eq!(phy.sent_command(ns(200)), Cmd::Lrty);
    let restarted = phy.packet_sent(ns(240));
    assert_eq!(restarted.control().sequence(), 0);
    assert!(restarted.control().delayed());
    assert_eq!(
        phy.port.advance_time(ns(10_180)),
        Ok(State::U0),
        "the prior retry predates the latest LBAD"
    );
    assert_eq!(phy.port.advance_time(ns(10_239)), Ok(State::U0));
    assert_eq!(phy.port.advance_time(ns(10_240)), Ok(State::Recovery));
}

#[test]
fn empty_retention_does_not_leave_new_headers_suspended_after_lbad() {
    for acknowledged_before_lbad in [false, true] {
        let mut phy = Phy::new(false);
        phy.advertise();
        phy.port.enqueue(transfer()).expect("original header");
        phy.packet_sent(ns(40));
        if acknowledged_before_lbad {
            phy.command(ns(80), ack(0));
            phy.command(ns(90), Cmd::Lcrd(Credit::A));
        }
        phy.command(ns(100), Cmd::Lbad);
        if !acknowledged_before_lbad {
            phy.command(ns(110), ack(0));
            phy.command(ns(120), Cmd::Lcrd(Credit::A));
        }
        assert_eq!(phy.sent_command(ns(140)), Cmd::Lrty);
        phy.port
            .enqueue(transfer())
            .expect("new header after all retention retired");
        let fresh = phy.packet_sent(ns(200));
        assert_eq!(fresh.control().sequence(), 1);
        assert!(
            !fresh.control().delayed(),
            "the new packet is not an LBAD replay"
        );
        assert_eq!(phy.port.advance_time(ns(10_199)), Ok(State::U0));
        assert_eq!(
            phy.port.advance_time(ns(10_200)),
            Ok(State::Recovery),
            "a new header must start normal timing after retention becomes empty"
        );
    }
}

#[test]
fn acknowledged_inflight_replay_cannot_create_a_phantom_pending_header() {
    let mut phy = Phy::new(true);
    phy.advertise();
    phy.port.enqueue(transfer()).expect("retained header");
    phy.packet_sent(ns(40));
    phy.command(ns(100), Cmd::Lbad);
    assert_eq!(phy.sent_command(ns(120)), Cmd::Lrty);
    phy.take(ns(140));
    phy.command(ns(150), ack(0));
    phy.port
        .header_transmitted(ns(180))
        .expect("finish replay already acknowledged from its original attempt");
    phy.port
        .transmission_complete(ns(180))
        .expect("finish retired replay");
    assert_eq!(
        phy.port.advance_time(ns(10_180)),
        Ok(State::U0),
        "a retired replay must not arm the pending timer"
    );
    phy.port.enqueue(transfer()).expect("new completed header");
    phy.packet_sent(ns(10_220));
    phy.port.enqueue(transfer()).expect("new reserved header");
    phy.take(ns(10_280));
    phy.command(ns(10_290), ack(1));
    phy.port
        .header_transmitted(ns(10_320))
        .expect("new connector boundary");
    phy.port
        .transmission_complete(ns(10_320))
        .expect("new packet complete");
    assert_eq!(
        phy.port.advance_time(ns(20_290)),
        Ok(State::U0),
        "the retired replay cannot count as another completed outstanding header"
    );
    assert_eq!(phy.port.advance_time(ns(20_319)), Ok(State::U0));
    assert_eq!(phy.port.advance_time(ns(20_320)), Ok(State::Recovery));
}

#[test]
fn recovery_resets_lbad_timer_suspension_without_discarding_retained_headers() {
    let mut phy = Phy::new(false);
    phy.advertise();
    phy.port.enqueue(transfer()).expect("retained header");
    phy.packet_sent(ns(40));
    phy.command(ns(100), Cmd::Lbad);
    phy.port
        .power_event(ns(110), Event::Recovery)
        .expect("physical Recovery interrupts retry");
    phy.reacquire(ns(120), Gen1IdleScrambling::Disabled);
    phy.command(ns(120), ack(7));
    for credit in [Credit::A, Credit::B, Credit::C, Credit::D] {
        phy.command(ns(120), Cmd::Lcrd(credit));
    }
    for _ in 0..5 {
        assert_ne!(
            phy.sent_command(ns(120)),
            Cmd::Lrty,
            "Recovery replaces the interrupted LBAD handshake"
        );
    }
    let retained = phy.packet_sent(ns(160));
    assert_eq!(retained.control().sequence(), 0);
    assert!(retained.control().delayed());
    assert_eq!(phy.port.advance_time(ns(10_159)), Ok(State::U0));
    assert_eq!(
        phy.port.advance_time(ns(10_160)),
        Ok(State::Recovery),
        "Recovery replay starts normal current-epoch timing"
    );
}

#[test]
fn retry_priority_lbad_suspends_pending_and_recovery_retains_header() {
    let mut phy = Phy::new(false);
    phy.advertise();
    phy.port.enqueue(transfer()).expect("queue");
    phy.packet_sent(ZERO);
    phy.command(ns(9_000), Cmd::Lbad);
    assert_eq!(
        phy.port.advance_time(ns(20_000)),
        Ok(State::U0),
        "LBAD stopped pending timer"
    );
    assert_eq!(phy.sent_command(ns(20_000)), Cmd::Lrty);
    let replay = phy.packet_sent(ns(20_000));
    assert!(replay.control().delayed());
    assert_eq!(replay.control().sequence(), 0);
    assert_eq!(phy.port.advance_time(ns(30_000)), Ok(State::Recovery));
    assert_eq!(
        phy.port.recovery_complete(
            ns(29_999),
            Decoder::new(RD),
            Gen1Scrambler::new(),
            Encoder::new(RD),
            Gen1Scrambler::new(),
            Gen1IdleScrambling::Disabled
        ),
        Err(E::Time)
    );
    phy.reacquire(ns(30_000), Gen1IdleScrambling::Enabled);
    for _ in 0..5 {
        phy.sent_command(ns(30_000));
    }
    assert!(
        phy.port
            .next_transmission(ns(30_000))
            .expect("await peer advertisement")
            .is_none()
    );
    phy.command(ns(30_000), ack(7));
    assert!(
        phy.port
            .next_transmission(ns(30_000))
            .expect("await fresh credit")
            .is_none()
    );
    phy.command(ns(30_000), Cmd::Lcrd(Credit::A));
    assert_eq!(phy.packet_sent(ns(30_000)).control().sequence(), 0);
    phy.command(ns(30_000), ack(0));
    assert!(
        phy.port
            .next_transmission(ns(30_000))
            .expect("replay exhausted")
            .is_none()
    );
}

#[test]
fn bad_dpp_is_acked_but_bad_header_requires_lrty() {
    let mut phy = Phy::new(false);
    phy.advertise();
    let mut data = header(8, 1, 0, false, false).symbols();
    let mut dpp = DataPayload::new(&[5]).expect("payload").symbols();
    dpp[5] = Symbol::Data(0);
    data.extend(dpp);
    assert_eq!(phy.receive(ZERO, &data), Ok(None));
    assert_eq!(phy.sent_command(ZERO), ack(0));
    assert!(matches!(
        phy.port.dequeue(),
        Ok(Some(ReceivedTransfer::Rejected {
            error: TransferError::Packet(PacketError::PayloadCrc),
            ..
        }))
    ));
    assert_eq!(phy.sent_command(ZERO), Cmd::Lcrd(Credit::A));
    assert_eq!(
        phy.receive(ZERO, &header(8, 1, 1, false, false).symbols()),
        Ok(None)
    );
    assert!(matches!(
        phy.port.dequeue(),
        Ok(Some(ReceivedTransfer::Rejected {
            error: TransferError::MissingPayload,
            ..
        }))
    ));
    phy.sent_command(ZERO);
    phy.sent_command(ZERO);
    let mut corrupt = header(4, 0, 2, false, false).symbols();
    corrupt[4] = Symbol::Data(5);
    assert_eq!(phy.receive(ZERO, &corrupt), Ok(None));
    assert_eq!(phy.sent_command(ZERO), Cmd::Lbad);
    assert_eq!(
        phy.receive(ZERO, &transfer().symbols()),
        Ok(None),
        "ignore headers before LRTY"
    );
    assert_eq!(phy.port.dequeue(), Ok(None));
    phy.command(ZERO, Cmd::Lrty);
    assert_eq!(
        phy.receive(ZERO, &header(4, 0, 2, true, false).symbols()),
        Ok(None)
    );
    assert_eq!(phy.sent_command(ZERO), ack(2));
    assert!(matches!(
        phy.port.dequeue(),
        Ok(Some(ReceivedTransfer::Packet(_)))
    ));
}

#[test]
fn malformed_coding_framing_commands_and_header_order_require_recovery() {
    for length in [0, 1057] {
        let mut phy = Phy::new(false);
        assert_eq!(
            phy.port
                .receive(ZERO, &vec![CodeWord10::new(0).expect("10 bits"); length]),
            Err(E::Length(length))
        );
        assert_eq!(phy.port.state(), State::Recovery);
    }
    let mut phy = Phy::new(false);
    assert!(matches!(
        phy.port
            .receive(ZERO, &[CodeWord10::new(0).expect("10 bits"); 4]),
        Err(E::Coding(_))
    ));
    for symbols in [
        vec![Symbol::Data(0); 4],
        Gen1Framing::DataPacketStart.symbols().to_vec(),
        Gen1Framing::HeaderPacketStart.symbols().to_vec(),
        {
            let mut s = header(4, 0, 0, false, false).symbols();
            s[4] = Symbol::Control(ControlSymbol::K28_5);
            s
        },
        header(4, 0, 1, false, false).symbols(),
        ack(0).symbols().to_vec(),
    ] {
        let mut malformed = Phy::new(false);
        assert!(malformed.receive(ZERO, &symbols).is_err());
        assert_eq!(malformed.port.state(), State::Recovery);
    }
    let mut invalid_command = Phy::new(false);
    assert!(matches!(
        invalid_command.receive(ZERO, &Cmd::Lrty.symbols()[..4]),
        Err(E::Command(_))
    ));
    assert_eq!(
        invalid_command.port.state(),
        State::U0,
        "invalid commands are discarded per section 7.3.5"
    );
    let mut policy = Phy::new(false);
    policy.advertise();
    assert_eq!(policy.receive(ZERO, &Cmd::LgoU1.symbols()), Ok(None));
    assert_eq!(
        policy.sent_command(ZERO),
        Cmd::Lxu,
        "default higher-layer policy rejects U1 rather than forwarding an unhandled request"
    );
}

#[test]
fn header_buffer_exhaustion_and_recovery_dequeue_do_not_double_credit() {
    let mut phy = Phy::new(false);
    phy.advertise();
    for sequence in 0..4 {
        assert_eq!(
            phy.receive(ZERO, &header(4, 0, sequence, false, false).symbols()),
            Ok(None)
        );
    }
    assert_eq!(
        phy.receive(ZERO, &header(4, 0, 4, false, false).symbols()),
        Err(E::Header(HeaderLinkError::ReceiveOrder))
    );
    assert_eq!(phy.port.state(), State::Recovery);
    assert!(phy.port.dequeue().expect("retained RX").is_some());
    phy.reacquire(ZERO, Gen1IdleScrambling::Disabled);
    assert_eq!(phy.sent_command(ZERO), ack(3));
    assert_eq!(phy.sent_command(ZERO), Cmd::Lcrd(Credit::A));
    assert!(
        phy.port
            .next_transmission(ZERO)
            .expect("only one freed buffer")
            .is_none()
    );
    assert!(phy.port.dequeue().expect("next RX").is_some());
    assert_eq!(phy.sent_command(ZERO), Cmd::Lcrd(Credit::B));
}

#[test]
fn command_queue_bound_and_drain_on_receive_failure() {
    let mut phy = Phy::new(false);
    for _ in 0..11 {
        phy.command(ZERO, Cmd::Lbad);
    }
    assert_eq!(phy.port.dequeue(), Err(E::QueueFull));
    assert_eq!(phy.receive(ZERO, &Cmd::Lbad.symbols()), Err(E::QueueFull));
    assert_eq!(phy.port.state(), State::Recovery);
    let mut busy = Phy::new(false);
    busy.take(ZERO);
    assert!(busy.receive(ZERO, &[Symbol::Data(0); 4]).is_err());
    assert_eq!(busy.port.state(), State::Draining);
    assert_eq!(busy.port.transmission_complete(ZERO), Ok(State::Recovery));
}

#[test]
fn handoff_time_and_idle_guards_and_late_header_callback() {
    let mut active = polling();
    active.advance_time(ns(1)).expect("advance polling");
    assert!(matches!(
        Gen1Port::from_polling(active, Encoder::new(RD), Gen1Scrambler::new(), ZERO),
        Err(E::Polling(_))
    ));
    let mut idle = polling();
    let mut encoder = Encoder::new(RD);
    let mut scrambler = Gen1Scrambler::new();
    let configuration = LinkConfiguration::from_bits(8);
    for set in [
        Gen1OrderedSet::Ts1(configuration),
        Gen1OrderedSet::Ts2(configuration),
    ] {
        for _ in 0..8 {
            for word in set.encode(&mut encoder, &mut scrambler) {
                idle.receive_training(ZERO, word).expect("training");
            }
        }
    }
    for _ in 0..16 {
        idle.ts2_transmitted(ZERO).expect("TS2 complete");
    }
    assert!(matches!(
        Gen1Port::from_polling(idle, Encoder::new(RD), Gen1Scrambler::new(), ZERO),
        Err(E::NotU0)
    ));
    let mut late = Phy::new(false);
    late.advertise();
    late.port.enqueue(transfer()).expect("first queue");
    late.packet_sent(ZERO);
    late.command(ZERO, ack(0));
    late.port.enqueue(transfer()).expect("second queue");
    late.take(ZERO);
    // Credit timeout can occur while PHY has not yet reported this header boundary.
    late.port
        .header_transmitted(ns(5_000_000))
        .expect("late header completion still required");
    assert_eq!(late.port.state(), State::Draining);
    assert_eq!(
        late.port.transmission_complete(ns(5_000_000)),
        Ok(State::Recovery)
    );
}

#[test]
fn bounded_control_queue_preserves_received_header_on_ack_or_lbad_overflow() {
    for corrupt in [false, true] {
        let mut phy = Phy::new(false);
        for _ in 0..11 {
            phy.command(ZERO, Cmd::Lbad);
        }
        let mut symbols = transfer().symbols();
        if corrupt {
            symbols[4] = Symbol::Data(5);
        }
        assert_eq!(phy.receive(ZERO, &symbols), Err(E::QueueFull));
        assert_eq!(phy.port.state(), State::Recovery);
        assert_eq!(
            phy.port
                .dequeue()
                .expect("Recovery permits draining retained header")
                .is_some(),
            !corrupt
        );
    }
    let mut backward = Phy::new(false);
    backward.port.advance_time(ns(1)).expect("clock");
    assert_eq!(backward.port.next_transmission(ZERO).err(), Some(E::Time));
}
