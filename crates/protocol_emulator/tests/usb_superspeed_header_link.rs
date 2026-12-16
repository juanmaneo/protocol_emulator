// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
use protocol_emulator::usb::superspeed::Symbol;
use protocol_emulator::usb::superspeed::header_link::{
    HeaderLinkError, HeaderReceiver, HeaderReception, HeaderTransmitter,
};
use protocol_emulator::usb::superspeed::link_commands::{
    Gen1HeaderCredit, Gen1HeaderSequenceNumber, Gen1LinkCommand,
};
use protocol_emulator::usb::superspeed::packet::{HeaderPacket, LinkControl};
use std::error::Error;
type TestResult = Result<(), Box<dyn Error>>;

fn ack(n: u8) -> Result<Gen1LinkCommand, Box<dyn Error>> {
    Ok(Gen1LinkCommand::Lgood(Gen1HeaderSequenceNumber::new(n)?))
}
fn packet(n: u8) -> Result<HeaderPacket, Box<dyn Error>> {
    Ok(HeaderPacket::new(
        [0x5a; 12],
        LinkControl::new(Gen1HeaderSequenceNumber::new(n)?, 0, false, false)?,
    ))
}
fn activate(tx: &mut HeaderTransmitter, rx: &mut HeaderReceiver) -> TestResult {
    for command in rx.enter_u0() {
        assert_eq!(tx.command(command)?, None);
    }
    Ok(())
}

#[test]
fn acknowledgements_and_credits_have_independent_lifecycles_and_wrap() -> TestResult {
    let mut tx = HeaderTransmitter::default();
    let mut rx = HeaderReceiver::new();
    assert_eq!(tx.transmit(packet(0)?), Err(HeaderLinkError::Blocked));
    activate(&mut tx, &mut rx)?;
    assert_eq!(tx.credits(), 4);
    assert_eq!(rx.dequeue(), None);
    for round in 0..6 {
        for index in 0..4 {
            let sequence = (round * 4 + index) & 7;
            let sent = tx.transmit(packet(0)?)?;
            assert_eq!(sent.control().sequence(), sequence);
            let response = rx.receive(&sent.symbols())?;
            assert_eq!(response, HeaderReception::Accepted(ack(sequence)?));
            tx.command(ack(sequence)?)?;
        }
        assert_eq!(tx.outstanding(), 0);
        assert_eq!(tx.credits(), 0, "LGOOD must not return receive credit");
        assert_eq!(tx.transmit(packet(0)?), Err(HeaderLinkError::Blocked));
        for index in 0..4 {
            let (received, credit) = rx.dequeue().ok_or("expected occupied RX buffer")?;
            assert_eq!(received.control().sequence(), (round * 4 + index) & 7);
            tx.command(credit.ok_or("U0 dequeue must return LCRD")?)?;
        }
    }
    assert_eq!(tx.replay_next()?, None);
    Ok(())
}

#[test]
fn bad_header_retry_has_no_extra_credit_charge_and_preserves_crc16() -> TestResult {
    let mut tx = HeaderTransmitter::new();
    let mut rx = HeaderReceiver::default();
    activate(&mut tx, &mut rx)?;
    let first = tx.transmit(packet(0)?)?;
    let second = tx.transmit(packet(0)?)?;
    let mut damaged = first.symbols();
    damaged[4] = Symbol::Data(0);
    assert_eq!(
        rx.receive(&damaged)?,
        HeaderReception::Retry(Gen1LinkCommand::Lbad)
    );
    assert_eq!(rx.receive(&second.symbols())?, HeaderReception::Ignored);
    assert_eq!(
        tx.command(Gen1LinkCommand::Lbad)?,
        Some(Gen1LinkCommand::Lrty)
    );
    assert_eq!(tx.transmit(packet(0)?), Err(HeaderLinkError::Blocked));
    rx.retry();
    for original in [first, second] {
        let replay = tx.replay_next()?.ok_or("expected replay")?;
        assert!(replay.control().delayed());
        assert_eq!(&replay.symbols()[4..18], &original.symbols()[4..18]);
        assert_eq!(
            rx.receive(&replay.symbols())?,
            HeaderReception::Accepted(ack(original.control().sequence())?)
        );
        tx.command(ack(original.control().sequence())?)?;
    }
    assert_eq!(tx.replay_next()?, None);
    assert_eq!(tx.credits(), 2);
    assert_eq!(tx.outstanding(), 0);
    assert_eq!(
        tx.command(Gen1LinkCommand::Lbad)?,
        Some(Gen1LinkCommand::Lrty)
    );
    assert_eq!(tx.replay_next()?, None);
    Ok(())
}

#[test]
fn recovery_advertisement_prunes_lost_ack_and_replays_using_fresh_credits() -> TestResult {
    let mut tx = HeaderTransmitter::new();
    let mut rx = HeaderReceiver::new();
    activate(&mut tx, &mut rx)?;
    let first = tx.transmit(packet(0)?)?;
    tx.transmit(packet(0)?)?;
    tx.transmit(packet(0)?)?;
    assert_eq!(
        rx.receive(&first.symbols())?,
        HeaderReception::Accepted(ack(0)?)
    );
    tx.require_recovery();
    assert_eq!(
        tx.transmit(packet(0)?),
        Err(HeaderLinkError::RecoveryRequired)
    );
    assert_eq!(tx.command(ack(0)?), Err(HeaderLinkError::RecoveryRequired));
    assert_eq!(tx.replay_next(), Err(HeaderLinkError::RecoveryRequired));
    tx.resume_u0();
    assert_eq!(tx.replay_next(), Err(HeaderLinkError::Blocked));
    let advertisement = rx.enter_u0();
    assert_eq!(
        advertisement.len(),
        4,
        "one occupied RX buffer survives Recovery"
    );
    tx.command(advertisement[0])?;
    assert_eq!(tx.outstanding(), 2);
    assert_eq!(tx.replay_next(), Err(HeaderLinkError::Blocked));
    for command in &advertisement[1..] {
        tx.command(*command)?;
    }
    for n in 1..=2 {
        let replay = tx.replay_next()?.ok_or("expected Recovery replay")?;
        assert_eq!(replay.control().sequence(), n);
        assert_eq!(
            rx.receive(&replay.symbols())?,
            HeaderReception::Accepted(ack(n)?)
        );
    }
    assert_eq!(tx.credits(), 1);
    assert_eq!(tx.replay_next()?, None);
    tx.command(ack(1)?)?;
    tx.command(ack(2)?)?;
    assert_eq!(tx.transmit(packet(0)?)?.control().sequence(), 3);
    Ok(())
}

#[test]
fn third_failed_attempt_requires_recovery_without_third_lbad() -> TestResult {
    let mut rx = HeaderReceiver::new();
    let mut damaged = packet(0)?.symbols();
    damaged[18] = Symbol::Data(0xff);
    for _ in 0..2 {
        assert_eq!(
            rx.receive(&damaged)?,
            HeaderReception::Retry(Gen1LinkCommand::Lbad)
        );
        rx.retry();
    }
    assert_eq!(
        rx.receive(&damaged),
        Err(HeaderLinkError::RepeatedCorruption)
    );
    assert_eq!(
        rx.receive(&packet(0)?.symbols()),
        Err(HeaderLinkError::RecoveryRequired)
    );
    assert_eq!(rx.enter_u0().len(), 5);
    assert_eq!(
        rx.receive(&packet(0)?.symbols())?,
        HeaderReception::Accepted(ack(0)?)
    );
    Ok(())
}

#[test]
fn receiver_sequence_full_buffers_and_framing_fail_closed() -> TestResult {
    let mut rx = HeaderReceiver::new();
    assert_eq!(
        rx.receive(&packet(1)?.symbols()),
        Err(HeaderLinkError::ReceiveOrder)
    );
    assert_eq!(rx.enter_u0().len(), 5);
    for n in 0..4 {
        rx.receive(&packet(n)?.symbols())?;
    }
    assert_eq!(rx.enter_u0(), vec![ack(3)?]);
    assert_eq!(
        rx.receive(&packet(4)?.symbols()),
        Err(HeaderLinkError::ReceiveOrder)
    );
    assert_eq!(rx.enter_u0(), vec![ack(3)?]);
    assert!(matches!(rx.receive(&[]), Err(HeaderLinkError::Packet(_))));
    Ok(())
}

#[test]
fn transmitter_rejects_invalid_ack_credit_order_and_overflow() -> TestResult {
    let mut tx = HeaderTransmitter::new();
    assert_eq!(
        tx.command(Gen1LinkCommand::Lrty),
        Err(HeaderLinkError::Command)
    );
    assert_eq!(
        tx.command(ack(0)?),
        Err(HeaderLinkError::Acknowledgement(0))
    );
    tx.resume_u0();
    tx.command(ack(7)?)?;
    assert_eq!(
        tx.command(ack(7)?),
        Err(HeaderLinkError::Acknowledgement(7))
    );
    tx.resume_u0();
    assert_eq!(
        tx.command(Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A)),
        Err(HeaderLinkError::CreditOrder),
        "credits cannot precede Header Sequence Number Advertisement"
    );
    tx.resume_u0();
    tx.command(ack(7)?)?;
    assert_eq!(
        tx.command(Gen1LinkCommand::Lcrd(Gen1HeaderCredit::B)),
        Err(HeaderLinkError::CreditOrder)
    );
    tx.resume_u0();
    activate(&mut tx, &mut HeaderReceiver::new())?;
    assert_eq!(
        tx.command(Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A)),
        Err(HeaderLinkError::CreditOverflow)
    );
    tx.resume_u0();
    activate(&mut tx, &mut HeaderReceiver::new())?;
    for _ in 0..4 {
        tx.transmit(packet(0)?)?;
    }
    tx.command(Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A))?;
    assert_eq!(tx.transmit(packet(0)?), Err(HeaderLinkError::Blocked));
    assert_eq!(
        tx.command(ack(1)?),
        Err(HeaderLinkError::Acknowledgement(1))
    );
    assert_eq!(tx.outstanding(), 4);
    Ok(())
}

#[test]
fn return_credit_while_waiting_retry_and_ack_during_recovery_replay() -> TestResult {
    let mut tx = HeaderTransmitter::new();
    let mut rx = HeaderReceiver::new();
    activate(&mut tx, &mut rx)?;
    let first = tx.transmit(packet(0)?)?;
    rx.receive(&first.symbols())?;
    let second = tx.transmit(packet(0)?)?;
    let mut damaged = second.symbols();
    damaged[4] = Symbol::Data(0);
    rx.receive(&damaged)?;
    let (_, command) = rx.dequeue().ok_or("first header must still be buffered")?;
    assert_eq!(command, Some(Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A)));
    tx.resume_u0();
    tx.command(ack(0)?)?;
    tx.command(Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A))?;
    tx.replay_next()?;
    tx.command(ack(1)?)?;
    assert_eq!(tx.replay_next()?, None);
    tx.resume_u0();
    tx.command(ack(1)?)?;
    assert_eq!(tx.outstanding(), 0);
    Ok(())
}

#[test]
fn recovery_dequeue_is_advertised_exactly_once_on_u0_entry() -> TestResult {
    let mut rx = HeaderReceiver::new();
    rx.receive(&packet(0)?.symbols())?;
    rx.require_recovery();
    assert_eq!(rx.dequeue(), Some((packet(0)?, None)));
    let advertisement = rx.enter_u0();
    assert_eq!(advertisement.len(), 5);
    assert_eq!(advertisement[0], ack(0)?);
    assert_eq!(advertisement[1], Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A));
    assert_eq!(rx.dequeue(), None);
    rx.receive(&packet(1)?.symbols())?;
    assert_eq!(
        rx.dequeue(),
        Some((packet(1)?, Some(Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A))))
    );
    Ok(())
}
