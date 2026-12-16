// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
use protocol_emulator::usb::usb4::credits::{
    CreditError, DedicatedIngress, FlowControl, LinkState, WireEgress,
};
use protocol_emulator::usb::usb4::packet::TunneledPacket;
use protocol_emulator::usb::usb4::wire::{self, CreditGrantRecord, CreditSync, CreditTarget};
use protocol_emulator::usb::usb4::{HopId, TunneledHeader};
use std::error::Error;
type TestResult = Result<(), Box<dyn Error>>;

fn packet(hop: u8) -> Result<TunneledPacket, Box<dyn Error>> {
    Ok(TunneledPacket::new(
        TunneledHeader::new(1, HopId::new(hop)?, 1)?,
        &[0x55],
    )?)
}
fn grant(hop: u8, credits: u8) -> Result<CreditGrantRecord, Box<dyn Error>> {
    Ok(CreditGrantRecord {
        target: CreditTarget::Path(HopId::new(hop)?),
        credits,
    })
}

#[test]
fn dedicated_wire_roundtrip_restores_only_dequeued_credit_and_wraps() -> TestResult {
    let hop = HopId::new(8)?;
    let mut egress = WireEgress::new(LinkState::Active);
    egress.configure_path(hop, FlowControl::Dedicated)?;
    let mut ingress = DedicatedIngress::new(hop, 1)?;
    assert_eq!(egress.transmit(&packet(8)?), Err(CreditError::Exhausted));
    for _ in 0..520 {
        let wire_grant = wire::encode_grants(&[ingress.grant()])?;
        for record in wire::decode_grants(&wire_grant)? {
            assert!(egress.grant(record?));
        }
        let encoded = egress.transmit(&packet(8)?)?;
        ingress.receive(&encoded)?;
        assert_eq!(egress.transmit(&packet(8)?), Err(CreditError::Exhausted));
        assert_eq!(ingress.dequeue(), Some(packet(8)?));
        assert_eq!(ingress.dequeue(), None);
    }
    assert_eq!(
        egress.sync_packets()?,
        vec![CreditSync {
            target: CreditTarget::Path(hop),
            consumed: 8
        }]
    );
    Ok(())
}

#[test]
fn dropped_packet_repaired_by_sync_without_allocating_phantom_buffer() -> TestResult {
    let hop = HopId::new(127)?;
    let mut egress = WireEgress::new(LinkState::Active);
    egress.configure_path(hop, FlowControl::Dedicated)?;
    let mut ingress = DedicatedIngress::new(hop, 2)?;
    assert!(egress.grant(ingress.grant()));
    let lost = egress.transmit(&packet(127)?)?;
    assert_eq!(lost.len(), 2);
    ingress.receive(&egress.transmit(&packet(127)?)?)?;
    assert_eq!(egress.transmit(&packet(127)?), Err(CreditError::Exhausted));
    let sync = egress.sync_packets()?[0];
    ingress.synchronize(CreditSync::decode(&sync.dwords())?)?;
    assert!(egress.grant(ingress.grant()));
    ingress.receive(&egress.transmit(&packet(127)?)?)?;
    assert_eq!(
        ingress.receive(&wire::encode_tunneled(&packet(127)?)),
        Err(CreditError::Exhausted)
    );
    assert_eq!(ingress.dequeue(), Some(packet(127)?));
    assert_eq!(ingress.dequeue(), Some(packet(127)?));
    assert_eq!(ingress.dequeue(), None);
    Ok(())
}

#[test]
fn half_window_absolute_grants_are_not_deltas_and_paths_are_isolated() -> TestResult {
    let mut link = WireEgress::new(LinkState::Active);
    for hop in [8, 9] {
        link.configure_path(HopId::new(hop)?, FlowControl::Dedicated)?;
    }
    for credits in [0, 128, 129, 255] {
        assert!(link.grant(grant(8, credits)?));
        assert_eq!(link.transmit(&packet(8)?), Err(CreditError::Exhausted));
    }
    assert!(link.grant(grant(8, 1)?));
    assert!(link.grant(grant(8, 1)?));
    link.transmit(&packet(8)?)?;
    assert_eq!(link.transmit(&packet(8)?), Err(CreditError::Exhausted));
    assert_eq!(link.transmit(&packet(9)?), Err(CreditError::Exhausted));
    assert!(link.grant(grant(9, 127)?));
    for _ in 0..127 {
        link.transmit(&packet(9)?)?;
    }
    assert_eq!(link.transmit(&packet(9)?), Err(CreditError::Exhausted));
    Ok(())
}

#[test]
fn shared_and_restricted_credit_consumption_is_atomic() -> TestResult {
    let mut link = WireEgress::new(LinkState::Active);
    link.configure_path(HopId::new(8)?, FlowControl::Shared)?;
    link.configure_path(HopId::new(9)?, FlowControl::RestrictedShared)?;
    link.configure_path(HopId::new(10)?, FlowControl::Disabled)?;
    assert!(!link.grant(grant(8, 1)?));
    assert!(!link.grant(grant(10, 1)?));
    assert!(link.grant(grant(9, 1)?));
    assert_eq!(link.transmit(&packet(9)?), Err(CreditError::Exhausted));
    assert!(link.grant(CreditGrantRecord {
        target: CreditTarget::Shared,
        credits: 2
    }));
    link.transmit(&packet(9)?)?;
    assert_eq!(link.transmit(&packet(9)?), Err(CreditError::Exhausted));
    link.transmit(&packet(8)?)?;
    assert_eq!(link.transmit(&packet(8)?), Err(CreditError::Exhausted));
    link.transmit(&packet(10)?)?;
    assert_eq!(
        link.sync_packets()?,
        vec![
            CreditSync {
                target: CreditTarget::Path(HopId::new(9)?),
                consumed: 1
            },
            CreditSync {
                target: CreditTarget::Shared,
                consumed: 2
            }
        ]
    );
    assert_eq!(
        link.disable_path(HopId::new(9)?)?,
        Some(CreditSync {
            target: CreditTarget::Shared,
            consumed: 2
        })
    );
    assert!(!link.grant(grant(9, 9)?));
    assert_eq!(
        link.transmit(&packet(9)?),
        Err(CreditError::DisabledPath(9))
    );
    assert_eq!(link.disable_path(HopId::new(8)?)?, None);
    assert!(!link.grant(CreditGrantRecord {
        target: CreditTarget::Shared,
        credits: 5
    }));
    link.configure_path(HopId::new(8)?, FlowControl::Shared)?;
    assert_eq!(link.transmit(&packet(8)?), Err(CreditError::Exhausted));
    assert_eq!(
        link.sync_packets()?,
        vec![CreditSync {
            target: CreditTarget::Shared,
            consumed: 0
        }]
    );
    Ok(())
}

#[test]
fn physical_state_blocks_dispatch_and_sync_but_keeps_counters() -> TestResult {
    let mut link = WireEgress::new(LinkState::Inactive);
    link.configure_path(HopId::new(8)?, FlowControl::Dedicated)?;
    assert!(link.grant(grant(8, 1)?));
    for state in [LinkState::Inactive, LinkState::LowPower] {
        link.set_link_state(state);
        assert_eq!(link.transmit(&packet(8)?), Err(CreditError::LinkNotActive));
        assert_eq!(link.sync_packets(), Err(CreditError::LinkNotActive));
    }
    link.set_link_state(LinkState::Active);
    link.transmit(&packet(8)?)?;
    assert_eq!(link.transmit(&packet(8)?), Err(CreditError::Exhausted));
    Ok(())
}

#[test]
fn invalid_configuration_and_ingress_errors_do_not_mutate_credit_state() -> TestResult {
    let mut link = WireEgress::new(LinkState::Active);
    assert_eq!(
        link.configure_path(HopId::new(0)?, FlowControl::Shared),
        Err(CreditError::Scheme(0))
    );
    assert_eq!(
        link.configure_path(HopId::new(1)?, FlowControl::Dedicated),
        Err(CreditError::Scheme(1))
    );
    link.configure_path(HopId::new(0)?, FlowControl::Dedicated)?;
    link.configure_path(HopId::new(1)?, FlowControl::Disabled)?;
    assert_eq!(
        link.configure_path(HopId::new(1)?, FlowControl::Disabled),
        Err(CreditError::AlreadyConfigured(1))
    );
    assert_eq!(
        link.disable_path(HopId::new(99)?),
        Err(CreditError::DisabledPath(99))
    );
    assert!(!link.grant(grant(99, 1)?));
    assert_eq!(link.transmit(&packet(1)?), Err(CreditError::Scheme(1)));
    assert_eq!(
        link.transmit(&packet(99)?),
        Err(CreditError::DisabledPath(99))
    );
    for capacity in [0, 128, 255] {
        assert!(matches!(
            DedicatedIngress::new(HopId::new(8)?, capacity),
            Err(CreditError::Allocation(_))
        ));
    }
    assert!(matches!(
        DedicatedIngress::new(HopId::new(7)?, 1),
        Err(CreditError::Scheme(7))
    ));
    let mut rx = DedicatedIngress::new(HopId::new(8)?, 127)?;
    let initial = rx.grant();
    assert_eq!(
        rx.receive(&wire::encode_tunneled(&packet(9)?)),
        Err(CreditError::WrongPath)
    );
    assert!(matches!(rx.receive(&[]), Err(CreditError::Wire(_))));
    assert_eq!(
        rx.synchronize(CreditSync {
            target: CreditTarget::Shared,
            consumed: 1
        }),
        Err(CreditError::WrongSync)
    );
    assert_eq!(
        rx.synchronize(CreditSync {
            target: CreditTarget::Path(HopId::new(9)?),
            consumed: 1
        }),
        Err(CreditError::WrongSync)
    );
    assert_eq!(rx.grant(), initial);
    assert_eq!(rx.dequeue(), None);
    Ok(())
}
