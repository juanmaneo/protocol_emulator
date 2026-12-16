// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public read/response-driven capability walks, using Table 8 register encodings.
#![cfg(test)]
use protocol_emulator::usb::usb4::configuration::{
    ConfigError, ConfigKind as K, ConfigManager, ConfigPacket, ConfigSpace, ConfigTarget,
    TopologyId,
};
use protocol_emulator::usb::usb4::discovery::{
    CapabilityScan, DiscoveryError as E, DiscoveryState as State, DiscoveryTarget as Target,
};
use protocol_emulator::usb::usb4::{AdapterCapabilities, AdapterNumber, HopId};
use std::time::Duration;
const ZERO: Duration = Duration::ZERO;
fn root() -> TopologyId {
    TopologyId::new(&[]).expect("root")
}
fn number() -> AdapterNumber {
    AdapterNumber::new(1).expect("adapter")
}
fn basic(kind: u32, pointer: u8, input: u8, output: u8) -> Vec<u32> {
    vec![
        0,
        u32::from(pointer),
        0xff00_0000 | kind,
        1 << 20,
        0,
        u32::from(input) | (u32::from(output) << 11),
    ]
}
fn reply(request: &[u32], data: &[u32]) -> Vec<u32> {
    let decoded = ConfigPacket::decode(request).expect("real request");
    ConfigPacket::new(
        K::ReadResponse,
        decoded.route(),
        decoded.target(),
        decoded.sequence(),
        data,
    )
    .expect("valid response shape")
    .dwords()
}
fn request(scan: &mut CapabilityScan, cm: &mut ConfigManager) -> Vec<u32> {
    scan.poll(cm, ZERO).expect("poll").expect("real read")
}
fn respond(scan: &mut CapabilityScan, cm: &mut ConfigManager, data: &[u32]) -> Result<(), E> {
    let words = request(scan, cm);
    scan.response(cm, ZERO, &reply(&words, data))
}
fn adapter_scan(kind: u32, input: u8, output: u8) -> CapabilityScan {
    let mut cm = ConfigManager::new();
    let mut scan = CapabilityScan::new(root(), Target::Adapter(number()));
    let pointer = if kind == 2 || kind == 0 { 0 } else { 9 };
    respond(&mut scan, &mut cm, &basic(kind, pointer, input, output)).expect("basic");
    if kind == 1 {
        respond(&mut scan, &mut cm, &[0x010a]).expect("lane header");
        respond(&mut scan, &mut cm, &[0x030b]).expect("TMU header");
        respond(&mut scan, &mut cm, &[0x0600]).expect("port header");
    } else if pointer != 0 {
        respond(&mut scan, &mut cm, &[0x0400]).expect("protocol header");
    }
    scan
}

#[test]
fn basic_adapters_feed_real_routing_limits_without_guessing_types() {
    for kind in [
        1, 2, 0x100101, 0x100102, 0x0e0101, 0x0e0102, 0x0e0103, 0x200101, 0x200102, 0x210101,
        0x210102,
    ] {
        let scan = adapter_scan(kind, 31, 31);
        assert_eq!(scan.state(), State::Complete);
        let snapshot = scan.snapshot().expect("complete snapshot");
        assert_eq!(snapshot.target(), Target::Adapter(number()));
        assert_eq!(snapshot.basic_registers()[2] & 0x00ff_ffff, kind);
        let max_hop = HopId::new(31).expect("hop");
        let expected = match kind {
            1 => AdapterCapabilities::Lane {
                max_input: max_hop,
                max_output: max_hop,
            },
            2 => AdapterCapabilities::HostInterface { max_hop },
            _ => AdapterCapabilities::Protocol {
                max_input: max_hop,
                max_output: max_hop,
            },
        };
        assert_eq!(snapshot.routing_capabilities(), Ok(expected));
    }
    for (kind, input, output) in [(1, 7, 31), (1, 31, 7), (2, 31, 30), (2, 0, 0)] {
        assert_eq!(
            adapter_scan(kind, input, output)
                .snapshot()
                .expect("snapshot")
                .routing_capabilities(),
            Err(E::Limits)
        );
    }
    for kind in [0, 0xff0101] {
        assert_eq!(
            adapter_scan(kind, 31, 31)
                .snapshot()
                .expect("diagnostic snapshot")
                .routing_capabilities(),
            Err(E::UnsupportedAdapter(kind))
        );
    }
}

#[test]
fn router_and_vendor_extended_lists_follow_absolute_dword_pointers() {
    let mut cm = ConfigManager::new();
    let mut scan = CapabilityScan::new(root(), Target::Router);
    assert_eq!(scan.state(), State::Start);
    assert_eq!(scan.snapshot(), Err(E::State(State::Start)));
    assert_eq!(
        scan.response(&mut cm, ZERO, &[]),
        Err(E::State(State::Start))
    );
    let first = request(&mut scan, &mut cm);
    let first_decoded = ConfigPacket::decode(&first).expect("read");
    assert_eq!(first_decoded.target().address(), 0);
    assert_eq!(first_decoded.target().count(), 5);
    assert_eq!(scan.state(), State::Waiting);
    scan.response(
        &mut cm,
        ZERO,
        &reply(&first, &[0x1578_8086, 27, 0, 0, 0x4000_000a]),
    )
    .expect("v2 basic registers");
    assert_eq!(scan.state(), State::Ready);
    assert_eq!(scan.snapshot(), Err(E::State(State::Ready)));
    respond(&mut scan, &mut cm, &[0x03ff]).expect("required TMU, next at255");
    respond(&mut scan, &mut cm, &[0x0006_0500]).expect("VSEC header");
    let extension = request(&mut scan, &mut cm);
    assert_eq!(
        ConfigPacket::decode(&extension)
            .expect("extension request")
            .target()
            .address(),
        256
    );
    scan.response(&mut cm, ZERO, &reply(&extension, &[(2 << 16) | 1]))
        .expect_err("this deliberately points into basic registers");
    assert_eq!(scan.state(), State::Failed);
    let mut full = CapabilityScan::new(root(), Target::Router);
    respond(&mut full, &mut cm, &[0, 27, 0, 0, 0x4000_0000]).expect("basic");
    respond(&mut full, &mut cm, &[0x03ff]).expect("TMU");
    respond(&mut full, &mut cm, &[0x0006_0500]).expect("VSEC");
    respond(&mut full, &mut cm, &[(2 << 16) | 8190]).expect("VSEC next8190");
    respond(&mut full, &mut cm, &[0x0007_0500]).expect("second VSEC at8190");
    respond(&mut full, &mut cm, &[2 << 16]).expect("VSEC ends exactly at8192");
    let snapshot = full.snapshot().expect("complete");
    assert_eq!(snapshot.target(), Target::Router);
    assert_eq!(snapshot.routing_capabilities(), Err(E::NotAdapter));
    assert_eq!(snapshot.headers().len(), 3);
    assert_eq!(snapshot.headers()[0].id, 3);
    assert_eq!(snapshot.headers()[0].vendor, None);
    assert_eq!(snapshot.headers()[1].address, 255);
    assert_eq!(snapshot.headers()[1].vendor, Some(6));
    assert_eq!(snapshot.headers()[1].length, Some(2));
    assert_eq!(snapshot.headers()[1].next, 8190);
    assert_eq!(snapshot.headers()[2].address, 8190);
    assert_eq!(full.poll(&mut cm, ZERO), Err(E::State(State::Complete)));
}

#[test]
fn malformed_basics_missing_capabilities_and_pointer_ranges_fail_closed() {
    for (target, data, expected) in [
        (
            Target::Router,
            vec![0, 27, 0, 0, 0x2000_0000],
            E::Version(0x20),
        ),
        (
            Target::Router,
            vec![0, 0, 0, 0, 0x4000_0000],
            E::MissingCapability(3),
        ),
        (Target::Router, vec![0, 26, 0, 0, 0x4000_0000], E::Address),
        (
            Target::Adapter(number()),
            vec![0, 0, 0, 2 << 20, 0, 0],
            E::AdapterIdentity,
        ),
        (
            Target::Adapter(number()),
            basic(1, 0, 31, 31),
            E::MissingCapability(1),
        ),
        (
            Target::Adapter(number()),
            basic(0x200101, 0, 31, 31),
            E::MissingCapability(4),
        ),
        (Target::Adapter(number()), basic(2, 8, 31, 31), E::Address),
    ] {
        let mut cm = ConfigManager::new();
        let mut scan = CapabilityScan::new(root(), target);
        assert_eq!(respond(&mut scan, &mut cm, &data), Err(expected));
        assert_eq!(scan.state(), State::Failed);
        assert_eq!(scan.snapshot(), Err(E::State(State::Failed)));
        assert_eq!(scan.poll(&mut cm, ZERO), Err(E::State(State::Failed)));
    }
    for (data, expected) in [(0x0100, E::MissingCapability(3)), (0x010a, E::Cycle)] {
        let mut cm = ConfigManager::new();
        let mut lane = CapabilityScan::new(root(), Target::Adapter(number()));
        respond(&mut lane, &mut cm, &basic(1, 9, 31, 31)).expect("basic");
        if data == 0x010a {
            respond(&mut lane, &mut cm, &[data]).expect("next10");
            assert_eq!(respond(&mut lane, &mut cm, &[0x0309]), Err(expected));
        } else {
            assert_eq!(respond(&mut lane, &mut cm, &[data]), Err(expected));
        }
    }
    let mut cm = ConfigManager::new();
    let mut lane = CapabilityScan::new(root(), Target::Adapter(number()));
    respond(&mut lane, &mut cm, &basic(1, 9, 31, 31)).expect("basic");
    respond(&mut lane, &mut cm, &[0x010a]).expect("Lane");
    assert_eq!(
        respond(&mut lane, &mut cm, &[0x0300]),
        Err(E::MissingCapability(6))
    );
}

#[test]
fn vendor_lengths_overlaps_and_extended_address_boundaries() {
    for (header, extended, expected) in [
        (0x0201_050a, None, E::Cycle),
        (0x0001_0500, Some(1 << 16), E::Address),
        (0x0001_0500, Some(0), E::Address),
        (0x0001_0500, Some((2 << 16) | 8192), E::Address),
    ] {
        let mut cm = ConfigManager::new();
        let mut scan = CapabilityScan::new(root(), Target::Adapter(number()));
        respond(&mut scan, &mut cm, &basic(2, 9, 31, 31)).expect("basic");
        if let Some(word) = extended {
            respond(&mut scan, &mut cm, &[header]).expect("VSEC first word");
            assert_eq!(respond(&mut scan, &mut cm, &[word]), Err(expected));
        } else {
            assert_eq!(respond(&mut scan, &mut cm, &[header]), Err(expected));
        }
    }
    for (destination, final_header, expected) in [
        (8191, 0x0001_0500, E::Address),
        (8190, 0x0301_0500, E::Address),
    ] {
        let mut cm = ConfigManager::new();
        let mut scan = CapabilityScan::new(root(), Target::Adapter(number()));
        respond(&mut scan, &mut cm, &basic(2, 9, 31, 31)).expect("basic");
        respond(&mut scan, &mut cm, &[0x0001_0500]).expect("VSEC");
        respond(&mut scan, &mut cm, &[(2 << 16) | destination]).expect("extended next");
        assert_eq!(respond(&mut scan, &mut cm, &[final_header]), Err(expected));
    }
    let mut cm = ConfigManager::new();
    let mut scan = CapabilityScan::new(root(), Target::Adapter(number()));
    respond(&mut scan, &mut cm, &basic(2, 9, 31, 31)).expect("basic");
    respond(&mut scan, &mut cm, &[0x0201_050b]).expect("VSC length2 endsat11");
    respond(&mut scan, &mut cm, &[0x9900])
        .expect("opaque unknown capability skipped, not executed");
    assert_eq!(
        scan.snapshot().expect("complete").headers()[0].length,
        Some(2)
    );
}

#[test]
fn backward_vendor_extent_cannot_cover_an_already_discovered_header() {
    let mut cm = ConfigManager::new();
    let mut scan = CapabilityScan::new(root(), Target::Adapter(number()));
    respond(&mut scan, &mut cm, &basic(2, 20, 31, 31)).expect("basic");
    respond(&mut scan, &mut cm, &[0x0001_0500]).expect("VSEC header at20");
    respond(&mut scan, &mut cm, &[(2 << 16) | 9]).expect("legal backward next pointer");
    assert_eq!(
        respond(&mut scan, &mut cm, &[0x0c01_0500]),
        Err(E::Cycle),
        "the VSC at9 includes the previously read header at20"
    );
    assert_eq!(scan.state(), State::Failed);
}

#[test]
fn independent_manager_clock_and_router_changes_leave_scan_errors_atomic() {
    let mut cm = ConfigManager::new();
    let child = cm.connected(root(), 1).expect("child");
    let mut scan = CapabilityScan::new(child, Target::Router);
    let first = request(&mut scan, &mut cm);
    cm.notification_mode_observed(
        Duration::from_nanos(10),
        root(),
        protocol_emulator::usb::usb4::notifications::NotificationMode::Legacy,
    )
    .expect("another valid operation advances manager clock");
    assert_eq!(
        scan.poll(&mut cm, Duration::from_nanos(5)),
        Err(E::Transaction(ConfigError::Time))
    );
    assert_eq!(
        scan.poll(&mut cm, Duration::from_nanos(4)),
        Err(E::Transaction(ConfigError::Time))
    );
    assert_eq!(scan.state(), State::Waiting);
    cm.disconnected(child).expect("unplug");
    assert_eq!(
        scan.response(
            &mut cm,
            Duration::from_nanos(10),
            &reply(&first, &[0, 27, 0, 0, 0x4000_0000])
        ),
        Err(E::Transaction(ConfigError::UnknownRouter))
    );
    assert_eq!(scan.state(), State::Waiting);
    cm.connected(root(), 1).expect("replacement");
    assert_eq!(
        scan.response(
            &mut cm,
            Duration::from_nanos(10),
            &reply(&first, &[0, 27, 0, 0, 0x4000_0000])
        ),
        Err(E::Transaction(ConfigError::Mismatch))
    );
}

#[test]
fn traversal_is_bounded_at_64_headers() {
    for overflow in [false, true] {
        let mut cm = ConfigManager::new();
        let mut scan = CapabilityScan::new(root(), Target::Adapter(number()));
        respond(&mut scan, &mut cm, &basic(2, 9, 31, 31)).expect("basic");
        for index in 0..64 {
            let next = if index == 63 && !overflow {
                0
            } else {
                index + 10
            };
            let result = respond(&mut scan, &mut cm, &[0x9900 | next]);
            if index == 63 && overflow {
                assert_eq!(result, Err(E::Limit));
            } else {
                result.expect("bounded header");
            }
        }
        assert_eq!(
            scan.state(),
            if overflow {
                State::Failed
            } else {
                State::Complete
            }
        );
    }
}

#[test]
fn retry_ownership_time_integrity_and_cancellation_are_not_bypassed() {
    let mut cm = ConfigManager::new();
    let mut scan = CapabilityScan::new(root(), Target::Adapter(number()));
    let first = request(&mut scan, &mut cm);
    let mut corrupt = reply(&first, &basic(2, 0, 31, 31));
    corrupt[1] ^= 1;
    assert_eq!(
        scan.response(&mut cm, ZERO, &corrupt),
        Err(E::Transaction(ConfigError::Crc))
    );
    assert_eq!(scan.poll(&mut cm, Duration::from_millis(1)), Ok(None));
    assert_eq!(
        scan.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::Time))
    );
    assert_eq!(
        scan.response(&mut cm, ZERO, &[]),
        Err(E::Transaction(ConfigError::Time))
    );
    assert_eq!(
        scan.poll(&mut cm, Duration::from_millis(10)),
        Ok(Some(first.clone()))
    );
    assert_eq!(
        scan.poll(&mut cm, Duration::from_millis(20)),
        Ok(Some(first.clone()))
    );
    assert_eq!(
        scan.poll(&mut cm, Duration::from_millis(30)),
        Err(E::Transaction(ConfigError::Timeout))
    );
    assert_eq!(scan.state(), State::Failed);
    let mut fresh = CapabilityScan::new(root(), Target::Adapter(number()));
    let second = fresh
        .poll(&mut cm, Duration::from_millis(30))
        .expect("new walk")
        .expect("read");
    cm.cancel_request(Duration::from_millis(30))
        .expect("cancel read");
    assert_eq!(
        fresh.response(
            &mut cm,
            Duration::from_millis(30),
            &reply(&second, &basic(2, 0, 31, 31))
        ),
        Err(E::Transaction(ConfigError::NoRequest))
    );
    assert_eq!(
        fresh.poll(&mut cm, Duration::from_millis(30)),
        Err(E::Transaction(ConfigError::NoRequest))
    );
    let other = ConfigTarget::new(ConfigSpace::Router, 0, 0, 1).expect("other range");
    cm.request(
        Duration::from_millis(30),
        K::ReadRequest,
        root(),
        other,
        &[],
    )
    .expect("another owner");
    assert_eq!(
        fresh.poll(&mut cm, Duration::from_millis(30)),
        Err(E::Transaction(ConfigError::Mismatch))
    );
}

#[test]
fn router_replacement_and_wrong_managers_never_mix_capability_data() {
    let mut cm = ConfigManager::new();
    let child = cm.connected(root(), 1).expect("child");
    let mut scan = CapabilityScan::new(child, Target::Adapter(number()));
    respond(&mut scan, &mut cm, &basic(2, 9, 31, 31)).expect("basic");
    cm.disconnected(child).expect("removed");
    assert_eq!(
        scan.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::UnknownRouter))
    );
    cm.connected(root(), 1).expect("replacement");
    assert_eq!(
        scan.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::Mismatch))
    );
    let mut unknown = CapabilityScan::new(TopologyId::new(&[2]).expect("unknown"), Target::Router);
    assert_eq!(
        unknown.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::UnknownRouter))
    );
    let mut waiting = CapabilityScan::new(child, Target::Adapter(number()));
    let first = request(&mut waiting, &mut cm);
    let mut wrong_cm = ConfigManager::new();
    wrong_cm.connected(root(), 1).expect("unrelated child");
    assert_eq!(
        waiting.response(&mut wrong_cm, ZERO, &reply(&first, &basic(2, 0, 31, 31))),
        Err(E::Transaction(ConfigError::Mismatch))
    );
    let mut busy = CapabilityScan::new(child, Target::Router);
    assert_eq!(
        busy.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::Busy))
    );
    assert_eq!(busy.state(), State::Start);
    cm.disconnected(child).expect("cancelled by unplug");
    assert_eq!(
        waiting.poll(&mut cm, ZERO),
        Err(E::Transaction(ConfigError::UnknownRouter))
    );
}
