// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public host packet-boundary contracts, not wire-format compliance vectors.

use protocol_emulator::usb::usb4::packet::{
    PacketError, PacketReceiver, PayloadIntegrity, TunneledPacket,
};
use protocol_emulator::usb::usb4::{HopId, TunneledHeader, Usb4Error};
use std::error::Error;

fn header(length: u16) -> Result<TunneledHeader, Usb4Error> {
    TunneledHeader::new(2, HopId::new(8)?, length)
}

#[test]
fn all_lengths_round_trip_across_every_chunk_boundary() -> Result<(), Box<dyn Error>> {
    for length in 1..=256 {
        let expected = header(length)?;
        let payload: Vec<u8> = (0..length).map(|n| n.to_le_bytes()[0]).collect();
        let packet = TunneledPacket::new(expected, &payload)?;
        assert_eq!(packet.header(), expected, "header is preserved");
        assert_eq!(packet.payload(), payload, "only unpadded bytes are exposed");
        assert_eq!(expected.payload_length(), length, "zero encoding means 256");
        for split in 0..=payload.len() {
            let mut receiver = PacketReceiver::new();
            receiver.start(expected.raw())?;
            receiver.push(&payload[..split])?;
            receiver.push(&[])?;
            receiver.push(&payload[split..])?;
            assert_eq!(
                receiver.finish(PayloadIntegrity::Verified)?,
                packet,
                "chunk boundaries do not alter payload or header"
            );
            assert_eq!(
                receiver.finish(PayloadIntegrity::Verified),
                Err(PacketError::NoFrame),
                "a completed frame is delivered exactly once"
            );
        }
    }
    Ok(())
}

#[test]
fn complete_packet_rejects_empty_short_long_and_oversized_payloads() -> Result<(), Box<dyn Error>> {
    for length in [0, 1, 3, 257, 1024] {
        assert_eq!(
            TunneledPacket::new(header(2)?, &vec![0; length]),
            Err(PacketError::LengthMismatch {
                expected: 2,
                received: length
            }),
            "constructor never truncates or pads malformed input"
        );
    }
    Ok(())
}

#[test]
fn invalid_header_does_not_open_a_frame_and_single_bit_hec_is_corrected()
-> Result<(), Box<dyn Error>> {
    let mut receiver = PacketReceiver::default();
    let expected = header(2)?;
    let corrupt = expected.raw() ^ 3;
    assert_eq!(
        receiver.start(corrupt),
        Err(PacketError::Header(Usb4Error::UncorrectableHec {
            received: corrupt
        })),
        "header errors retain their typed cause"
    );
    assert_eq!(
        receiver.push(&[1]),
        Err(PacketError::NoFrame),
        "invalid start creates no state"
    );
    receiver.start(expected.raw() ^ 1)?;
    receiver.push(&[7, 8])?;
    assert_eq!(
        receiver.finish(PayloadIntegrity::Verified)?.header(),
        expected,
        "single-bit correction precedes payload handling"
    );
    Ok(())
}

#[test]
fn duplicate_start_preserves_original_frame() -> Result<(), Box<dyn Error>> {
    let mut receiver = PacketReceiver::new();
    receiver.start(header(2)?.raw())?;
    receiver.push(&[7])?;
    assert_eq!(
        receiver.start(header(1)?.raw()),
        Err(PacketError::FrameInProgress),
        "caller must explicitly abort instead of replacing a partial frame"
    );
    receiver.push(&[8])?;
    assert_eq!(
        receiver.finish(PayloadIntegrity::Verified)?.payload(),
        &[7, 8],
        "rejected start has no effect"
    );
    Ok(())
}

#[test]
fn short_overrun_failed_integrity_and_abort_each_discard_the_whole_frame()
-> Result<(), Box<dyn Error>> {
    let mut receiver = PacketReceiver::new();
    receiver.start(header(2)?.raw())?;
    receiver.push(&[1])?;
    assert_eq!(
        receiver.finish(PayloadIntegrity::Verified),
        Err(PacketError::LengthMismatch {
            expected: 2,
            received: 1
        }),
        "short end is not padded"
    );
    receiver.start(header(2)?.raw())?;
    receiver.push(&[1])?;
    assert_eq!(
        receiver.push(&[2, 3]),
        Err(PacketError::LengthMismatch {
            expected: 2,
            received: 3
        }),
        "overrun is not truncated"
    );
    assert_eq!(
        receiver.push(&[2]),
        Err(PacketError::NoFrame),
        "overrun loses framing until start"
    );
    assert_eq!(
        receiver.finish(PayloadIntegrity::Verified),
        Err(PacketError::NoFrame),
        "no overrun payload may escape"
    );
    receiver.start(header(2)?.raw())?;
    receiver.push(&[1, 2])?;
    assert_eq!(
        receiver.finish(PayloadIntegrity::Failed),
        Err(PacketError::IntegrityFailure),
        "length alone never establishes integrity"
    );
    assert_eq!(
        receiver.abort(),
        Err(PacketError::NoFrame),
        "failed finish consumes the frame"
    );
    receiver.start(header(2)?.raw())?;
    receiver.push(&[1])?;
    receiver.abort()?;
    assert_eq!(
        receiver.finish(PayloadIntegrity::Verified),
        Err(PacketError::NoFrame),
        "aborted bytes are never published"
    );
    receiver.start(header(1)?.raw())?;
    receiver.push(&[9])?;
    assert_eq!(
        receiver.finish(PayloadIntegrity::Verified)?.payload(),
        &[9],
        "a fresh start recovers from every prior failure"
    );
    Ok(())
}

#[test]
fn typed_packet_errors_retain_sources_and_actionable_messages() -> Result<(), Box<dyn Error>> {
    let source = Usb4Error::ControlHopId;
    let wrapped = PacketError::Header(source);
    assert_eq!(
        wrapped.source().and_then(|cause| cause.downcast_ref()),
        Some(&source),
        "header cause remains available without string matching"
    );
    for error in [
        wrapped,
        PacketError::NoFrame,
        PacketError::FrameInProgress,
        PacketError::IntegrityFailure,
        PacketError::LengthMismatch {
            expected: 2,
            received: 1,
        },
    ] {
        assert!(
            !error.to_string().is_empty(),
            "boundary diagnostic must be present"
        );
    }
    Ok(())
}
