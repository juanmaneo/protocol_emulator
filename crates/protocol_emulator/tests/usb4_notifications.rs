// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public event/manager contracts, with independently assembled Table 6-6..6-9 wire words.
#![cfg(test)]
use protocol_emulator::usb::usb4::AdapterNumber;
use protocol_emulator::usb::usb4::configuration::{
    ConfigError, ConfigKind, ConfigManager, ConfigPacket, ConfigSpace, ConfigTarget, TopologyId,
};
use protocol_emulator::usb::usb4::notifications::{
    EventCode as Code, EventError as E, EventKind, NotificationMode as Mode, RouterEvent,
};
use std::time::Duration;
const ZERO: Duration = Duration::ZERO;
const fn ns(value: u64) -> Duration {
    Duration::from_nanos(value)
}
fn root() -> TopologyId {
    TopologyId::new(&[]).expect("root")
}
fn adapter(value: u8) -> AdapterNumber {
    AdapterNumber::new(value).expect("adapter")
}
fn event(code: Code, info: u8, sequence: bool) -> RouterEvent {
    RouterEvent::notification(root(), code, info, sequence).expect("valid notification")
}
fn wire(pdf: u32, route: u64, upstream: bool, data: &[u32]) -> Vec<u32> {
    let length = u32::try_from((data.len() + 3) * 4).expect("bounded fixture");
    let mut header = (pdf << 28) | ((length & 255) << 8);
    let mut hec = 0u8;
    for byte in &header.to_be_bytes()[..3] {
        hec ^= byte;
        for _ in 0..8 {
            hec = (hec << 1) ^ if hec & 128 == 0 { 0 } else { 7 };
        }
    }
    header |= u32::from(hec ^ 0x55);
    let mut words = vec![
        header,
        u32::try_from(route >> 32).expect("route high") | (u32::from(upstream) << 31),
        u32::try_from(route & 0xffff_ffff).expect("route low"),
    ];
    words.extend_from_slice(data);
    let mut crc = u32::MAX;
    for byte in words[1..].iter().flat_map(|dw| dw.to_be_bytes()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0x82f6_3b78 };
        }
    }
    words.push(!crc);
    words
}

#[test]
fn all_defined_router_events_match_table_6_12_and_ack_policy() {
    for (code, raw, ack) in [
        (Code::ConnectionError, 0, false),
        (Code::LinkError, 1, true),
        (Code::AddressError, 2, false),
        (Code::AdapterError, 4, false),
        (Code::EnumeratedDomainError, 8, false),
        (Code::UnenumeratedDomainError, 9, false),
        (Code::LengthError, 11, false),
        (Code::HeaderError, 12, true),
        (Code::FlowControlError, 13, true),
        (Code::PlugError, 14, true),
        (Code::LockedAdapter, 15, false),
        (Code::DisplayPortBandwidth, 32, true),
        (Code::RouterOperationComplete, 33, false),
        (Code::PortOperationComplete, 34, false),
        (Code::PcieWake, 35, true),
        (Code::DisplayPortConnection, 36, true),
        (Code::DisplayPortDiscovery, 37, true),
        (Code::LinkRecovery, 38, false),
        (Code::AsymmetricLink, 39, false),
    ] {
        assert_eq!(code.raw(), raw);
        assert_eq!(code.requires_acknowledgement(), ack);
        let packet = event(code, 0, false);
        assert_eq!(packet.dwords(), wire(3, 0, true, &[u32::from(raw)]));
        assert_eq!(RouterEvent::decode(&packet.dwords()), Ok(packet));
        assert_eq!(packet.route(), root());
        assert_eq!(packet.kind(), EventKind::Notification { code, info: 0 });
        assert!(!packet.sequence());
        let mut cm = ConfigManager::new();
        let receipt = cm.receive_event(ZERO, &packet.dwords()).expect("event");
        assert_eq!(receipt.event(), packet);
        assert!(!receipt.duplicate());
        assert_eq!(receipt.acknowledgement().is_some(), ack);
        if ack {
            let expected = wire(4, 0, false, &[]);
            assert_eq!(receipt.acknowledgement(), Some(expected.as_slice()));
            assert_eq!(
                ConfigPacket::decode(&expected),
                Err(ConfigError::Shape),
                "ACK is not a Read/Write packet"
            );
        }
    }
}

#[test]
fn sequenced_notifications_reack_retries_without_repeating_effects() {
    let mut cm = ConfigManager::new();
    cm.notification_mode_observed(ZERO, root(), Mode::Sequenced)
        .expect("real capability operation completed");
    for (sequence, duplicate) in [
        (false, false),
        (false, true),
        (true, false),
        (true, true),
        (false, false),
    ] {
        let packet = event(Code::LinkError, 2, sequence);
        let receipt = cm
            .receive_event(ZERO, &packet.dwords())
            .expect("ordered event");
        assert_eq!(receipt.duplicate(), duplicate);
        assert_eq!(
            receipt.acknowledgement(),
            Some(wire(8, 0, false, &[u32::from(sequence)]).as_slice())
        );
        assert_eq!(
            RouterEvent::decode(&packet.dwords())
                .expect("decode")
                .sequence(),
            sequence
        );
    }
    cm.notification_mode_observed(ZERO, root(), Mode::Sequenced)
        .expect("idempotent observation");
    assert!(
        cm.receive_event(ZERO, &event(Code::LinkError, 2, false).dwords())
            .expect("retry")
            .duplicate()
    );
    assert_eq!(
        cm.receive_event(ns(10), &event(Code::HeaderError, 2, false).dwords()),
        Err(E::Sequence)
    );
    assert!(
        cm.receive_event(ZERO, &event(Code::LinkError, 2, false).dwords())
            .expect("failed event kept clock and identity")
            .duplicate()
    );
    assert_eq!(
        cm.receive_event(
            ns(10),
            &event(Code::RouterOperationComplete, 3, true).dwords()
        ),
        Err(E::Sequence),
        "a non-ACK notification must retain the most recent event's Sq (Table 6-6)"
    );
    let completed = event(Code::RouterOperationComplete, 3, false);
    assert_eq!(
        cm.receive_event(ZERO, &completed.dwords())
            .expect("non-ack event")
            .acknowledgement(),
        None
    );
    assert!(
        cm.receive_event(ZERO, &event(Code::LinkError, 2, false).dwords())
            .expect("non-ack event kept retry identity")
            .duplicate()
    );
    cm.notification_mode_observed(ZERO, root(), Mode::Legacy)
        .expect("disabled capability observed");
    for _ in 0..2 {
        assert!(
            !cm.receive_event(ZERO, &event(Code::LinkError, 2, false).dwords())
                .expect("legacy cannot infer duplicates")
                .duplicate()
        );
    }
    assert_eq!(
        cm.receive_event(ZERO, &event(Code::LinkError, 2, true).dwords()),
        Err(E::Sequence)
    );
}

#[test]
fn per_router_state_and_reconnect_do_not_leak_sequence_or_clock() {
    let mut cm = ConfigManager::new();
    let child = cm.connected(root(), 1).expect("observed child");
    let other = cm.connected(root(), 2).expect("observed other");
    let unknown = TopologyId::new(&[3]).expect("route");
    assert_eq!(
        cm.notification_mode_observed(ns(5), unknown, Mode::Sequenced),
        Err(ConfigError::UnknownRouter)
    );
    cm.notification_mode_observed(ns(1), child, Mode::Sequenced)
        .expect("mode for child");
    assert_eq!(
        cm.notification_mode_observed(ZERO, child, Mode::Legacy),
        Err(ConfigError::Time)
    );
    assert_eq!(
        cm.receive_event(ZERO, &[]),
        Err(E::Control(ConfigError::Time))
    );
    let child_packet =
        RouterEvent::notification(child, Code::FlowControlError, 1, true).expect("child event");
    assert_eq!(
        cm.receive_event(
            ns(5),
            &RouterEvent::notification(unknown, Code::FlowControlError, 1, false)
                .expect("unknown event")
                .dwords()
        ),
        Err(E::Control(ConfigError::UnknownRouter))
    );
    assert!(
        !cm.receive_event(ns(1), &child_packet.dwords())
            .expect("unknown event did not advance clock")
            .duplicate()
    );
    let other_packet =
        RouterEvent::notification(other, Code::FlowControlError, 1, true).expect("other event");
    assert_eq!(
        cm.receive_event(ns(1), &other_packet.dwords()),
        Err(E::Sequence),
        "mode is isolated by router"
    );
    cm.notification_mode_observed(ns(1), other, Mode::Sequenced)
        .expect("mode for other");
    assert!(
        !cm.receive_event(ns(1), &other_packet.dwords())
            .expect("first other event")
            .duplicate()
    );
    assert!(!cm.disconnected(child).expect("unplug child"));
    assert_eq!(
        cm.receive_event(ns(1), &child_packet.dwords()),
        Err(E::Control(ConfigError::UnknownRouter))
    );
    cm.connected(root(), 1).expect("new router at reused route");
    assert_eq!(
        cm.receive_event(ns(1), &child_packet.dwords()),
        Err(E::Sequence),
        "new router starts legacy"
    );
    cm.notification_mode_observed(ns(1), child, Mode::Sequenced)
        .expect("new router configured");
    assert!(
        !cm.receive_event(ns(1), &child_packet.dwords())
            .expect("new router has no old duplicate state")
            .duplicate()
    );
}

#[test]
fn hotplug_acknowledgements_are_ordered_per_adapter_without_enumerating_lanes() {
    let mut cm = ConfigManager::new();
    for (number, unplug, duplicate) in [
        (1, false, false),
        (1, false, true),
        (2, false, false),
        (1, true, false),
        (1, true, true),
        (1, false, false),
        (63, true, false),
    ] {
        let packet = RouterEvent::hotplug(root(), adapter(number), unplug);
        assert_eq!(
            packet.kind(),
            EventKind::HotPlug {
                adapter: adapter(number),
                unplug
            }
        );
        assert!(!packet.sequence());
        assert_eq!(
            packet.dwords(),
            wire(5, 0, true, &[u32::from(number) | (u32::from(unplug) << 31)])
        );
        assert_eq!(RouterEvent::decode(&packet.dwords()), Ok(packet));
        let receipt = cm
            .receive_event(ZERO, &packet.dwords())
            .expect("hotplug event");
        assert_eq!(receipt.duplicate(), duplicate);
        let pg = if unplug { 3 } else { 2 };
        assert_eq!(
            receipt.acknowledgement(),
            Some(wire(3, 0, false, &[7 | (u32::from(number) << 8) | (pg << 30)]).as_slice())
        );
    }
    let target = ConfigTarget::new(ConfigSpace::Router, 0, 0, 1).expect("range");
    assert_eq!(
        cm.request(
            ZERO,
            ConfigKind::ReadRequest,
            TopologyId::new(&[1]).expect("candidate route"),
            target,
            &[]
        ),
        Err(ConfigError::UnknownRouter),
        "Lane reports do not invent observed child routes"
    );
}

#[test]
fn unsupported_or_corrupt_events_are_fail_closed() {
    assert_eq!(
        RouterEvent::notification(root(), Code::LinkError, 64, false),
        Err(E::Info)
    );
    for code in [
        Code::EnumeratedDomainError,
        Code::UnenumeratedDomainError,
        Code::PcieWake,
    ] {
        assert_eq!(
            RouterEvent::notification(root(), code, 1, false),
            Err(E::Info)
        );
    }
    assert_eq!(
        RouterEvent::notification(root(), Code::RouterOperationComplete, 4, false),
        Err(E::Info)
    );
    assert_eq!(
        RouterEvent::decode(&[]),
        Err(E::Control(ConfigError::Shape))
    );
    assert_eq!(
        RouterEvent::decode(&wire(3, 0, false, &[1])),
        Err(E::Direction)
    );
    assert_eq!(RouterEvent::decode(&wire(2, 0, true, &[1])), Err(E::Shape));
    assert_eq!(RouterEvent::decode(&wire(3, 0, true, &[])), Err(E::Shape));
    assert_eq!(
        RouterEvent::decode(&wire(3, 0, true, &[1, 0])),
        Err(E::Shape)
    );
    assert_eq!(
        RouterEvent::decode(&wire(3, 0, true, &[1 << 30])),
        Err(E::Shape)
    );
    for code in [3, 7, 255] {
        assert_eq!(
            RouterEvent::decode(&wire(3, 0, true, &[u32::from(code)])),
            Err(E::UnsupportedCode(code))
        );
    }
    assert!(matches!(
        RouterEvent::decode(&wire(5, 0, true, &[0])),
        Err(E::Adapter(_))
    ));
    assert_eq!(
        RouterEvent::decode(&wire(3, 0x100, true, &[1])),
        Err(E::Control(ConfigError::Topology))
    );
    let good = event(Code::LinkError, 1, false).dwords();
    let mut bad_crc = good.clone();
    bad_crc[3] ^= 1;
    assert_eq!(
        RouterEvent::decode(&bad_crc),
        Err(E::Control(ConfigError::Crc))
    );
    let mut bad_hec = good.clone();
    bad_hec[0] ^= 3;
    assert!(matches!(
        RouterEvent::decode(&bad_hec),
        Err(E::Control(ConfigError::Header(_)))
    ));
    let mut one_bit = good.clone();
    one_bit[0] ^= 1 << 15;
    assert_eq!(RouterEvent::decode(&one_bit), RouterEvent::decode(&good));
    assert_eq!(
        RouterEvent::decode(&wire(3, 0, true, &[1 | (1 << 8) | (0x7fff << 15)])),
        RouterEvent::decode(&good)
    );
    assert_eq!(
        RouterEvent::decode(&wire(5, 0, true, &[1 | 0x7fff_ffc0])),
        Ok(RouterEvent::hotplug(root(), adapter(1), false))
    );
    let mut cm = ConfigManager::new();
    assert_eq!(
        cm.receive_event(ns(10), &bad_crc),
        Err(E::Control(ConfigError::Crc))
    );
    cm.receive_event(ZERO, &good)
        .expect("failed decode did not advance manager clock");
}

#[test]
fn asynchronous_errors_do_not_invent_correlation_with_pending_configuration() {
    let mut cm = ConfigManager::new();
    let range = ConfigTarget::new(ConfigSpace::Adapter, 1, 0, 1).expect("target");
    let request = cm
        .request(ZERO, ConfigKind::WriteRequest, root(), range, &[42])
        .expect("pending write");
    let notification = event(Code::AddressError, 1, false);
    let receipt = cm
        .receive_event(ZERO, &notification.dwords())
        .expect("indeterminate write error reported");
    assert_eq!(receipt.event(), notification);
    assert_eq!(receipt.acknowledgement(), None);
    assert_eq!(
        cm.poll(Duration::from_millis(10)),
        Ok(Some(request.clone())),
        "notification without a request SN did not falsely retire the request"
    );
    let decoded = ConfigPacket::decode(&request).expect("request");
    let reply = ConfigPacket::new(
        ConfigKind::WriteResponse,
        root(),
        range,
        decoded.sequence(),
        &[],
    )
    .expect("later actual response");
    cm.response(Duration::from_millis(10), &reply.dwords())
        .expect("only matching response retires request");
    assert_eq!(cm.cancel_request(ZERO), Err(ConfigError::Time));
    assert_eq!(cm.cancel_request(Duration::from_millis(10)), Ok(None));
    let second = cm
        .request(
            Duration::from_millis(10),
            ConfigKind::WriteRequest,
            root(),
            range,
            &[99],
        )
        .expect("second write");
    cm.receive_event(Duration::from_millis(10), &notification.dwords())
        .expect("ambiguous error still reaches policy");
    let cancelled = cm
        .cancel_request(Duration::from_millis(10))
        .expect("explicit fail-closed cancellation")
        .expect("request retained for diagnosis");
    assert_eq!(cancelled.dwords(), second);
    assert_eq!(cm.poll(Duration::from_millis(20)), Ok(None));
    let late = ConfigPacket::new(
        ConfigKind::WriteResponse,
        root(),
        range,
        cancelled.sequence(),
        &[],
    )
    .expect("late response");
    assert_eq!(
        cm.response(Duration::from_millis(20), &late.dwords()),
        Err(ConfigError::NoRequest)
    );
}
