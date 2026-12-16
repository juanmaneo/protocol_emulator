// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Actual config requests and remote PP observations, not a simulated drain callback.
#![cfg(test)]
use protocol_emulator::usb::usb4::configuration::{
    ConfigError, ConfigKind as K, ConfigManager, ConfigPacket, ConfigSpace, ConfigTarget,
    TopologyId,
};
use protocol_emulator::usb::usb4::path::{
    LanePath, LanePathConfig, PathError as E, PathPhase as P,
};
use protocol_emulator::usb::usb4::{AdapterNumber, HopId};
use std::time::Duration;
const ZERO: Duration = Duration::ZERO;
const fn ns(value: u64) -> Duration {
    Duration::from_nanos(value)
}
fn route() -> TopologyId {
    TopologyId::new(&[]).expect("root")
}
fn adapter(value: u8) -> AdapterNumber {
    AdapterNumber::new(value).expect("adapter")
}
fn hop(value: u8) -> HopId {
    HopId::new(value).expect("hop")
}
fn config() -> LanePathConfig {
    LanePathConfig::new(adapter(2), hop(9), 7, 3, 4).expect("valid dedicated config")
}
fn path() -> LanePath {
    LanePath::new(route(), adapter(1), hop(8)).expect("lane path")
}
fn response(words: &[u32], data: &[u32]) -> Vec<u32> {
    let request = ConfigPacket::decode(words).expect("actual outgoing request");
    let kind = if request.kind() == K::ReadRequest {
        K::ReadResponse
    } else {
        K::WriteResponse
    };
    ConfigPacket::new(
        kind,
        request.route(),
        request.target(),
        request.sequence(),
        data,
    )
    .expect("matching response")
    .dwords()
}

#[test]
fn specified_path_registers_and_complete_safe_teardown() {
    let mut cm = ConfigManager::new();
    let mut lane = path();
    assert_eq!(lane.phase(), P::Vacant);
    assert_eq!(config().words(), [0x800e_1009, 0x0300_0403]);
    assert_eq!(lane.poll(&mut cm, ZERO), Ok(None));
    let setup = lane
        .install(&mut cm, ZERO, config())
        .expect("setup request");
    let decoded = ConfigPacket::decode(&setup).expect("setup packet");
    assert_eq!(decoded.target().address(), 16);
    assert_eq!(decoded.target().count(), 2);
    assert_eq!(decoded.data(), config().words());
    assert_eq!(lane.phase(), P::Installing);
    assert_eq!(
        lane.install(&mut cm, ZERO, config()),
        Err(E::Phase(P::Installing))
    );
    assert_eq!(lane.teardown(&mut cm, ZERO), Err(E::Phase(P::Installing)));
    lane.response(&mut cm, ZERO, &response(&setup, &[]))
        .expect("executed remote setup");
    assert_eq!(lane.phase(), P::Active);
    assert_eq!(lane.poll(&mut cm, ZERO), Ok(None));
    let clear = lane.teardown(&mut cm, ZERO).expect("clear Valid request");
    assert_eq!(
        ConfigPacket::decode(&clear).expect("clear packet").data(),
        &[0x000e_1009, 0x0300_0403]
    );
    assert_eq!(lane.phase(), P::Clearing);
    lane.response(&mut cm, ZERO, &response(&clear, &[]))
        .expect("executed remote clear");
    assert_eq!(lane.phase(), P::Draining);
    let pending = lane.poll(&mut cm, ZERO).expect("PP read").expect("packet");
    let read = ConfigPacket::decode(&pending).expect("read request");
    assert_eq!(read.target().address(), 16);
    assert_eq!(read.target().count(), 2);
    assert_eq!(lane.phase(), P::ReadingPending);
    lane.response(&mut cm, ZERO, &response(&pending, &[0, 1 << 28]))
        .expect("still pending");
    assert_eq!(lane.phase(), P::Draining);
    let final_read = lane
        .poll(&mut cm, ZERO)
        .expect("another PP read")
        .expect("packet");
    lane.response(&mut cm, ns(1), &response(&final_read, &[1 << 28, 0]))
        .expect("actual PP clear");
    assert_eq!(lane.phase(), P::Quiet);
    assert_eq!(
        lane.install(&mut cm, ns(2000), config()),
        Err(E::Phase(P::Quiet))
    );
    assert_eq!(lane.poll(&mut cm, ns(2000)), Ok(None));
    assert_eq!(lane.phase(), P::Quiet, "1999ns is not the required 2us");
    assert_eq!(lane.poll(&mut cm, ns(2001)), Ok(None));
    assert_eq!(lane.phase(), P::Vacant);
    lane.install(&mut cm, ns(2001), config())
        .expect("reuse only after PP-clear plus 2us");
}

#[test]
fn v2_teardown_rejects_half_entry_replies_and_reads_pending_from_dw1() {
    let mut cm = ConfigManager::new();
    let mut lane = path();
    let setup = lane.install(&mut cm, ZERO, config()).expect("install pair");
    lane.response(&mut cm, ZERO, &response(&setup, &[]))
        .expect("setup acknowledged");
    let clear = lane.teardown(&mut cm, ZERO).expect("clear pair");
    let clear_request = ConfigPacket::decode(&clear).expect("clear packet");
    assert_eq!(clear_request.target().count(), 2);
    assert_eq!(
        clear_request.data()[1],
        config().words()[1],
        "clear preserves flow-control flags and priority"
    );
    let half_write = ConfigPacket::new(
        K::WriteResponse,
        route(),
        ConfigTarget::new(ConfigSpace::Path, 1, 16, 1).expect("half entry"),
        clear_request.sequence(),
        &[],
    )
    .expect("legacy single-DW ACK");
    assert_eq!(
        lane.response(&mut cm, ZERO, &half_write.dwords()),
        Err(E::Transaction(ConfigError::Mismatch))
    );
    assert_eq!(lane.phase(), P::Clearing);
    lane.response(&mut cm, ZERO, &response(&clear, &[]))
        .expect("pair ACK still owned");
    let pending = lane
        .poll(&mut cm, ZERO)
        .expect("pending poll")
        .expect("pair read");
    let query = ConfigPacket::decode(&pending).expect("pending request");
    assert_eq!(query.target().address(), 16);
    assert_eq!(query.target().count(), 2);
    let half_read = ConfigPacket::new(
        K::ReadResponse,
        route(),
        ConfigTarget::new(ConfigSpace::Path, 1, 17, 1).expect("DW1 only"),
        query.sequence(),
        &[0],
    )
    .expect("single-DW response");
    assert_eq!(
        lane.response(&mut cm, ZERO, &half_read.dwords()),
        Err(E::Transaction(ConfigError::Mismatch))
    );
    assert_eq!(
        lane.phase(),
        P::ReadingPending,
        "partial reply cannot authorize drain"
    );
    lane.response(&mut cm, ZERO, &response(&pending, &[0, 1 << 28]))
        .expect("DW1 reports pending");
    assert_eq!(lane.phase(), P::Draining);
    let empty = lane.poll(&mut cm, ZERO).expect("re-poll").expect("pair");
    lane.response(&mut cm, ZERO, &response(&empty, &[1 << 28, 0]))
        .expect("DW0 bit 28 is not PP");
    assert_eq!(lane.phase(), P::Quiet);
}

#[test]
fn invalid_configs_and_matching_guards_preserve_state() {
    assert!(matches!(
        LanePath::new(route(), adapter(1), hop(7)),
        Err(E::Configuration)
    ));
    for (output, credits, weight, priority) in [
        (7, 1, 1, 1),
        (8, 0, 1, 1),
        (8, 128, 1, 1),
        (8, 1, 0, 1),
        (8, 1, 16, 1),
        (8, 1, 1, 0),
        (8, 1, 1, 8),
    ] {
        assert_eq!(
            LanePathConfig::new(adapter(1), hop(output), credits, weight, priority),
            Err(E::Configuration)
        );
    }
    LanePathConfig::new(adapter(63), hop(127), 127, 15, 7).expect("upper limits");
    LanePathConfig::new(adapter(1), hop(8), 1, 1, 1).expect("lower limits");
    let mut cm = ConfigManager::new();
    let mut lane = path();
    assert_eq!(lane.response(&mut cm, ZERO, &[]), Err(E::Phase(P::Vacant)));
    assert_eq!(lane.teardown(&mut cm, ZERO), Err(E::Phase(P::Vacant)));
    let setup = lane.install(&mut cm, ns(2), config()).expect("setup");
    assert_eq!(lane.response(&mut cm, ns(1), &[]), Err(E::Time));
    assert_eq!(
        lane.response(&mut cm, ns(2), &[]),
        Err(E::Transaction(ConfigError::Shape))
    );
    let decoded = ConfigPacket::decode(&setup).expect("request");
    let other_route = TopologyId::new(&[1]).expect("route");
    let other_target = ConfigTarget::new(ConfigSpace::Path, 1, 18, 2).expect("range");
    for (kind, destination, range, sn, data) in [
        (K::WriteResponse, other_route, decoded.target(), 0, vec![]),
        (K::WriteResponse, route(), other_target, 0, vec![]),
        (K::ReadResponse, route(), decoded.target(), 0, vec![0, 0]),
        (K::WriteResponse, route(), decoded.target(), 1, vec![]),
    ] {
        let invalid =
            ConfigPacket::new(kind, destination, range, sn, &data).expect("valid but unrelated");
        assert_eq!(
            lane.response(&mut cm, ns(2), &invalid.dwords()),
            Err(E::Transaction(ConfigError::Mismatch))
        );
        assert_eq!(lane.phase(), P::Installing);
    }
    lane.response(&mut cm, ns(3), &response(&setup, &[]))
        .expect("original remains pending");
    assert_eq!(lane.teardown(&mut cm, ns(2)), Err(E::Time));
    assert_eq!(lane.install(&mut cm, ns(2), config()), Err(E::Time));
    assert_eq!(lane.poll(&mut cm, ns(2)), Err(E::Time));
}

#[test]
fn transaction_failures_never_authorize_use_or_reuse() {
    let mut cm = ConfigManager::new();
    let mut lane = path();
    let busy_target = ConfigTarget::new(ConfigSpace::Adapter, 2, 0, 0).expect("target");
    let busy = cm
        .request(ZERO, K::ReadRequest, route(), busy_target, &[])
        .expect("other transaction");
    assert_eq!(
        lane.install(&mut cm, ZERO, config()),
        Err(E::Transaction(ConfigError::Busy))
    );
    assert_eq!(lane.phase(), P::Vacant);
    cm.response(ZERO, &response(&busy, &[]))
        .expect("other response");
    let setup = lane.install(&mut cm, ZERO, config()).expect("setup");
    assert_eq!(lane.poll(&mut cm, ns(9_999_999)), Ok(None));
    assert_eq!(lane.poll(&mut cm, ns(10_000_000)), Ok(Some(setup.clone())));
    assert_eq!(lane.poll(&mut cm, ns(20_000_000)), Ok(Some(setup.clone())));
    assert_eq!(
        lane.poll(&mut cm, ns(30_000_000)),
        Err(E::Transaction(ConfigError::Timeout))
    );
    assert_eq!(
        lane.phase(),
        P::Installing,
        "timeout is not proof of setup or drain"
    );
    assert_eq!(
        lane.response(&mut cm, ns(30_000_000), &response(&setup, &[])),
        Err(E::Transaction(ConfigError::NoRequest))
    );
    let mut contender = path();
    assert_eq!(
        contender.install(&mut cm, ns(30_000_000), config()),
        Err(E::Transaction(ConfigError::PathInUse)),
        "a timeout cannot authorize another owner"
    );
    let mut fresh = LanePath::new(route(), adapter(1), hop(9)).expect("different entry");
    let installed = fresh
        .install(
            &mut cm,
            ns(30_000_000),
            LanePathConfig::new(adapter(2), hop(10), 7, 3, 4).expect("distinct egress reservation"),
        )
        .expect("fresh setup");
    fresh
        .response(&mut cm, ns(30_000_000), &response(&installed, &[]))
        .expect("setup executed");
    let blocking = cm
        .request(ns(30_000_000), K::ReadRequest, route(), busy_target, &[])
        .expect("busy");
    assert_eq!(
        fresh.teardown(&mut cm, ns(30_000_000)),
        Err(E::Transaction(ConfigError::Busy))
    );
    assert_eq!(fresh.phase(), P::Active);
    cm.response(ns(30_000_000), &response(&blocking, &[]))
        .expect("done");
    let clear = fresh.teardown(&mut cm, ns(30_000_000)).expect("clear");
    fresh
        .response(&mut cm, ns(30_000_000), &response(&clear, &[]))
        .expect("clear executed");
    let blocking_read = cm
        .request(ns(30_000_000), K::ReadRequest, route(), busy_target, &[])
        .expect("busy");
    assert_eq!(
        fresh.poll(&mut cm, ns(30_000_000)),
        Err(E::Transaction(ConfigError::Busy))
    );
    assert_eq!(fresh.phase(), P::Draining);
    cm.response(ns(30_000_000), &response(&blocking_read, &[]))
        .expect("done");
    fresh
        .poll(&mut cm, ns(30_000_000))
        .expect("can read PP now");
}

#[test]
fn wrapped_sequence_does_not_transfer_software_ownership() {
    let mut cm = ConfigManager::new();
    let mut lane = path();
    let setup = lane.install(&mut cm, ZERO, config()).expect("setup");
    let decoded = ConfigPacket::decode(&setup).expect("setup packet");
    cm.response(ZERO, &response(&setup, &[]))
        .expect("other dispatcher consumed response");
    assert_eq!(
        lane.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::NoRequest))
    );
    let other = ConfigTarget::new(ConfigSpace::Router, 0, 0, 0).expect("other target");
    assert_eq!(
        cm.request(
            ZERO,
            K::WriteRequest,
            route(),
            decoded.target(),
            decoded.data()
        ),
        Err(ConfigError::PathInUse)
    );
    for _ in 0..3 {
        let unrelated = cm
            .request(ZERO, K::ReadRequest, route(), other, &[])
            .expect("another transaction");
        cm.response(ZERO, &response(&unrelated, &[]))
            .expect("completed");
    }
    let wrapped = cm
        .request(ZERO, K::ReadRequest, route(), other, &[])
        .expect("wire SN wrapped");
    assert_eq!(
        ConfigPacket::decode(&wrapped)
            .expect("wrapped request")
            .sequence(),
        decoded.sequence()
    );
    assert_eq!(
        lane.response(&mut cm, ZERO, &response(&setup, &[])),
        Err(E::Transaction(ConfigError::Mismatch))
    );
    assert_eq!(
        lane.poll(&mut cm, ns(10_000_000)),
        Err(E::Transaction(ConfigError::Mismatch))
    );
    assert_eq!(lane.phase(), P::Installing);
    assert_eq!(
        cm.poll(ns(10_000_000)),
        Ok(Some(wrapped.clone())),
        "path did not retry the unrelated transaction"
    );
    cm.response(ns(10_000_000), &response(&wrapped, &[]))
        .expect("actual owner can retire request");
}

#[test]
fn path_reservation_blocks_aliases_raw_overlap_and_wrong_manager() {
    let mut cm = ConfigManager::new();
    let mut lane = path();
    let setup = lane.install(&mut cm, ZERO, config()).expect("setup");
    let mut other_cm = ConfigManager::new();
    assert_eq!(
        lane.response(&mut other_cm, ZERO, &response(&setup, &[])),
        Err(E::Transaction(ConfigError::PathInUse))
    );
    lane.response(&mut cm, ZERO, &response(&setup, &[]))
        .expect("setup executed");
    assert_eq!(
        lane.poll(&mut other_cm, ZERO),
        Err(E::Transaction(ConfigError::PathInUse))
    );
    assert_eq!(
        lane.teardown(&mut other_cm, ZERO),
        Err(E::Transaction(ConfigError::PathInUse))
    );
    let mut alias = path();
    assert_eq!(
        alias.install(&mut cm, ZERO, config()),
        Err(E::Transaction(ConfigError::PathInUse))
    );
    for (address, count) in [(15, 2), (16, 1), (17, 1)] {
        let range = ConfigTarget::new(ConfigSpace::Path, 1, address, count).expect("overlap");
        assert_eq!(
            cm.request(
                ZERO,
                K::WriteRequest,
                route(),
                range,
                &vec![0; usize::from(count)]
            ),
            Err(ConfigError::PathInUse)
        );
    }
    let child = cm.connected(route(), 1).expect("child observed");
    for (destination, adapter_num, address, count) in [
        (child, 1, 16, 1),
        (route(), 2, 16, 1),
        (route(), 1, 15, 1),
        (route(), 1, 18, 1),
        (route(), 1, 16, 0),
    ] {
        let range =
            ConfigTarget::new(ConfigSpace::Path, adapter_num, address, count).expect("non-overlap");
        let request = cm
            .request(
                ZERO,
                K::WriteRequest,
                destination,
                range,
                &vec![0; usize::from(count)],
            )
            .expect("non-overlapping write permitted");
        cm.response(ZERO, &response(&request, &[]))
            .expect("write done");
    }
    let clear = lane.teardown(&mut cm, ZERO).expect("clear");
    lane.response(&mut cm, ZERO, &response(&clear, &[]))
        .expect("clear done");
    let pending = lane
        .poll(&mut cm, ZERO)
        .expect("PP query")
        .expect("request");
    lane.response(&mut cm, ZERO, &response(&pending, &[0, 0]))
        .expect("PP clear");
    assert_eq!(
        alias.install(&mut cm, ns(1999), config()),
        Err(E::Transaction(ConfigError::PathInUse))
    );
    lane.poll(&mut cm, ns(2000)).expect("quiet elapsed");
    alias
        .install(&mut cm, ns(2000), config())
        .expect("entry available to another owner only after drain");
}

#[test]
fn asynchronous_error_cancellation_does_not_authorize_path_reuse() {
    use protocol_emulator::usb::usb4::notifications::{EventCode, RouterEvent};
    let mut cm = ConfigManager::new();
    let mut lane = path();
    let setup = lane.install(&mut cm, ZERO, config()).expect("setup write");
    let error = RouterEvent::notification(route(), EventCode::AddressError, 1, false)
        .expect("router's ambiguous partial-write error");
    let receipt = cm
        .receive_event(ZERO, &error.dwords())
        .expect("error delivered to policy");
    assert!(!receipt.duplicate());
    assert_eq!(receipt.acknowledgement(), None);
    assert_eq!(
        cm.cancel_request(ZERO)
            .expect("explicit cancel")
            .expect("original pending request")
            .dwords(),
        setup
    );
    assert_eq!(
        lane.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::NoRequest))
    );
    assert_eq!(
        lane.response(&mut cm, ZERO, &response(&setup, &[])),
        Err(E::Transaction(ConfigError::NoRequest))
    );
    assert_eq!(
        lane.phase(),
        P::Installing,
        "cancellation does not prove remote rollback"
    );
    let mut alias = path();
    assert_eq!(
        alias.install(&mut cm, ZERO, config()),
        Err(E::Transaction(ConfigError::PathInUse))
    );
    let target = ConfigTarget::new(ConfigSpace::Path, 1, 16, 2).expect("reserved entry");
    assert_eq!(
        cm.request(ZERO, K::WriteRequest, route(), target, &[0, 0]),
        Err(ConfigError::PathInUse),
        "raw writes cannot bypass the unresolved allocation"
    );
}

#[test]
fn unplug_invalidates_old_path_ownership_even_after_same_route_reconnects() {
    let mut cm = ConfigManager::new();
    let child = cm.connected(route(), 1).expect("child observed");
    let mut lane = LanePath::new(child, adapter(1), hop(8)).expect("child path");
    let setup = lane
        .install(&mut cm, ZERO, config())
        .expect("setup pending");
    assert!(
        cm.disconnected(child)
            .expect("unplug cancels pending and reservation")
    );
    assert_eq!(
        lane.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::PathInUse))
    );
    cm.connected(route(), 1)
        .expect("new connection at same route");
    let mut replacement = LanePath::new(child, adapter(1), hop(8)).expect("new path");
    replacement
        .install(&mut cm, ZERO, config())
        .expect("new connection can reserve");
    assert_eq!(
        lane.response(&mut cm, ZERO, &response(&setup, &[])),
        Err(E::Transaction(ConfigError::PathInUse))
    );
}
