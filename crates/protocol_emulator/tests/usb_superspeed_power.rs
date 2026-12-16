// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Connector-completion-driven downstream power policy, no electrical test hooks.
#![cfg(test)]
use protocol_emulator::usb::superspeed::link_commands::Gen1LinkCommand as Cmd;
use protocol_emulator::usb::superspeed::power::{
    EntryPolicy as Permission, Gen1PowerPolicy as Policy, LowPowerState as Low, PowerError as E,
    PowerEvent as Event, PowerState as State,
};
use std::time::Duration;
const ZERO: Duration = Duration::ZERO;
const fn us(value: u64) -> Duration {
    Duration::from_micros(value)
}
fn request_command(target: Low) -> Cmd {
    match target {
        Low::U1 => Cmd::LgoU1,
        Low::U2 => Cmd::LgoU2,
        Low::U3 => Cmd::LgoU3,
    }
}
fn local_entry(target: Low) -> Policy {
    let mut policy = Policy::new(ZERO);
    policy
        .request(ZERO, target)
        .expect("higher-layer approved local request");
    assert_eq!(policy.state(), State::Requesting(target));
    assert!(
        policy.packets_allowed(),
        "an unsent LGO must not strand new work"
    );
    assert!(policy.commands_allowed());
    assert_eq!(policy.pending_command(), Some(request_command(target)));
    policy
        .command_transmitted(ZERO, request_command(target))
        .expect("last LGO symbol");
    assert!(!policy.packets_allowed(), "issuing LGO stops new packets");
    policy
        .receive(ZERO, Cmd::Lau, Permission::Reject, true)
        .expect("peer accepts");
    assert_eq!(policy.pending_command(), Some(Cmd::Lpma));
    policy
        .command_transmitted(ZERO, Cmd::Lpma)
        .expect("last LPMA symbol");
    assert_eq!(policy.state(), State::LowPower(target));
    assert!(!policy.commands_allowed());
    assert_eq!(policy.retry_request(), None);
    policy
}
fn accept(target: Low) -> Policy {
    let mut policy = Policy::new(ZERO);
    assert_eq!(
        policy.receive(ZERO, request_command(target), Permission::Allow, true),
        Ok(None)
    );
    assert_eq!(policy.state(), State::Accepting(target));
    assert_eq!(policy.pending_command(), Some(Cmd::Lau));
    policy
        .command_transmitted(ZERO, Cmd::Lau)
        .expect("LAU completed");
    assert!(!policy.commands_allowed());
    policy
}

#[test]
fn local_u1_u2_u3_entry_and_rejection_are_boundary_driven() {
    for target in [Low::U1, Low::U2, Low::U3] {
        local_entry(target);
        let mut policy = Policy::new(ZERO);
        policy.request(ZERO, target).expect("request");
        assert_eq!(
            policy.advance_time(us(100)),
            Ok(State::Requesting(target)),
            "enqueue is not connector completion"
        );
        policy
            .command_transmitted(us(100), request_command(target))
            .expect("sent");
        policy
            .receive(us(101), Cmd::Lxu, Permission::Allow, true)
            .expect("reply");
        assert_eq!(
            policy.state(),
            if target == Low::U3 {
                State::Requesting(target)
            } else {
                State::U0
            }
        );
        if target != Low::U3 {
            assert_eq!(policy.retry_request(), None);
        }
    }
}

#[test]
fn peer_entry_acceptance_force_accept_and_concurrent_downstream_priority() {
    for target in [Low::U1, Low::U2] {
        let mut policy = Policy::new(ZERO);
        for (permission, quiet) in [(Permission::Reject, true), (Permission::Allow, false)] {
            assert_eq!(
                policy.receive(ZERO, request_command(target), permission, quiet),
                Ok(Some(Cmd::Lxu))
            );
            assert_eq!(policy.state(), State::U0);
        }
        assert_eq!(
            policy.receive(
                ZERO,
                request_command(target),
                Permission::ForceAccept,
                false
            ),
            Ok(None)
        );
        policy
            .command_transmitted(ZERO, Cmd::Lau)
            .expect("forced acceptance");
        assert_eq!(
            policy.receive(us(1), Cmd::Lpma, Permission::Reject, false),
            Ok(None)
        );
        assert_eq!(policy.state(), State::LowPower(target));
        assert_eq!(
            policy.receive(us(1), Cmd::LgoU1, Permission::ForceAccept, true),
            Ok(None),
            "no commands after LAU/LPMA"
        );
    }
    for target in [Low::U1, Low::U2, Low::U3] {
        let mut policy = Policy::new(ZERO);
        policy.request(ZERO, target).expect("local request wins");
        assert_eq!(
            policy.receive(ZERO, Cmd::LgoU1, Permission::ForceAccept, true),
            Ok(Some(Cmd::Lxu))
        );
        policy
            .command_transmitted(ZERO, request_command(target))
            .expect("LGO");
        assert_eq!(
            policy.receive(ZERO, Cmd::LgoU2, Permission::Allow, true),
            Ok(Some(Cmd::Lxu))
        );
    }
}

#[test]
fn unexpected_commands_are_ignored_and_invalid_callbacks_are_typed() {
    let mut policy = Policy::new(us(1));
    assert_eq!(policy.state(), State::U0);
    assert!(policy.packets_allowed());
    assert_eq!(policy.pending_command(), None);
    assert!(!policy.receiver_detection_due());
    for command in [Cmd::LgoU3, Cmd::Lau, Cmd::Lxu, Cmd::Lpma, Cmd::Lup] {
        assert_eq!(
            policy.receive(us(1), command, Permission::Allow, true),
            Ok(None)
        );
        assert_eq!(
            policy.state(),
            State::U0,
            "upstream cannot request U3 and unsolicited replies do not change state"
        );
    }
    assert_eq!(
        policy.command_transmitted(us(1), Cmd::Lau),
        Err(E::Callback)
    );
    assert_eq!(policy.command_transmitted(ZERO, Cmd::Lau), Err(E::Time));
    assert_eq!(policy.request(ZERO, Low::U1), Err(E::Time));
    assert_eq!(
        policy.receive(ZERO, Cmd::Lau, Permission::Allow, true),
        Err(E::Time)
    );
    assert_eq!(policy.advance_time(ZERO), Err(E::Time));
    assert_eq!(policy.event(ZERO, Event::Disable), Err(E::Time));
    assert_eq!(policy.recovery_complete(us(1)), Err(E::State));
    policy.request(us(1), Low::U1).expect("request");
    assert_eq!(policy.request(us(1), Low::U2), Err(E::State));
    assert_eq!(
        policy.command_transmitted(us(1), Cmd::LgoU2),
        Err(E::Callback)
    );
    assert_eq!(policy.pending_command(), Some(Cmd::LgoU1));
    for event in [
        Event::LocalExit,
        Event::LfpsComplete,
        Event::Ping,
        Event::ReceiverDetected(true),
        Event::U2Inactivity,
    ] {
        assert_eq!(policy.event(us(1), event), Err(E::State));
    }
    for error in [E::State, E::Callback, E::Time, E::Residency, E::RetryDelay] {
        assert!(
            !error.to_string().is_empty(),
            "power errors must be readable"
        );
    }
}

#[test]
fn pm_timeouts_and_third_u3_failure_require_distinct_ltssm_actions() {
    for target in [Low::U1, Low::U2] {
        let mut policy = Policy::new(ZERO);
        policy.request(ZERO, target).expect("request");
        policy
            .command_transmitted(ZERO, request_command(target))
            .expect("LGO done");
        assert_eq!(policy.advance_time(us(3)), Ok(State::Requesting(target)));
        assert_eq!(policy.advance_time(us(4)), Ok(State::Recovery));
        assert_eq!(policy.retry_request(), Some(target));
        assert_eq!(policy.recovery_complete(us(4)), Ok(State::U0));
        let mut accepting = accept(target);
        assert_eq!(accepting.advance_time(us(7)), Ok(State::Accepting(target)));
        assert_eq!(
            accepting.advance_time(us(8)),
            Ok(State::LowPower(target)),
            "missing LPMA delays entry, never invents Recovery"
        );
    }
    let mut policy = Policy::new(ZERO);
    for attempt in 1..=3 {
        let now = us((attempt - 1) * 4);
        policy
            .request(now, Low::U3)
            .expect("retry higher-layer-approved U3");
        policy
            .command_transmitted(now, Cmd::LgoU3)
            .expect("LGO done");
        let expected = if attempt == 3 {
            State::Inactive
        } else {
            State::Recovery
        };
        assert_eq!(policy.advance_time(us(attempt * 4)), Ok(expected));
        if attempt != 3 {
            assert_eq!(policy.recovery_complete(us(attempt * 4)), Ok(State::U0));
        }
    }
}

#[test]
fn ts1_before_lpma_goes_to_recovery_and_admin_directives_are_explicit() {
    let mut policy = accept(Low::U1);
    assert_eq!(policy.event(us(1), Event::Recovery), Ok(State::Recovery));
    assert_eq!(policy.recovery_complete(ZERO), Err(E::Time));
    assert_eq!(policy.recovery_complete(us(1)), Ok(State::U0));
    assert_eq!(policy.event(us(2), Event::Inactive), Ok(State::Inactive));
    assert_eq!(policy.event(us(2), Event::Disable), Ok(State::Disabled));
    assert_eq!(policy.event(us(2), Event::WarmReset), Ok(State::RxDetect));
}

#[test]
fn u1_minimum_residency_peer_exit_ping_and_u2_inactivity() {
    let mut policy = local_entry(Low::U1);
    assert_eq!(
        policy.event(ZERO, Event::Recovery),
        Err(E::State),
        "sleep cannot skip the physical LFPS exit handshake"
    );
    assert_eq!(policy.event(us(2), Event::LocalExit), Err(E::Residency));
    assert_eq!(
        policy.event(us(3), Event::LocalExit),
        Ok(State::Exiting(Low::U1))
    );
    assert_eq!(
        policy.event(us(4), Event::LfpsComplete),
        Ok(State::Recovery)
    );
    assert_eq!(policy.recovery_complete(us(5)), Ok(State::U0));
    let mut peer = local_entry(Low::U1);
    assert_eq!(
        peer.event(ZERO, Event::PeerExit),
        Ok(State::Exiting(Low::U1)),
        "minimum residency applies only to initiating exit"
    );
    assert_eq!(peer.event(us(1), Event::LfpsComplete), Ok(State::Recovery));
    assert_eq!(
        peer.recovery_complete(us(10000)),
        Ok(State::U0),
        "peer-initiated exit has no local 6ms exit timer"
    );
    let mut ping = local_entry(Low::U1);
    assert_eq!(
        ping.event(us(299999), Event::Ping),
        Ok(State::LowPower(Low::U1))
    );
    assert_eq!(ping.advance_time(us(599998)), Ok(State::LowPower(Low::U1)));
    assert_eq!(ping.advance_time(us(599999)), Ok(State::RxDetect));
    let mut inactivity = local_entry(Low::U1);
    assert_eq!(
        inactivity.event(us(3), Event::U2Inactivity),
        Ok(State::LowPower(Low::U2))
    );
    assert_eq!(
        inactivity.advance_time(us(100002)),
        Ok(State::LowPower(Low::U2))
    );
    assert!(!inactivity.receiver_detection_due());
    inactivity.advance_time(us(100003)).expect("100ms elapsed");
    assert!(inactivity.receiver_detection_due());
    assert_eq!(
        inactivity.event(us(100003), Event::ReceiverDetected(true)),
        Ok(State::LowPower(Low::U2))
    );
    assert!(!inactivity.receiver_detection_due());
    assert_eq!(
        inactivity.event(us(100004), Event::ReceiverDetected(false)),
        Ok(State::RxDetect)
    );
}

#[test]
fn lfps_timeout_and_six_ms_exit_bound_do_not_claim_recovery_success() {
    let mut exit = local_entry(Low::U2);
    exit.event(ZERO, Event::LocalExit).expect("LFPS start");
    assert_eq!(exit.advance_time(us(1999)), Ok(State::Exiting(Low::U2)));
    assert_eq!(exit.advance_time(us(2000)), Ok(State::Inactive));
    assert_eq!(exit.event(us(2000), Event::LfpsComplete), Err(E::State));
    let mut slow = local_entry(Low::U2);
    slow.event(ZERO, Event::LocalExit).expect("LFPS start");
    slow.event(us(1), Event::LfpsComplete)
        .expect("LFPS ends, training starts");
    assert_eq!(slow.recovery_complete(us(6000)), Ok(State::Inactive));
    let mut timely = local_entry(Low::U2);
    timely.event(ZERO, Event::LocalExit).expect("LFPS start");
    timely
        .event(us(1), Event::LfpsComplete)
        .expect("LFPS complete");
    assert_eq!(timely.recovery_complete(us(5999)), Ok(State::U0));
    assert_eq!(timely.advance_time(us(10000)), Ok(State::U0));
}

#[test]
fn peer_lfps_after_lost_lpma_is_held_until_entry_timer_expires() {
    let mut policy = accept(Low::U1);
    assert_eq!(
        policy.event(us(1), Event::PeerExit),
        Ok(State::Accepting(Low::U1))
    );
    assert_eq!(policy.advance_time(us(7)), Ok(State::Accepting(Low::U1)));
    assert_eq!(
        policy.advance_time(us(8)),
        Ok(State::Exiting(Low::U1)),
        "respond only after completing low-power entry"
    );
    assert_eq!(
        policy.event(us(9), Event::LfpsComplete),
        Ok(State::Recovery)
    );
}

#[test]
fn u3_wakeup_has_ten_ms_handshake_and_hundred_ms_retry_not_six_ms_exit_limit() {
    let mut wake = local_entry(Low::U3);
    wake.advance_time(us(100000))
        .expect("U3 receiver detection interval");
    assert!(wake.receiver_detection_due());
    wake.event(us(100000), Event::LocalExit)
        .expect("start U3 wakeup");
    assert_eq!(wake.advance_time(us(109999)), Ok(State::Exiting(Low::U3)));
    assert_eq!(wake.advance_time(us(110000)), Ok(State::LowPower(Low::U3)));
    assert_eq!(wake.event(us(209999), Event::LocalExit), Err(E::RetryDelay));
    assert_eq!(
        wake.event(us(210000), Event::LocalExit),
        Ok(State::Exiting(Low::U3))
    );
    wake.event(us(210001), Event::LfpsComplete)
        .expect("wakeup completed");
    assert_eq!(wake.recovery_complete(us(220000)), Ok(State::U0));
}
