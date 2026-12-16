// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Host scheduling, ownership and observed-register boundary cases.
use super::*;
use protocol_emulator::usb::usb4::HopId;
use protocol_emulator::usb::usb4::path::{LanePath, LanePathConfig, PathError};

#[test]
fn every_tunnel_io_stage_retains_ownership_across_busy_and_corrupt_packets() {
    let (mut cm, a, b, mut peers) = pair();
    let mut op = GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("tunnel");
    let probe = ConfigTarget::new(ConfigSpace::Router, 0, 0, 1).expect("probe");
    for tick in 200..500 {
        if op.phase() == TP::Active {
            op.teardown(&cm, ms(tick)).expect("drain after activation");
        }
        if op.phase() == TP::Quiet {
            return;
        }
        cm.request(ms(tick), K::ReadRequest, root(), probe, &[])
            .expect("unrelated request");
        assert_eq!(
            op.poll(&mut cm, ms(tick)),
            Err(TE::Transaction(ConfigError::Busy))
        );
        cm.cancel_request(ms(tick))
            .expect("cancel only unrelated request");
        let words = op
            .poll(&mut cm, ms(tick))
            .expect("same next step")
            .expect("packet");
        let response = respond_tunnel(&mut peers, &words);
        let mut corrupt = response.clone();
        corrupt[1] ^= 1;
        assert_eq!(
            op.response(&mut cm, ms(tick), &corrupt),
            Err(TE::Transaction(ConfigError::Crc))
        );
        op.response(&mut cm, ms(tick), &response)
            .expect("correct reply still owned");
    }
    panic!("finite lifecycle did not drain");
}

#[test]
fn late_tunnel_reply_and_idle_poll_time_cannot_authorize_progress() {
    let (mut cm, a, b, mut peers) = pair();
    let mut op = GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("tunnel");
    let read = op.poll(&mut cm, ms(200)).expect("inspect").expect("packet");
    assert_eq!(
        op.response(&mut cm, ms(1200), &respond_tunnel(&mut peers, &read)),
        Err(TE::Deadline)
    );
    assert_eq!(
        op.response(&mut cm, ms(1200), &[]),
        Err(TE::Phase(TP::Failed))
    );
    let (mut manager, p, c, mut actual) = pair();
    let mut active =
        GenXTunnel::new(&manager, &p, number(4), &c, number(3), [7, 7]).expect("tunnel");
    activate(&mut active, &mut manager, &mut actual).expect("active");
    assert_eq!(
        active.response(&mut manager, ms(400), &[]),
        Err(TE::Phase(TP::Active))
    );
    assert_eq!(active.poll(&mut manager, ms(500)), Ok(None));
    assert_eq!(
        active.teardown(&manager, ms(499)),
        Err(TE::Transaction(ConfigError::Time))
    );
}

#[test]
fn quiet_time_and_protocol_cooldown_are_independent_requirements() {
    let (mut cm, a, b, mut peers) = pair();
    let mut op = GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("tunnel");
    activate(&mut op, &mut cm, &mut peers).expect("active");
    op.teardown(&cm, ms(400)).expect("drain");
    for tick in 400..450 {
        let words = op.poll(&mut cm, ms(tick)).expect("drain").expect("packet");
        let p = ConfigPacket::decode(&words).expect("request");
        if p.kind() == K::ReadRequest
            && p.target().address() == 16
            && p.target().count() == 2
            && p.route() == root()
            && ((words[3] >> 19) & 63) == 2
        {
            op.response(&mut cm, ms(901), &reply(&words, &[1 << 28, 0]))
                .expect("last drain later than cooldown");
            break;
        }
        op.response(&mut cm, ms(tick), &respond_tunnel(&mut peers, &words))
            .expect("reply");
    }
    assert_eq!(op.phase(), TP::Quiet);
    assert_eq!(
        op.poll(&mut cm, ms(901) + Duration::from_micros(1)),
        Ok(None)
    );
    assert_eq!(
        op.phase(),
        TP::Quiet,
        "500ms alone does not satisfy the 2us quiet interval"
    );
    assert_eq!(
        op.poll(&mut cm, ms(901) + Duration::from_micros(2)),
        Ok(None)
    );
    assert_eq!(op.phase(), TP::Vacant);
}

fn custom_pair(variant: u8) -> (ConfigManager, ReadyRouter, ReadyRouter) {
    let mut cm = ConfigManager::new();
    let child = cm.connected(root(), 2).expect("child");
    let mut peers = [Peer::router(false), Peer::router(true)];
    match variant {
        0 => peers[0].set(1, 2, 5, &[7 | (31 << 11)]),
        1 => peers[1].set(1, 1, 5, &[31 | (7 << 11)]),
        2 => {
            peers[1].adapter(3, 2, 0);
        }
        3 => {
            peers[0].adapter(2, 2, 0);
            peers[0].adapter(3, 2, 0);
        }
        4 => {
            peers[0].set(1, 2, 9, &[0x0500, (2 << 16) | 8191]);
            peers[0].set(1, 2, 8191, &[0x010c]);
        }
        5 => peers[0].set(1, 2, 5, &[127 | (127 << 11)]),
        _ => {}
    }
    let mut a = RouterSetup::new(
        root(),
        if variant == 6 {
            RouterPolicy::Disabled
        } else {
            RouterPolicy::Usb3GenX
        },
    );
    let mut b = RouterSetup::new(child, RouterPolicy::Usb3GenX);
    run_setup(&mut a, &mut cm, &mut peers[0])
        .expect("inventory does not impose tunnel routing policy");
    run_setup_at(&mut b, &mut cm, &mut peers[1], 100).expect("child");
    (
        cm,
        a.ready().expect("parent").clone(),
        b.ready().expect("child").clone(),
    )
}

#[test]
fn tunnel_rejects_observed_adapter_limits_and_policy_without_guessing() {
    for variant in [0, 1, 2, 3, 4, 6] {
        let (cm, a, b) = custom_pair(variant);
        assert!(
            matches!(
                GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]),
                Err(TE::Unsupported)
            ),
            "variant {variant}"
        );
    }
    let (mut cm, a, b) = custom_pair(5);
    let mut peers = [Peer::router(false), Peer::router(true)];
    let mut op =
        GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("large path space");
    activate(&mut op, &mut cm, &mut peers).expect("multiple bounded reads scan all HopIDs");
}

#[test]
fn managed_claims_block_raw_writes_and_lane_installation_without_hiding_reads() {
    let (mut cm, a, b, mut peers) = pair();
    let mut op = GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("tunnel");
    let read = op
        .poll(&mut cm, ms(200))
        .expect("claim adapter")
        .expect("packet");
    op.response(&mut cm, ms(200), &respond_tunnel(&mut peers, &read))
        .expect("CL0");
    let control = ConfigTarget::new(ConfigSpace::Adapter, 2, 10, 1).expect("adapter");
    assert_eq!(
        cm.request(ms(200), K::WriteRequest, root(), control, &[0]),
        Err(ConfigError::ControlInUse)
    );
    let mut lane = LanePath::new(root(), number(2), HopId::new(9).expect("hop")).expect("path");
    let config =
        LanePathConfig::new(number(4), HopId::new(9).expect("hop"), 7, 1, 1).expect("config");
    assert_eq!(
        lane.install(&mut cm, ms(200), config),
        Err(PathError::Transaction(ConfigError::ControlInUse))
    );
}

#[test]
fn initialization_wait_retry_cancellation_and_incarnation_checks_are_public() {
    let mut cm = ConfigManager::new();
    let mut op = RouterSetup::new(root(), RouterPolicy::Disabled);
    let read = op.poll(&mut cm, ZERO).expect("start").expect("packet");
    assert_eq!(op.poll(&mut cm, ms(10)), Ok(Some(read.clone())));
    assert_eq!(
        op.response(&mut cm, ms(9), &[]),
        Err(IE::Transaction(ConfigError::Time))
    );
    cm.cancel_request(ms(10)).expect("cancel");
    assert_eq!(
        op.poll(&mut cm, ms(10)),
        Err(IE::Transaction(ConfigError::NoRequest))
    );
    let child = cm.connected(root(), 2).expect("child");
    let mut stale = RouterSetup::new(child, RouterPolicy::Disabled);
    stale.poll(&mut cm, ms(10)).expect("start");
    cm.disconnected(child).expect("remove");
    assert_eq!(
        stale.response(&mut cm, ms(10), &[]),
        Err(IE::Transaction(ConfigError::UnknownRouter))
    );
    let mut unknown = NotificationSetup::new(child);
    assert_eq!(
        unknown.poll(&mut cm, ms(10)),
        Err(CE::Transaction(ConfigError::UnknownRouter))
    );
    let mut replaced = RouterSetup::new(root(), RouterPolicy::Disabled);
    let mut manager = ConfigManager::new();
    run_setup(&mut replaced, &mut manager, &mut Peer::router(false)).expect("complete");
    assert_eq!(
        replaced.poll(&mut cm, ms(200)),
        Err(IE::Transaction(ConfigError::Mismatch))
    );
}

#[test]
fn session_retry_never_steals_a_cancelled_or_timed_out_request() {
    for timeout in [false, true] {
        let mut cm = ConfigManager::new();
        let mut op = NotificationSetup::new(root());
        let words = op.poll(&mut cm, ZERO).expect("start").expect("packet");
        if timeout {
            assert_eq!(op.poll(&mut cm, ms(10)), Ok(Some(words.clone())));
            assert_eq!(op.poll(&mut cm, ms(20)), Ok(Some(words)));
            assert_eq!(
                op.poll(&mut cm, ms(30)),
                Err(CE::Transaction(ConfigError::Timeout))
            );
        } else {
            cm.cancel_request(ZERO).expect("cancel");
            assert_eq!(
                op.poll(&mut cm, ZERO),
                Err(CE::Transaction(ConfigError::NoRequest))
            );
        }
    }
    let (mut cm, mut op, _) = start_cap();
    assert_eq!(
        op.response(&mut cm, Duration::ZERO, &[]),
        Err(CE::Transaction(ConfigError::Shape))
    );
    op.poll(&mut cm, ms(1)).expect("advance session time");
    assert_eq!(
        op.response(&mut cm, ZERO, &[]),
        Err(CE::Transaction(ConfigError::Time))
    );
}

#[test]
fn initializer_rejects_missing_upstream_and_out_of_bounds_tmu_registers() {
    for variant in 0..4 {
        let mut cm = ConfigManager::new();
        let route = cm.connected(root(), 2).expect("child");
        let mut peer = Peer::router(true);
        if variant == 0 {
            let v = peer.registers[&(2, 0, 1)];
            peer.set(2, 0, 1, &[(v & !(63 << 8)) | (2 << 8)]);
        }
        if variant == 1 {
            peer.adapter(1, 2, 0);
            peer.adapter(2, 2, 0);
        }
        if variant == 2 {
            peer.set(1, 1, 12, &[0x0500, (2 << 16) | 8183]);
            peer.set(1, 1, 8183, &[0x0316]);
        }
        if variant == 3 {
            peer.set(2, 0, 27, &[0x0500, (2 << 16) | 8189]);
            peer.set(2, 0, 8189, &[0x0300]);
        }
        let mut op = RouterSetup::new(route, RouterPolicy::Disabled);
        assert_eq!(
            run_setup(&mut op, &mut cm, &mut peer),
            Err(IE::Identity),
            "variant {variant}"
        );
    }
}

#[test]
fn tunnel_router_and_session_leases_reject_foreign_managers_and_failed_poll_time() {
    let (mut cm, a, b, _) = pair();
    let mut foreign = ConfigManager::new();
    assert!(matches!(
        GenXTunnel::new(&foreign, &a, number(4), &b, number(3), [7, 7]),
        Err(TE::Transaction(ConfigError::Mismatch))
    ));
    let mut op = GenXTunnel::new(&cm, &a, number(4), &b, number(3), [7, 7]).expect("tunnel");
    assert_eq!(
        op.poll(&mut foreign, ms(200)),
        Err(TE::Transaction(ConfigError::Mismatch))
    );
    op.poll(&mut cm, ms(200)).expect("own read");
    cm.cancel_request(ms(200))
        .expect("cancelled read never transfers ownership");
    let target = ConfigTarget::new(ConfigSpace::Router, 0, 0, 1).expect("target");
    cm.request(ms(211), K::ReadRequest, root(), target, &[])
        .expect("other request");
    assert_eq!(
        op.poll(&mut cm, ms(211)),
        Err(TE::Transaction(ConfigError::Mismatch))
    );
    assert_eq!(
        op.poll(&mut cm, ms(210)),
        Err(TE::Transaction(ConfigError::Time))
    );
}

#[test]
fn readiness_can_remain_pending_before_deadline_and_cr_cannot_arrive_late() {
    for late in [false, true] {
        let mut cm = ConfigManager::new();
        let child = cm.connected(root(), 2).expect("child");
        let mut peer = Peer::router(true);
        let mut op = RouterSetup::new(child, RouterPolicy::Disabled);
        let mut policy_at = 0;
        let mut delayed = false;
        let mut checked = false;
        for tick in 0..200 {
            let words = op.poll(&mut cm, ms(tick)).expect("poll").expect("packet");
            let packet = ConfigPacket::decode(&words).expect("request");
            if packet.kind() == K::WriteRequest && packet.target().address() == 5 {
                policy_at = tick;
            }
            let response = peer.respond(&words);
            if packet.kind() == K::ReadRequest && packet.target().address() == 6 {
                if !delayed {
                    op.response(&mut cm, ms(tick), &reply(&words, &[0]))
                        .expect("not ready yet");
                    delayed = true;
                    continue;
                }
                if policy_at != 0 {
                    assert_eq!(
                        op.response(
                            &mut cm,
                            ms(policy_at + if late { 51 } else { 50 }),
                            &response
                        ),
                        if late { Err(IE::Deadline) } else { Ok(()) }
                    );
                    checked = true;
                    break;
                }
            }
            op.response(&mut cm, ms(tick), &response).expect("reply");
        }
        assert!(checked, "configuration readiness was not reached");
    }
}
