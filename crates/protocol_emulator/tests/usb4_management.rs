// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public host operations against a register-side-effect peer, not production hooks.
#![cfg(test)]
use protocol_emulator::usb::usb4::capabilities::{
    CapabilityError as CE, CapabilityPhase as CP, NotificationSetup,
};
use protocol_emulator::usb::usb4::configuration::{
    ConfigError, ConfigKind as K, ConfigManager, ConfigPacket, ConfigSpace, ConfigTarget,
    TopologyId,
};
use protocol_emulator::usb::usb4::initialization::{
    InitializationError as IE, InitializationPhase as IP, RouterPolicy, RouterSetup,
};
use protocol_emulator::usb::usb4::notifications::{EventCode, NotificationMode, RouterEvent};
use std::{collections::HashMap, time::Duration};
#[path = "usb4_support/management_cases.rs"]
mod cases;
const ZERO: Duration = Duration::ZERO;
fn root() -> TopologyId {
    TopologyId::new(&[]).expect("root")
}
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn reply(words: &[u32], data: &[u32]) -> Vec<u32> {
    let p = ConfigPacket::decode(words).expect("request");
    ConfigPacket::new(
        if p.kind() == K::ReadRequest {
            K::ReadResponse
        } else {
            K::WriteResponse
        },
        p.route(),
        p.target(),
        p.sequence(),
        data,
    )
    .expect("response")
    .dwords()
}
#[derive(Default)]
struct Peer {
    registers: HashMap<(u8, u8, u16), u32>,
    writes: Vec<(u8, u8, u16, Vec<u32>)>,
    sequence: bool,
    no_caps: bool,
}
impl Peer {
    fn router(child: bool) -> Self {
        let mut peer = Self::default();
        peer.set(
            2,
            0,
            0,
            &[
                0x15788086,
                27 | (1 << 8) | ((if child { 3 } else { 4 }) << 14),
                0,
                0,
                0x4000000a,
                0,
                1 << 24,
                0x12345678,
                0x90abcdef,
            ],
        );
        peer.set(2, 0, 27, &[0x0300]);
        if child {
            peer.adapter(1, 1, 9);
            peer.set(1, 1, 9, &[0x010c]);
            peer.set(1, 1, 12, &[0x0316]);
            peer.set(1, 1, 22, &[0x0600]);
            peer.adapter(3, 0x200102, 9);
            peer.set(1, 3, 9, &[0x0400]);
        } else {
            peer.adapter(1, 2, 0);
            peer.adapter(2, 1, 9);
            peer.set(1, 2, 9, &[0x010c]);
            peer.set(1, 2, 12, &[0x0316]);
            peer.set(1, 2, 22, &[0x0600]);
            peer.adapter(4, 0x200101, 9);
            peer.set(1, 4, 9, &[0x0400]);
        }
        peer
    }
    fn adapter(&mut self, n: u8, kind: u32, next: u32) {
        if kind == 1 {
            self.set(1, n, 10, &[2 << 26]);
            self.set(0, n, 0, &[2 << 17, 0]);
        }
        if kind == 0x200101 || kind == 0x200102 {
            self.set(0, n, 16, &[0x008a_0000, 0x2500_0000]);
        }
        self.set(
            1,
            n,
            0,
            &[0, next, kind, u32::from(n) << 20, 32 << 20, 31 | (31 << 11)],
        );
    }
    fn set(&mut self, s: u8, a: u8, addr: u16, data: &[u32]) {
        for (offset, value) in data.iter().enumerate() {
            self.registers.insert(
                (s, a, addr + u16::try_from(offset).expect("bounded")),
                *value,
            );
        }
    }
    fn respond(&mut self, words: &[u32]) -> Vec<u32> {
        let p = ConfigPacket::decode(words).expect("valid request");
        let descriptor = words[3];
        let s = ((descriptor >> 25) & 3) as u8;
        let a = ((descriptor >> 19) & 63) as u8;
        let addr = p.target().address();
        if s == 0 {
            assert_eq!(addr % 2, 0, "v2 Path access starts at DW0");
            assert_eq!(
                p.target().count() % 2,
                0,
                "v2 Path access includes both DWs"
            );
        }
        if p.kind() == K::WriteRequest {
            if s == 0 && p.data()[0] & (1 << 31) == 0 {
                assert_eq!(
                    p.data()[1],
                    self.registers[&(s, a, addr + 1)],
                    "paired Valid-clear preserves DW1 flags and priority"
                );
            }
            self.writes.push((s, a, addr, p.data().to_vec()));
            self.set(s, a, addr, p.data());
            if s == 2 && addr == 5 {
                self.set(2, 0, 6, &[3 << 24]);
            }
            if s == 2 && addr == 9 {
                assert_eq!(p.data().len(), 18);
                assert_eq!(
                    &p.data()[..16],
                    &[0; 16],
                    "unused operation data must be zero"
                );
                let op = p.data()[17] & 65535;
                let index = p.data()[16] & 255;
                if op == 0x32 {
                    assert_eq!(p.data()[16], 0x102);
                    self.sequence = true;
                    self.set(2, 0, 26, &[0x32]);
                } else {
                    assert_eq!(op, 0x31);
                    self.set(2, 0, 9, &[if self.sequence { 48 } else { 16 }]);
                    self.set(2, 0, 25, &[if index == 0 { 5 } else { 0xc0000205 }]);
                    self.set(2, 0, 26, &[0x31 | if self.no_caps { 1 << 30 } else { 0 }]);
                }
            }
            reply(words, &[])
        } else {
            let data: Vec<_> = (0..u16::from(p.target().count()))
                .map(|i| *self.registers.get(&(s, a, addr + i)).unwrap_or(&0))
                .collect();
            reply(words, &data)
        }
    }
}
fn run_setup(setup: &mut RouterSetup, cm: &mut ConfigManager, peer: &mut Peer) -> Result<(), IE> {
    run_setup_at(setup, cm, peer, 0)
}
fn run_setup_at(
    setup: &mut RouterSetup,
    cm: &mut ConfigManager,
    peer: &mut Peer,
    start: u64,
) -> Result<(), IE> {
    for tick in start..start + 2000 {
        if setup.phase() == IP::Complete {
            return Ok(());
        }
        if let Some(words) = setup.poll(cm, ms(tick))? {
            setup.response(cm, ms(tick), &peer.respond(&words))?;
        }
    }
    panic!("bounded setup should finish or report a typed failure");
}
fn start_cap() -> (ConfigManager, NotificationSetup, Vec<u32>) {
    let mut cm = ConfigManager::new();
    let mut setup = NotificationSetup::new(root());
    let read = setup.poll(&mut cm, ZERO).expect("inspect").expect("read");
    setup
        .response(&mut cm, ZERO, &reply(&read, &[0]))
        .expect("idle");
    let write = setup.poll(&mut cm, ZERO).expect("Get").expect("request");
    setup
        .response(&mut cm, ZERO, &reply(&write, &[]))
        .expect("ack");
    let query = setup
        .poll(&mut cm, ZERO)
        .expect("read completion")
        .expect("read");
    (cm, setup, query)
}
#[test]
fn real_get_set_verify_negotiates_sequencing_and_releases_only_on_completion() {
    let mut cm = ConfigManager::new();
    let mut setup = NotificationSetup::new(root());
    let mut peer = Peer::default();
    assert_eq!(setup.phase(), CP::Inspecting);
    assert_eq!(setup.mode(), Err(CE::Phase(CP::Inspecting)));
    for tick in 0..20 {
        if setup.phase() == CP::Complete {
            break;
        }
        let words = setup
            .poll(&mut cm, ms(tick))
            .expect("poll")
            .expect("request");
        setup
            .response(&mut cm, ms(tick), &peer.respond(&words))
            .expect("reply");
    }
    assert_eq!(setup.mode(), Ok(NotificationMode::Sequenced));
    assert_eq!(setup.poll(&mut cm, ms(20)), Err(CE::Phase(CP::Complete)));
    assert_eq!(
        setup.response(&mut cm, ms(20), &[]),
        Err(CE::Phase(CP::Complete))
    );
    assert_eq!(
        peer.writes
            .iter()
            .map(|w| w.3[17] & 65535)
            .collect::<Vec<_>>(),
        vec![0x31, 0x32, 0x31]
    );
    let event = RouterEvent::notification(root(), EventCode::LinkError, 1, true).expect("event");
    assert_eq!(
        cm.receive_event(ms(20), &event.dwords())
            .expect("mode updated")
            .acknowledgement()
            .expect("ACK")[0]
            >> 28,
        8
    );
    let range = ConfigTarget::new(ConfigSpace::Router, 0, 26, 1).expect("range");
    cm.request(ms(20), K::WriteRequest, root(), range, &[0])
        .expect("released slot");
}
#[test]
fn optional_operations_and_already_enabled_capability_do_not_issue_unneeded_set() {
    for (control, metadata, flags, mode) in [
        (0x40000031, 0, 0, NotificationMode::Legacy),
        (0x31, 1, 0, NotificationMode::Legacy),
        (0x31, 5, 0, NotificationMode::Legacy),
        (0x31, 5, 48, NotificationMode::Sequenced),
    ] {
        let (mut cm, mut setup, query) = start_cap();
        let mut data = [0; 18];
        data[0] = flags;
        data[16] = metadata;
        data[17] = control;
        setup
            .response(&mut cm, ZERO, &reply(&query, &data))
            .expect("confirmed result");
        assert_eq!(setup.mode(), Ok(mode));
    }
}
#[test]
fn capability_metadata_status_and_existing_operation_fail_closed() {
    let mut cm = ConfigManager::new();
    let mut setup = NotificationSetup::new(root());
    let read = setup.poll(&mut cm, ZERO).expect("inspect").expect("read");
    assert_eq!(
        setup.response(&mut cm, ZERO, &reply(&read, &[1 << 31])),
        Err(CE::OperationBusy)
    );
    assert_eq!(setup.phase(), CP::Failed);
    for (control, metadata, flags, error) in [
        (0x32, 5, 16, CE::Completion),
        (0x01000031, 5, 16, CE::Status(1)),
        (0x31, 0x105, 16, CE::Completion),
        (0x31, 0x40000005, 16, CE::Completion),
        (0x31, 5, 32, CE::Completion),
    ] {
        let (mut manager, mut op, query) = start_cap();
        let mut data = [0; 18];
        data[0] = flags;
        data[16] = metadata;
        data[17] = control;
        assert_eq!(
            op.response(&mut manager, ZERO, &reply(&query, &data)),
            Err(error)
        );
        assert_eq!(op.phase(), CP::Failed);
    }
}
#[test]
fn operation_deadline_retries_cancellation_and_incarnation_are_independent() {
    let (mut cm, mut setup, query) = start_cap();
    assert_eq!(setup.poll(&mut cm, ms(10)), Ok(Some(query.clone())));
    assert_eq!(
        setup.poll(&mut cm, ZERO),
        Err(CE::Transaction(ConfigError::Time))
    );
    cm.cancel_request(ms(10)).expect("cancel");
    assert_eq!(
        setup.response(&mut cm, ms(10), &reply(&query, &[0; 18])),
        Err(CE::Transaction(ConfigError::NoRequest))
    );
    let mut contender = NotificationSetup::new(root());
    assert_eq!(
        contender.poll(&mut cm, ms(10)),
        Err(CE::Transaction(ConfigError::ControlInUse))
    );
    let (mut other, mut deadline, pending) = start_cap();
    assert_eq!(
        deadline.response(&mut other, ms(1000), &reply(&pending, &[0; 18])),
        Err(CE::Deadline)
    );
    let (mut manager, mut polled, _) = start_cap();
    assert_eq!(polled.poll(&mut manager, ms(1000)), Err(CE::Deadline));
    manager
        .cancel_request(ZERO)
        .expect("retire timed-out host operation's pending read");
    let child = manager.connected(root(), 1).expect("child");
    let mut stale = NotificationSetup::new(child);
    stale.poll(&mut manager, ZERO).expect("child inspection");
    manager.disconnected(child).expect("removed");
    manager.connected(root(), 1).expect("new incarnation");
    assert_eq!(
        stale.poll(&mut manager, ZERO),
        Err(CE::Transaction(ConfigError::Mismatch))
    );
}
#[test]
fn busy_operation_poll_cadence_integrity_and_get_verification() {
    let (mut cm, mut setup, query) = start_cap();
    let mut data = [0; 18];
    data[17] = 0x80000031;
    let mut corrupt = reply(&query, &data);
    corrupt[1] ^= 1;
    assert_eq!(
        setup.response(&mut cm, ZERO, &corrupt),
        Err(CE::Transaction(ConfigError::Crc))
    );
    setup
        .response(&mut cm, ZERO, &reply(&query, &data))
        .expect("still busy");
    assert_eq!(setup.poll(&mut cm, Duration::from_micros(500)), Ok(None));
    assert_eq!(
        setup.poll(&mut cm, Duration::from_micros(499)),
        Err(CE::Transaction(ConfigError::Time))
    );
    let next = setup.poll(&mut cm, ms(1)).expect("cadence").expect("query");
    data[17] = 0x31;
    data[16] = 5;
    data[0] = 16;
    setup
        .response(&mut cm, ms(1), &reply(&next, &data))
        .expect("get result");
    let write = setup.poll(&mut cm, ms(1)).expect("set").expect("write");
    setup
        .response(&mut cm, ms(1), &reply(&write, &[]))
        .expect("set ack");
    let completion = setup
        .poll(&mut cm, ms(1))
        .expect("set completion")
        .expect("read");
    data[17] = 0x40000032;
    assert_eq!(
        setup.response(&mut cm, ms(1), &reply(&completion, &data)),
        Err(CE::Status(64))
    );
}
#[test]
fn root_and_device_are_enumerated_inventoried_initialized_and_negotiated() {
    for (child, policy) in [
        (false, RouterPolicy::Usb3GenX),
        (true, RouterPolicy::Usb3GenX),
        (true, RouterPolicy::Disabled),
    ] {
        let mut cm = ConfigManager::new();
        let route = if child {
            cm.connected(root(), 2).expect("real child")
        } else {
            root()
        };
        let mut setup = RouterSetup::new(route, policy);
        let mut peer = Peer::router(child);
        assert_eq!(
            setup.ready().expect_err("not ready"),
            IE::Phase(IP::Enumerating)
        );
        run_setup(&mut setup, &mut cm, &mut peer).expect("automatic initialization");
        let ready = setup.ready().expect("ready");
        assert_eq!(ready.route(), route);
        assert_eq!(ready.policy(), policy);
        assert_eq!(
            ready.adapters().len(),
            if child { 2 } else { 3 },
            "Lane1 was skipped without a read"
        );
        let enumeration = peer
            .writes
            .iter()
            .find(|w| w.0 == 2 && w.2 == 1)
            .expect("single enumeration write");
        assert_eq!(enumeration.3.len(), 4);
        assert_eq!(enumeration.3[1], if child { 2 } else { 0 });
        assert_eq!(enumeration.3[2], 0x80000000);
        assert_eq!(enumeration.3[3], 0x4000200a);
        assert_eq!((enumeration.3[0] >> 20) & 7, u32::from(child));
        assert_eq!((enumeration.3[0] >> 8) & 63, 1);
        if child {
            assert!(
                peer.writes
                    .iter()
                    .any(|w| w.0 == 1 && w.2 == 18 && w.3 == [2]),
                "DTS set before CV"
            );
        }
    }
}
#[test]
fn initialization_identity_policy_and_timing_do_not_allow_speculative_progress() {
    for index in [1, 3, 4] {
        let mut cm = ConfigManager::new();
        let mut setup = RouterSetup::new(root(), RouterPolicy::Disabled);
        let mut peer = Peer::router(false);
        if index == 1 {
            peer.set(2, 0, 1, &[27]);
        } else if index == 3 {
            peer.set(2, 0, 3, &[0x80000000]);
        } else {
            peer.set(2, 0, 4, &[0x2000000a]);
        }
        assert_eq!(run_setup(&mut setup, &mut cm, &mut peer), Err(IE::Identity));
        assert_eq!(setup.phase(), IP::Failed);
    }
    let mut cm = ConfigManager::new();
    let mut setup = RouterSetup::new(root(), RouterPolicy::Disabled);
    let mut peer = Peer::router(false);
    let basic = setup.poll(&mut cm, ZERO).expect("read").expect("packet");
    setup
        .response(&mut cm, ZERO, &peer.respond(&basic))
        .expect("basic");
    let write = setup.poll(&mut cm, ZERO).expect("write").expect("packet");
    setup
        .response(&mut cm, ZERO, &peer.respond(&write))
        .expect("enumerated");
    assert_eq!(setup.poll(&mut cm, ms(50)), Err(IE::Deadline));
}

use protocol_emulator::usb::usb4::{
    AdapterNumber,
    initialization::ReadyRouter,
    tunnel::{GenXTunnel, TunnelError as TE, TunnelPhase as TP},
};
fn number(n: u8) -> AdapterNumber {
    AdapterNumber::new(n).expect("adapter")
}
fn pair() -> (ConfigManager, ReadyRouter, ReadyRouter, [Peer; 2]) {
    let mut cm = ConfigManager::new();
    let child = cm.connected(root(), 2).expect("actual adjacent child");
    let mut peers = [Peer::router(false), Peer::router(true)];
    let mut a = RouterSetup::new(root(), RouterPolicy::Usb3GenX);
    let mut b = RouterSetup::new(child, RouterPolicy::Usb3GenX);
    run_setup_at(&mut a, &mut cm, &mut peers[0], 0).expect("parent ready");
    run_setup_at(&mut b, &mut cm, &mut peers[1], 100).expect("child ready");
    (
        cm,
        a.ready().expect("parent").clone(),
        b.ready().expect("child").clone(),
        peers,
    )
}
fn respond_tunnel(peers: &mut [Peer; 2], words: &[u32]) -> Vec<u32> {
    let route = ConfigPacket::decode(words).expect("request").route();
    peers[usize::from(route != root())].respond(words)
}
fn activate(
    tunnel: &mut GenXTunnel,
    cm: &mut ConfigManager,
    peers: &mut [Peer; 2],
) -> Result<(), TE> {
    for tick in 200..400 {
        if tunnel.phase() == TP::Active {
            return Ok(());
        }
        if let Some(words) = tunnel.poll(cm, ms(tick))? {
            tunnel.response(cm, ms(tick), &respond_tunnel(peers, &words))?;
        }
    }
    panic!("bounded tunnel setup should finish");
}
#[test]
fn complete_adjacent_genx_tunnel_preserves_vendor_bits_and_drains_before_replacement() {
    let (mut cm, a, b, mut peers) = pair();
    let mut tunnel =
        GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 9]).expect("supported tunnel");
    assert_eq!(tunnel.phase(), TP::Installing);
    assert_eq!(
        tunnel.teardown(&cm, ms(200)),
        Err(TE::Phase(TP::Installing))
    );
    activate(&mut tunnel, &mut cm, &mut peers).expect("all actual writes acknowledged");
    assert_eq!(tunnel.poll(&mut cm, ms(400)), Ok(None));
    for (index, peer) in peers.iter().enumerate() {
        let writes: Vec<_> = peer
            .writes
            .iter()
            .filter(|w| w.0 == 0 && w.2 == 16)
            .collect();
        assert_eq!(writes.len(), 2);
        let protocol = writes
            .iter()
            .find(|w| w.3[0] & 0x00fe0000 == 0x008a0000)
            .expect("vendor credits preserved");
        assert_eq!(protocol.3[1], 0x27000101);
        let lane = writes
            .iter()
            .find(|w| {
                w.1 == if peer.registers[&(1, 1, 2)] == 1 {
                    1
                } else {
                    2
                }
            })
            .expect("lane path");
        assert_eq!(
            lane.3[1], 0x01000101,
            "lane ingress dedicated; protocol-facing egress disabled"
        );
        let opposite = peers[1 - index]
            .writes
            .iter()
            .find(|w| w.0 == 0 && w.2 == 16 && w.3[0] & 0x00fe0000 == 0x008a0000)
            .expect("opposite protocol egress");
        assert_eq!(
            (lane.3[1] >> 24) & 5,
            (opposite.3[1] >> 25) & 5,
            "ingress IFC/ISE match opposite protocol EFC/ESE"
        );
    }
    tunnel
        .teardown(&cm, ms(400))
        .expect("start disabling both sources");
    let mut pending_seen = false;
    for tick in 400..480 {
        if tunnel.phase() == TP::Quiet {
            break;
        }
        if let Some(words) = tunnel.poll(&mut cm, ms(tick)).expect("drain poll") {
            let request = ConfigPacket::decode(&words).expect("request");
            let mut result = respond_tunnel(&mut peers, &words);
            if tunnel.phase() == TP::Draining
                && request.kind() == K::ReadRequest
                && request.target().address() == 16
                && request.target().count() == 2
                && !pending_seen
            {
                let half = ConfigPacket::new(
                    K::ReadResponse,
                    request.route(),
                    ConfigTarget::new(ConfigSpace::Path, ((words[3] >> 19) & 63) as u8, 17, 1)
                        .expect("DW1 only"),
                    request.sequence(),
                    &[0],
                )
                .expect("legacy half response");
                assert_eq!(
                    tunnel.response(&mut cm, ms(tick), &half.dwords()),
                    Err(TE::Transaction(ConfigError::Mismatch))
                );
                assert_eq!(
                    tunnel.phase(),
                    TP::Draining,
                    "half response cannot authorize reuse"
                );
                result = reply(&words, &[0, 1 << 28]);
                pending_seen = true;
            }
            tunnel
                .response(&mut cm, ms(tick), &result)
                .expect("actual drain response");
        }
    }
    assert!(pending_seen);
    assert_eq!(tunnel.phase(), TP::Quiet);
    assert_eq!(tunnel.poll(&mut cm, ms(899)), Ok(None));
    assert_eq!(tunnel.phase(), TP::Quiet);
    assert_eq!(tunnel.poll(&mut cm, ms(902)), Ok(None));
    assert_eq!(tunnel.phase(), TP::Vacant);
    assert_eq!(tunnel.poll(&mut cm, ms(902)), Err(TE::Phase(TP::Vacant)));
    let target = ConfigTarget::new(ConfigSpace::Path, 2, 16, 2).expect("path");
    cm.request(ms(902), K::WriteRequest, root(), target, &[0, 0])
        .expect("reservation released after cooldown");
}
#[test]
fn tunnel_rejects_occupancy_link_faults_credit_overcommit_and_bad_topology() {
    for variant in 0..5 {
        let (mut cm, a, b, mut peers) = pair();
        let credits = if variant == 0 { [31, 7] } else { [7, 7] };
        match variant {
            1 => peers[0].set(1, 2, 10, &[1 << 26]),
            2 => peers[0].set(0, 2, 16, &[1 << 31, 0]),
            3 => peers[0].set(0, 2, 18, &[0, 1 << 28]),
            4 => peers[0].set(1, 4, 9, &[0x80000400]),
            _ => {}
        }
        let mut tunnel =
            GenXTunnel::new(&cm, &a, number(4), &b, number(3), credits).expect("valid selectors");
        let expected = match variant {
            0 => TE::Credits,
            1 => TE::LinkNotReady,
            _ => TE::Occupied,
        };
        assert_eq!(activate(&mut tunnel, &mut cm, &mut peers), Err(expected));
        assert_eq!(tunnel.phase(), TP::Failed);
    }
    let (cm, a, b, _) = pair();
    assert!(matches!(
        GenXTunnel::new(&cm, &a, number(4), &b, number(3), [0, 7]),
        Err(TE::Credits)
    ));
    assert!(matches!(
        GenXTunnel::new(&cm, &a, number(4), &b, number(3), [128, 7]),
        Err(TE::Credits)
    ));
    assert!(matches!(
        GenXTunnel::new(&cm, &a, number(2), &b, number(3), [7, 7]),
        Err(TE::Unsupported)
    ));
    assert!(matches!(
        GenXTunnel::new(&cm, &b, number(3), &a, number(4), [7, 7]),
        Err(TE::Unsupported)
    ));
    assert!(matches!(
        GenXTunnel::new(&cm, &a, number(63), &b, number(3), [7, 7]),
        Err(TE::Unsupported)
    ));
}
#[test]
fn tunnel_ownership_survives_errors_and_old_router_snapshots_cannot_be_reused() {
    let (mut cm, a, b, mut peers) = pair();
    let mut tunnel = GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("tunnel");
    let read = tunnel
        .poll(&mut cm, ms(200))
        .expect("initial read")
        .expect("packet");
    assert_eq!(tunnel.poll(&mut cm, ms(200)), Ok(None));
    assert_eq!(tunnel.poll(&mut cm, ms(210)), Ok(Some(read.clone())));
    let mut corrupt = respond_tunnel(&mut peers, &read);
    corrupt[1] ^= 1;
    assert_eq!(
        tunnel.response(&mut cm, ms(210), &corrupt),
        Err(TE::Transaction(ConfigError::Crc))
    );
    assert_eq!(
        tunnel.response(&mut cm, ms(209), &corrupt),
        Err(TE::Transaction(ConfigError::Time))
    );
    cm.cancel_request(ms(210)).expect("explicit cancellation");
    assert_eq!(
        tunnel.response(&mut cm, ms(210), &respond_tunnel(&mut peers, &read)),
        Err(TE::Transaction(ConfigError::NoRequest))
    );
    let mut contender =
        GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("selectors");
    assert_eq!(
        contender.poll(&mut cm, ms(210)),
        Err(TE::Transaction(ConfigError::ControlInUse))
    );
    assert_eq!(tunnel.poll(&mut cm, ms(1200)), Err(TE::Deadline));
    assert_eq!(tunnel.poll(&mut cm, ms(1200)), Err(TE::Phase(TP::Failed)));
    cm.disconnected(b.route()).expect("actual removal");
    cm.connected(root(), 2).expect("different incarnation");
    assert!(matches!(
        GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]),
        Err(TE::Transaction(ConfigError::Mismatch))
    ));
}

fn probe_setup(setup: &mut RouterSetup, cm: &mut ConfigManager, peer: &mut Peer) {
    let target = ConfigTarget::new(ConfigSpace::Router, 0, 0, 1).expect("probe");
    for tick in 0..200 {
        if setup.phase() == IP::Complete {
            return;
        }
        cm.request(ms(tick), K::ReadRequest, root(), target, &[])
            .expect("unrelated request");
        assert!(matches!(
            setup.poll(cm, ms(tick)),
            Err(IE::Transaction(ConfigError::Busy))
                | Err(IE::Discovery(
                    protocol_emulator::usb::usb4::discovery::DiscoveryError::Transaction(
                        ConfigError::Busy
                    )
                ))
                | Err(IE::Notifications(CE::Transaction(ConfigError::Busy)))
        ));
        cm.cancel_request(ms(tick)).expect("retire probe");
        let words = setup
            .poll(cm, ms(tick))
            .expect("retry unchanged step")
            .expect("request");
        let response = peer.respond(&words);
        let mut corrupt = response.clone();
        corrupt[1] ^= 1;
        assert!(
            setup.response(cm, ms(tick), &corrupt).is_err(),
            "CRC rejected at every step"
        );
        setup
            .response(cm, ms(tick), &response)
            .expect("matching response still owns request");
    }
    panic!("bounded setup did not finish");
}

#[test]
fn every_initialization_and_capability_request_retries_busy_and_corrupt_traffic() {
    for child in [false, true] {
        let mut cm = ConfigManager::new();
        let route = if child {
            cm.connected(root(), 2).expect("child")
        } else {
            root()
        };
        let mut op = RouterSetup::new(route, RouterPolicy::Usb3GenX);
        probe_setup(&mut op, &mut cm, &mut Peer::router(child));
        assert_eq!(op.poll(&mut cm, ms(200)), Err(IE::Phase(IP::Complete)));
        assert_eq!(
            op.response(&mut cm, ms(200), &[]),
            Err(IE::Phase(IP::Complete))
        );
        assert_eq!(
            op.poll(&mut cm, ms(199)),
            Err(IE::Transaction(ConfigError::Time))
        );
    }
}

#[test]
fn initialized_identities_and_existing_configuration_are_verified_not_reassigned() {
    for child in [false, true] {
        let mut cm = ConfigManager::new();
        let route = if child {
            cm.connected(root(), 2).expect("child")
        } else {
            root()
        };
        let mut peer = Peer::router(child);
        let basic = peer.registers[&(2, 0, 1)] | (u32::from(child) << 20);
        peer.set(
            2,
            0,
            1,
            &[
                basic,
                if child { 2 } else { 0 },
                0x80000000,
                0x4000200a,
                0x82800000,
            ],
        );
        peer.set(2, 0, 6, &[3 << 24]);
        let mut op = RouterSetup::new(route, RouterPolicy::Usb3GenX);
        run_setup(&mut op, &mut cm, &mut peer).expect("matching preconfiguration");
        assert!(
            !peer
                .writes
                .iter()
                .any(|w| w.0 == 2 && (w.2 == 1 || w.2 == 5)),
            "immutable fields not rewritten"
        );
    }
    for variant in 0..4 {
        let mut cm = ConfigManager::new();
        let route = cm.connected(root(), 2).expect("child");
        let mut peer = Peer::router(true);
        let basic = peer.registers[&(2, 0, 1)] | (1 << 20);
        peer.set(2, 0, 1, &[basic, 2, 0x80000000, 0x4000200a]);
        match variant {
            0 => peer.set(2, 0, 2, &[3]),
            1 => peer.set(2, 0, 1, &[basic & !(7 << 20)]),
            2 => peer.set(2, 0, 4, &[0x4000000a]),
            _ => peer.set(2, 0, 5, &[0x80800000]),
        }
        let mut op = RouterSetup::new(route, RouterPolicy::Usb3GenX);
        assert_eq!(
            run_setup(&mut op, &mut cm, &mut peer),
            Err(if variant == 3 {
                IE::Policy
            } else {
                IE::Identity
            })
        );
        assert_eq!(op.poll(&mut cm, ms(200)), Err(IE::Phase(IP::Failed)));
        assert_eq!(
            op.response(&mut cm, ms(200), &[]),
            Err(IE::Phase(IP::Failed))
        );
    }
}

#[test]
fn initializer_refuses_active_router_and_adapter_time_domains() {
    for (space, address, bits) in [
        (2, 30, 16 << 16),
        (1, 15, 1 << 29),
        (1, 20, 1 << 15),
        (1, 21, 1 << 16),
    ] {
        let mut cm = ConfigManager::new();
        let route = cm.connected(root(), 2).expect("child");
        let mut peer = Peer::router(true);
        peer.set(space, u8::from(space == 1), address, &[bits]);
        let mut op = RouterSetup::new(route, RouterPolicy::Usb3GenX);
        assert_eq!(run_setup(&mut op, &mut cm, &mut peer), Err(IE::ActiveTmu));
        assert!(
            !peer.writes.iter().any(|w| w.0 == 1 || w.2 == 5),
            "no policy write after active domain observation"
        );
    }
}

#[test]
fn readiness_late_responses_and_total_initialization_budget_fail_closed() {
    for (late, ready) in [(50, true), (50, false), (51, true)] {
        let mut cm = ConfigManager::new();
        let mut peer = Peer::router(false);
        let mut op = RouterSetup::new(root(), RouterPolicy::Disabled);
        for _ in 0..2 {
            let words = op.poll(&mut cm, ZERO).expect("enumerate").expect("packet");
            op.response(&mut cm, ZERO, &peer.respond(&words))
                .expect("ack");
        }
        let words = op.poll(&mut cm, ZERO).expect("RR").expect("packet");
        let result = op.response(
            &mut cm,
            ms(late),
            &reply(&words, &[if ready { 1 << 24 } else { 0 }]),
        );
        assert_eq!(
            result,
            if late == 50 && ready {
                Ok(())
            } else {
                Err(IE::Deadline)
            }
        );
    }
    for response in [false, true] {
        let mut cm = ConfigManager::new();
        let mut op = RouterSetup::new(root(), RouterPolicy::Disabled);
        let read = op.poll(&mut cm, ZERO).expect("first read").expect("packet");
        let result = if response {
            op.response(&mut cm, ms(5000), &Peer::router(false).respond(&read))
        } else {
            op.poll(&mut cm, ms(5000)).map(|_| ())
        };
        assert_eq!(result, Err(IE::Deadline));
    }
}

#[test]
fn capability_write_ack_deadline_and_verification_failures_retain_ownership() {
    let mut cm = ConfigManager::new();
    let mut op = NotificationSetup::new(root());
    let read = op.poll(&mut cm, ZERO).expect("inspect").expect("packet");
    op.response(&mut cm, ZERO, &reply(&read, &[0]))
        .expect("idle");
    let write = op.poll(&mut cm, ZERO).expect("write").expect("packet");
    assert_eq!(
        op.response(&mut cm, ms(1000), &reply(&write, &[])),
        Err(CE::Deadline)
    );
    assert_eq!(
        op.response(&mut cm, ms(1000), &[]),
        Err(CE::Phase(CP::Failed))
    );
    assert_eq!(op.poll(&mut cm, ms(1000)), Err(CE::Phase(CP::Failed)));
    for metadata in [0x80000205, 0x40000205, 0xc0000201] {
        let (mut manager, mut setup, query) = start_cap();
        let mut data = [0; 18];
        data[0] = 16;
        data[16] = 5;
        data[17] = 0x31;
        setup
            .response(&mut manager, ZERO, &reply(&query, &data))
            .expect("get");
        for _ in 0..3 {
            let request = setup
                .poll(&mut manager, ZERO)
                .expect("operation")
                .expect("packet");
            let packet = ConfigPacket::decode(&request).expect("request");
            let response = if packet.kind() == K::WriteRequest {
                reply(&request, &[])
            } else {
                data[17] = 0x32;
                reply(&request, &data)
            };
            setup
                .response(&mut manager, ZERO, &response)
                .expect("set and get dispatch");
        }
        let verify = setup
            .poll(&mut manager, ZERO)
            .expect("verify")
            .expect("packet");
        data[16] = metadata;
        data[17] = 0x31;
        assert_eq!(
            setup.response(&mut manager, ZERO, &reply(&verify, &data)),
            Err(CE::Completion)
        );
    }
}
