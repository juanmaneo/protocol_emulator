// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public host transport tests; credits represent receiver packet slots, not USB4 wire messages.

use protocol_emulator::usb::usb4::packet::{
    PacketError, PacketReceiver, PayloadIntegrity, TunneledPacket,
};
use protocol_emulator::usb::usb4::transport::{TransportError, Usb4Transport};
use protocol_emulator::usb::usb4::{
    AdapterCapabilities, AdapterNumber, HopId, PathState, TunneledHeader, Usb4Error, Usb4Router,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
const fn a(n: u8) -> Result<AdapterNumber, Usb4Error> {
    AdapterNumber::new(n)
}
const fn h(n: u8) -> Result<HopId, Usb4Error> {
    HopId::new(n)
}
fn router() -> Result<Usb4Router, Usb4Error> {
    let mut router = Usb4Router::new();
    for n in 1..=3 {
        router.register_adapter(
            a(n)?,
            AdapterCapabilities::Lane {
                max_input: h(31)?,
                max_output: h(31)?,
            },
        )?;
    }
    router.install_path(a(1)?, h(8)?, a(2)?, h(9)?)?;
    router.install_path(a(1)?, h(10)?, a(3)?, h(11)?)?;
    Ok(router)
}
fn packet(hop: u8, payload: &[u8]) -> Result<TunneledPacket, Box<dyn Error>> {
    Ok(TunneledPacket::new(
        TunneledHeader::new(3, h(hop)?, u16::try_from(payload.len())?)?,
        payload,
    )?)
}
fn transport(capacity: usize, slots: usize) -> Result<Usb4Transport, Box<dyn Error>> {
    let mut transport = Usb4Transport::new(router()?, capacity)?;
    transport.configure_credits(a(1)?, h(8)?, slots)?;
    Ok(transport)
}

#[test]
fn end_to_end_frame_routing_preserves_every_payload_length() -> TestResult {
    let mut transport = transport(1, 1)?;
    for length in 1..=256_u16 {
        let payload: Vec<u8> = (0..length).map(|n| n.to_le_bytes()[0]).collect();
        let original = packet(8, &payload)?;
        let mut receiver = PacketReceiver::new();
        receiver.start(original.header().raw())?;
        for chunk in payload.chunks(7) {
            receiver.push(chunk)?;
        }
        let received = receiver.finish(PayloadIntegrity::Verified)?;
        transport.enqueue(a(1)?, &received)?;
        let sent = transport
            .dispatch(a(1)?, h(8)?)?
            .expect("admitted packet must dispatch");
        assert_eq!(sent.output_adapter, a(2)?, "configured output is used");
        assert_eq!(
            sent.packet.payload(),
            payload,
            "payload survives framing and routing unchanged"
        );
        assert_eq!(
            sent.packet.header(),
            TunneledHeader::new(3, h(9)?, length)?,
            "only HopID/HEC are rewritten"
        );
        assert_eq!(
            original.header().hop_id(),
            h(8)?,
            "borrowed source packet stays unchanged"
        );
        transport.return_credit(&sent.receipt)?;
    }
    Ok(())
}

#[test]
fn credits_backpressure_fifo_and_global_capacity_are_independent() -> TestResult {
    let mut transport = transport(3, 1)?;
    transport.configure_credits(a(1)?, h(10)?, 1)?;
    transport.enqueue(a(1)?, &packet(8, &[1])?)?;
    transport.enqueue(a(1)?, &packet(8, &[2])?)?;
    let first = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("first credit available");
    assert!(
        matches!(
            transport.dispatch(a(1)?, h(8)?),
            Err(TransportError::CreditsExhausted(_))
        ),
        "queued second packet must wait for peer release"
    );
    transport.enqueue(a(1)?, &packet(10, &[3])?)?;
    assert_eq!(
        transport.enqueue(a(1)?, &packet(10, &[4])?),
        Err(TransportError::Full),
        "outstanding and queued packets share the global bound"
    );
    let independent = transport
        .dispatch(a(1)?, h(10)?)?
        .expect("other path has independent credits");
    assert_eq!(
        independent.output_adapter,
        a(3)?,
        "separate path is independently routed"
    );
    transport.return_credit(&first.receipt)?;
    let second = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("peer release unblocks the FIFO");
    assert_eq!(
        second.packet.payload(),
        &[2],
        "blocked dispatch did not reorder or drop the head"
    );
    transport.return_credit(&second.receipt)?;
    transport.return_credit(&independent.receipt)?;
    assert!(
        transport.dispatch(a(1)?, h(8)?)?.is_none(),
        "empty queues do not consume credit"
    );
    assert!(
        transport.cancel_queued(a(1)?, h(8)?)?.is_empty(),
        "empty cancellation changes nothing"
    );
    Ok(())
}

#[test]
fn foreign_duplicate_and_stale_receipts_cannot_inflate_credits() -> TestResult {
    let mut first = transport(2, 1)?;
    let mut other = transport(1, 1)?;
    first.enqueue(a(1)?, &packet(8, &[1])?)?;
    let old = first.dispatch(a(1)?, h(8)?)?.expect("packet must dispatch");
    assert_eq!(
        other.return_credit(&old.receipt),
        Err(TransportError::UnknownReceipt),
        "same path in a different transport does not own this receipt"
    );
    first.return_credit(&old.receipt)?;
    assert_eq!(
        first.return_credit(&old.receipt),
        Err(TransportError::UnknownReceipt),
        "a returned receipt cannot be returned twice"
    );
    first.set_path_state(a(1)?, h(8)?, PathState::Disabled)?;
    first.release_path(a(1)?, h(8)?)?;
    first.install_path(a(1)?, h(8)?, a(3)?, h(12)?)?;
    first.configure_credits(a(1)?, h(8)?, 1)?;
    first.enqueue(a(1)?, &packet(8, &[2])?)?;
    first.enqueue(a(1)?, &packet(8, &[3])?)?;
    let current = first
        .dispatch(a(1)?, h(8)?)?
        .expect("reused path has a fresh contract");
    assert_eq!(
        first.return_credit(&old.receipt),
        Err(TransportError::UnknownReceipt),
        "path reuse must not revive an old receipt identity"
    );
    assert!(
        matches!(
            first.dispatch(a(1)?, h(8)?),
            Err(TransportError::CreditsExhausted(_))
        ),
        "stale return must not add a credit"
    );
    first.return_credit(&current.receipt)?;
    let final_packet = first
        .dispatch(a(1)?, h(8)?)?
        .expect("valid receipt releases exactly one slot");
    assert_eq!(
        final_packet.packet.header().hop_id(),
        h(12)?,
        "new allocation controls forwarding"
    );
    first.return_credit(&final_packet.receipt)?;
    Ok(())
}

#[test]
fn disable_drains_admitted_packets_and_release_waits_for_remote_ownership() -> TestResult {
    let mut transport = transport(2, 1)?;
    transport.enqueue(a(1)?, &packet(8, &[1])?)?;
    transport.enqueue(a(1)?, &packet(8, &[2])?)?;
    transport.set_path_state(a(1)?, h(8)?, PathState::Disabled)?;
    assert!(
        matches!(
            transport.enqueue(a(1)?, &packet(8, &[3])?),
            Err(TransportError::Routing(Usb4Error::InactivePath { .. }))
        ),
        "disable stops new admission"
    );
    assert_eq!(
        transport.release_path(a(1)?, h(8)?),
        Err(TransportError::Busy((a(1)?, h(8)?))),
        "queued packets prevent release"
    );
    let sent = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("disabled route drains admitted packets");
    let cancelled = transport.cancel_queued(a(1)?, h(8)?)?;
    assert_eq!(
        cancelled[0].payload(),
        &[2],
        "cancellation gives queued bytes back to caller"
    );
    assert_eq!(
        transport.release_path(a(1)?, h(8)?),
        Err(TransportError::Busy((a(1)?, h(8)?))),
        "cancelling local queues does not release peer ownership"
    );
    transport.return_credit(&sent.receipt)?;
    transport.release_path(a(1)?, h(8)?)?;
    assert!(
        matches!(
            transport.dispatch(a(1)?, h(8)?),
            Err(TransportError::NotConfigured(_))
        ),
        "release removes the credit contract"
    );
    Ok(())
}

#[test]
fn capacities_and_configuration_errors_leave_existing_contracts_intact() -> TestResult {
    for invalid in [0, 257, usize::MAX] {
        assert_eq!(
            Usb4Transport::new(router()?, invalid).expect_err("invalid global capacity"),
            TransportError::InvalidCapacity(invalid),
            "global capacity is bounded"
        );
    }
    let mut transport = transport(2, 1)?;
    for invalid in [0, 257] {
        assert_eq!(
            transport.configure_credits(a(1)?, h(8)?, invalid),
            Err(TransportError::InvalidCapacity(invalid)),
            "receiver slot counts are bounded"
        );
    }
    assert_eq!(
        transport.configure_credits(a(1)?, h(8)?, 2),
        Err(TransportError::AlreadyConfigured((a(1)?, h(8)?))),
        "contract cannot be overwritten"
    );
    assert_eq!(
        transport.configure_credits(a(1)?, h(0)?, 1),
        Err(TransportError::Routing(Usb4Error::ControlHopId)),
        "control hop has no tunneled slots"
    );
    assert!(
        matches!(
            transport.configure_credits(a(4)?, h(8)?, 1),
            Err(TransportError::Routing(Usb4Error::UnknownAdapter(_)))
        ),
        "unknown adapter is not configured"
    );
    transport.enqueue(a(1)?, &packet(8, &[1])?)?;
    transport.enqueue(a(1)?, &packet(8, &[2])?)?;
    let sent = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("original contract retained");
    assert!(
        matches!(
            transport.dispatch(a(1)?, h(8)?),
            Err(TransportError::CreditsExhausted(_))
        ),
        "rejected replacement must not add the requested second credit"
    );
    transport.return_credit(&sent.receipt)?;
    Ok(())
}

#[test]
fn unconfigured_and_invalid_routes_never_accept_payloads() -> TestResult {
    let mut transport = Usb4Transport::new(router()?, 256)?;
    assert_eq!(
        transport.enqueue(a(1)?, &packet(8, &[1])?),
        Err(TransportError::NotConfigured((a(1)?, h(8)?))),
        "route alone is not a credit contract"
    );
    assert_eq!(
        transport
            .dispatch(a(1)?, h(8)?)
            .expect_err("unconfigured dispatch"),
        TransportError::NotConfigured((a(1)?, h(8)?)),
        "dispatch checks configuration"
    );
    assert_eq!(
        transport.cancel_queued(a(1)?, h(8)?),
        Err(TransportError::NotConfigured((a(1)?, h(8)?))),
        "cancel checks configuration"
    );
    transport.configure_credits(a(1)?, h(8)?, 256)?;
    assert!(
        matches!(
            transport.install_path(a(1)?, h(8)?, a(2)?, h(13)?),
            Err(TransportError::Routing(
                Usb4Error::PathAlreadyConfigured { .. }
            ))
        ),
        "route is not replaced"
    );
    assert!(
        matches!(
            transport.release_path(a(1)?, h(8)?),
            Err(TransportError::Routing(Usb4Error::PathStillEnabled { .. }))
        ),
        "empty enabled route is retained"
    );
    assert!(
        matches!(
            transport.set_path_state(a(1)?, h(20)?, PathState::Disabled),
            Err(TransportError::Routing(Usb4Error::PathNotConfigured { .. }))
        ),
        "missing state change fails"
    );
    assert!(
        matches!(
            transport.release_path(a(1)?, h(20)?),
            Err(TransportError::Routing(Usb4Error::PathNotConfigured { .. }))
        ),
        "missing release fails"
    );
    transport.set_path_state(a(1)?, h(10)?, PathState::Disabled)?;
    transport.release_path(a(1)?, h(10)?)?;
    transport.set_path_state(a(1)?, h(8)?, PathState::Disabled)?;
    transport.set_path_state(a(1)?, h(8)?, PathState::Enabled)?;
    transport.enqueue(a(1)?, &packet(8, &[7])?)?;
    assert_eq!(
        transport.cancel_queued(a(1)?, h(8)?)?.len(),
        1,
        "re-enabled route retains its contract"
    );
    Ok(())
}

#[test]
fn multiple_slots_allow_out_of_order_returns_without_credit_inflation() -> TestResult {
    let mut transport = transport(3, 2)?;
    for byte in 1..=3 {
        transport.enqueue(a(1)?, &packet(8, &[byte])?)?;
    }
    let first = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("first receiver slot");
    let second = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("second receiver slot");
    assert!(
        matches!(
            transport.dispatch(a(1)?, h(8)?),
            Err(TransportError::CreditsExhausted(_))
        ),
        "both occupied receiver slots block further dispatch"
    );
    transport.return_credit(&second.receipt)?;
    let third = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("out-of-order release frees one slot");
    assert_eq!(
        third.packet.payload(),
        &[3],
        "queued order is independent of release order"
    );
    assert_eq!(
        transport.return_credit(&second.receipt),
        Err(TransportError::UnknownReceipt),
        "returning the second receipt again must not affect the third packet"
    );
    transport.enqueue(a(1)?, &packet(8, &[4])?)?;
    assert!(
        matches!(
            transport.dispatch(a(1)?, h(8)?),
            Err(TransportError::CreditsExhausted(_))
        ),
        "duplicate release did not create a third receiver slot"
    );
    transport.return_credit(&first.receipt)?;
    let fourth = transport
        .dispatch(a(1)?, h(8)?)?
        .expect("first receipt now frees a slot");
    transport.return_credit(&third.receipt)?;
    transport.return_credit(&fourth.receipt)?;
    transport.set_path_state(a(1)?, h(8)?, PathState::Disabled)?;
    transport.release_path(a(1)?, h(8)?)?;
    Ok(())
}

#[test]
fn transport_diagnostics_preserve_typed_causes() -> TestResult {
    let path = (a(1)?, h(8)?);
    let cause = Usb4Error::UnknownAdapter(a(1)?);
    let wrapped = TransportError::Routing(cause);
    assert_eq!(
        wrapped.source().and_then(|error| error.downcast_ref()),
        Some(&cause),
        "routing cause remains typed"
    );
    for error in [
        wrapped,
        TransportError::InvalidCapacity(0),
        TransportError::AlreadyConfigured(path),
        TransportError::NotConfigured(path),
        TransportError::Full,
        TransportError::CreditsExhausted(path),
        TransportError::UnknownReceipt,
        TransportError::Busy(path),
    ] {
        assert!(
            !error.to_string().is_empty(),
            "transport failure has a boundary diagnostic"
        );
    }
    assert!(
        !PacketError::NoFrame.to_string().is_empty(),
        "framing uses its own typed boundary"
    );
    Ok(())
}
