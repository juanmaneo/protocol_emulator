// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Configuration packets through public APIs, including independent Appendix A.2 CRC vectors.
#![cfg(test)]
use protocol_emulator::usb::usb4::configuration::{
    ConfigError as E, ConfigKind as K, ConfigManager, ConfigPacket, ConfigSpace as S, ConfigTarget,
    TopologyId,
};

use std::time::Duration;

fn root() -> TopologyId {
    TopologyId::new(&[]).expect("root route")
}
fn target(space: S, adapter: u8, address: u16, count: u8) -> ConfigTarget {
    ConfigTarget::new(space, adapter, address, count).expect("valid target")
}
fn packet(kind: K, route: TopologyId, range: ConfigTarget, sn: u8, data: &[u32]) -> ConfigPacket {
    ConfigPacket::new(kind, route, range, sn, data).expect("valid packet")
}
const fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}
// Independent CRC fixture mutation, retaining real wire integrity around malformed fields.
fn protect(words: &mut [u32]) {
    let mut hec = 0u8;
    for byte in &words[0].to_be_bytes()[..3] {
        hec ^= byte;
        for _ in 0..8 {
            hec = (hec << 1) ^ if hec & 128 == 0 { 0 } else { 7 };
        }
    }
    words[0] = (words[0] & !255) | u32::from(hec ^ 0x55);
    let mut crc = u32::MAX;
    for byte in words[1..words.len() - 1]
        .iter()
        .flat_map(|dw| dw.to_be_bytes())
    {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0x82f6_3b78 };
        }
    }
    let last = words.len() - 1;
    words[last] = !crc;
}

#[test]
fn appendix_a2_and_all_packet_shapes() {
    let read = packet(K::ReadRequest, root(), target(S::Router, 0, 0, 1), 0, &[]);
    assert_eq!(&read.dwords()[1..], &[0, 0, 0x0400_2000, 0x2fc9_67ac]);
    let response = packet(
        K::ReadResponse,
        root(),
        target(S::Router, 5, 0, 1),
        0,
        &[0x1578_8086],
    );
    assert_eq!(
        &response.dwords()[1..],
        &[0x8000_0000, 0, 0x0428_2000, 0x1578_8086, 0x5a9b_0181]
    );
    for space in [S::Path, S::Adapter, S::Router, S::Counters] {
        for kind in [
            K::ReadRequest,
            K::ReadResponse,
            K::WriteRequest,
            K::WriteResponse,
        ] {
            for count in [0, 1, 60] {
                let data = if matches!(kind, K::ReadResponse | K::WriteRequest) {
                    vec![0x0123_4567; usize::from(count)]
                } else {
                    vec![]
                };
                let range = target(space, 0, 8191, count);
                let route = TopologyId::new(&[1, 2, 3, 4, 63]).expect("deepest route");
                let value = packet(kind, route, range, 3, &data);
                assert_eq!(ConfigPacket::decode(&value.dwords()), Ok(value.clone()));
                assert_eq!(value.kind(), kind);
                assert_eq!(value.route().raw(), 0x003f_0403_0201);
                assert_eq!(value.target().address(), 8191);
                assert_eq!(value.target().count(), count);
                assert_eq!(value.sequence(), 3);
                assert_eq!(value.data(), data);
                if count == 60 && !data.is_empty() {
                    assert_eq!(
                        value.dwords()[0] & 0xff00,
                        0,
                        "256-byte length encodes zero"
                    );
                }
            }
        }
    }
}

#[test]
fn checked_fields_and_wire_faults() {
    for adapters in [&[0][..], &[64], &[1, 2, 3, 4, 5, 6]] {
        assert_eq!(TopologyId::new(adapters), Err(E::Topology));
    }
    for (adapter, address, count) in [(64, 0, 0), (0, 8192, 0), (0, 0, 61)] {
        assert_eq!(
            ConfigTarget::new(S::Path, adapter, address, count),
            Err(E::Target)
        );
    }
    let range = target(S::Router, 0, 0, 1);
    assert_eq!(
        ConfigPacket::new(K::ReadRequest, root(), range, 4, &[]),
        Err(E::Sequence)
    );
    assert_eq!(
        ConfigPacket::new(K::ReadRequest, root(), range, 0, &[0]),
        Err(E::Shape)
    );
    assert_eq!(
        ConfigPacket::new(K::ReadResponse, root(), range, 0, &[]),
        Err(E::Shape)
    );
    assert_eq!(
        ConfigPacket::new(K::WriteRequest, root(), target(S::Router, 1, 0, 0), 0, &[]),
        Err(E::Target)
    );
    let good = packet(K::ReadRequest, root(), range, 0, &[]).dwords();
    assert_eq!(ConfigPacket::decode(&[]), Err(E::Shape));
    assert_eq!(ConfigPacket::decode(&[0; 66]), Err(E::Shape));
    let mut corrupt = good.clone();
    corrupt[1] ^= 1;
    assert_eq!(ConfigPacket::decode(&corrupt), Err(E::Crc));
    let mut corrected = good.clone();
    corrected[0] ^= 1 << 10;
    assert_eq!(
        ConfigPacket::decode(&corrected),
        ConfigPacket::decode(&good)
    );
    let mut bad_hec = good.clone();
    bad_hec[0] ^= 3;
    assert!(matches!(ConfigPacket::decode(&bad_hec), Err(E::Header(_))));
    for (index, mask, error) in [
        (0, 1 << 8, E::Shape),
        (0, 1 << 16, E::Shape),
        (0, 1 << 27, E::Shape),
        (0, 3 << 28, E::Shape),
        (0, 1 << 28, E::Shape),
        (2, 1 << 8, E::Topology),
        (1, 1, E::Topology),
        (3, 63 << 13, E::Target),
        (3, 1 << 19, E::Target),
    ] {
        let mut invalid = good.clone();
        invalid[index] ^= mask;
        protect(&mut invalid);
        assert_eq!(
            ConfigPacket::decode(&invalid),
            Err(error),
            "field index {index} mask {mask:x}"
        );
    }
    let mut reserved = good.clone();
    reserved[1] |= 0x7f00_0000;
    reserved[2] |= 0xc0;
    reserved[3] |= 0xe000_0000;
    protect(&mut reserved);
    assert_eq!(
        ConfigPacket::decode(&reserved),
        ConfigPacket::decode(&good),
        "reserved bits ignored after CRC"
    );
    let mut extra = good;
    extra.insert(4, 0);
    extra[0] = (extra[0] & !0xff00) | (20 << 8);
    protect(&mut extra);
    assert_eq!(ConfigPacket::decode(&extra), Err(E::Shape));
}

#[test]
fn topology_observation_boundaries_and_subtree_cancellation() {
    let mut cm = ConfigManager::default();
    let unknown = TopologyId::new(&[10]).expect("route");
    assert_eq!(cm.connected(unknown, 1), Err(E::UnknownRouter));
    assert_eq!(cm.connected(root(), 0), Err(E::Topology));
    let branch = cm.connected(root(), 1).expect("observed branch");
    let leaf = cm.connected(branch, 2).expect("observed leaf");
    let sibling = cm.connected(root(), 2).expect("observed sibling");
    assert_eq!(cm.connected(root(), 1), Err(E::TopologyFull));
    assert_eq!(cm.disconnected(root()), Err(E::Topology));
    assert_eq!(cm.disconnected(unknown), Err(E::UnknownRouter));
    cm.request(
        ms(0),
        K::ReadRequest,
        leaf,
        target(S::Adapter, 1, 0, 0),
        &[],
    )
    .expect("leaf query");
    assert!(!cm.disconnected(sibling).expect("unrelated unplug"));
    assert!(cm.disconnected(branch).expect("cancels descendant query"));
    assert_eq!(cm.poll(ms(1)), Ok(None));
    assert_eq!(
        cm.request(ms(1), K::ReadRequest, leaf, target(S::Path, 1, 0, 0), &[]),
        Err(E::UnknownRouter)
    );
    let mut parent = root();
    for _ in 0..5 {
        parent = cm.connected(parent, 3).expect("five legal levels");
    }
    assert_eq!(cm.connected(parent, 1), Err(E::Topology));
    let mut full = ConfigManager::new();
    for adapter in 1..=63 {
        full.connected(root(), adapter).expect("64 including root");
    }
    assert_eq!(
        full.connected(TopologyId::new(&[1]).expect("parent"), 1),
        Err(E::TopologyFull)
    );
}

#[test]
fn serialized_transactions_sequence_wrap_retry_deadlines_and_error_atomicity() {
    let mut cm = ConfigManager::new();
    let range = target(S::Router, 0, 0, 1);
    let response_target = target(S::Router, 5, 0, 1);
    assert_eq!(
        cm.request(ms(5), K::ReadResponse, root(), range, &[1]),
        Err(E::Shape)
    );
    assert_eq!(
        cm.request(ms(5), K::WriteRequest, root(), range, &[]),
        Err(E::Shape)
    );
    let request = cm
        .request(ms(1), K::ReadRequest, root(), range, &[])
        .expect("errors preserve clock/SN");
    assert_eq!(
        ConfigPacket::decode(&request).expect("request").sequence(),
        0
    );
    assert_eq!(
        cm.request(ms(2), K::ReadRequest, root(), range, &[]),
        Err(E::Busy)
    );
    assert_eq!(
        cm.request(ms(0), K::ReadRequest, root(), range, &[]),
        Err(E::Time)
    );
    assert_eq!(cm.poll(ms(0)), Err(E::Time));
    assert_eq!(cm.response(ms(0), &request), Err(E::Time));
    assert_eq!(cm.response(ms(2), &[]), Err(E::Shape));
    for invalid in [
        packet(K::ReadRequest, root(), range, 0, &[]),
        packet(K::WriteResponse, root(), range, 0, &[]),
        packet(
            K::ReadResponse,
            TopologyId::new(&[1]).expect("route"),
            range,
            0,
            &[1],
        ),
        packet(K::ReadResponse, root(), target(S::Router, 0, 1, 1), 0, &[1]),
        packet(K::ReadResponse, root(), range, 1, &[1]),
    ] {
        assert_eq!(cm.response(ms(2), &invalid.dwords()), Err(E::Mismatch));
    }
    assert_eq!(cm.poll(Duration::from_micros(10_999)), Ok(None));
    assert_eq!(cm.poll(ms(11)), Ok(Some(request.clone())));
    assert_eq!(cm.poll(ms(21)), Ok(Some(request.clone())));
    assert_eq!(cm.poll(ms(31)), Err(E::Timeout));
    let late = packet(K::ReadResponse, root(), response_target, 0, &[1]);
    assert_eq!(cm.response(ms(31), &late.dwords()), Err(E::NoRequest));
    for expected in [1, 2, 3, 0] {
        let next = cm
            .request(ms(31), K::ReadRequest, root(), range, &[])
            .expect("next query");
        assert_eq!(
            ConfigPacket::decode(&next).expect("request").sequence(),
            expected
        );
        let reply = packet(K::ReadResponse, root(), response_target, expected, &[7]);
        assert_eq!(cm.response(ms(31), &reply.dwords()), Ok(reply));
    }
    assert_eq!(cm.poll(ms(32)), Ok(None));
    let adapter = target(S::Adapter, 2, 7, 0);
    cm.request(ms(32), K::WriteRequest, root(), adapter, &[])
        .expect("write query");
    let mismatch = packet(
        K::WriteResponse,
        root(),
        target(S::Adapter, 3, 7, 0),
        1,
        &[],
    );
    assert_eq!(cm.response(ms(32), &mismatch.dwords()), Err(E::Mismatch));
    assert_eq!(
        cm.response(
            ms(32),
            &packet(K::WriteResponse, root(), adapter, 1, &[]).dwords()
        )
        .expect("write response")
        .kind(),
        K::WriteResponse
    );
}
