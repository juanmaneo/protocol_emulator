// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
use protocol_emulator::usb::usb4::host_frame::{FrameError, FramePdfs};
use protocol_emulator::usb::usb4::packet::TunneledPacket;
use protocol_emulator::usb::usb4::{HopId, TunneledHeader};
use std::error::Error;
type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn official_appendix_a7_frame_crc_and_packetization() -> TestResult {
    // USB4 v2.0 November 2025 Appendix A.7, all 553 data bytes, in DW order.
    let hex = "a6250703f3058249be34db0d21872f142f514b4856b89a818beb51a4a1bfbb731d5f497fdf77c23a7e9b55a3d8b3ae70faae922e77fd0b0e4504ef9526081eef4b0c5b099e6b5a1c3157f86b53086c941eab350f8b347055947cde7682d48d671c69b52b0d6c102ca709f0800d02911fc5f60e3edded4436782ca7b96a3f8a8d499f41838e82d130afbe24bbdc5319e4fea1229150a0b7af8ca743895bd0f4c7624410fb6fa4200484a3b78a374440fb8b8c7199a46de818aa394271a0c9a8c80231381d547c299e64ffda9ba4df64a46d4e38d0af04c6c1a0bf5f75e27f44c5affd3f5bf837b7448f58281762b8aba4757dfeb91016bc20ff9a79d5e72e5cd4b9f509eeab0ee2c4b0af837b73b0f2ca2b902d228ce1bd3d12b600ee842157c0ffe447688ff1001a7d698d9f91131f140fcc538e15048107dc12387b029dafc1a9d666245abd3ceb02ebffb8d32e0d487be239a5d0a8890e8023a6b4c247a19752157533aa7de731d941b6cab6abd9d1a3af7a8e6b9721b47f36e94d3f42bb0994b358197ed6893945dc069c22f707ee6b8aa6f9938bfab4c7518555b8157cd22c933b616174372c33d00fd0c983c3acb0cbf24a2a4f42d3af3e7f99f48962c944e4850798aaafeceaccd4b8cdd8ff4fc7cf1c99d907b118922bdab7effd2d547e7c1eeec6960ca84fcf97ef15231666649f9f01977309792ae86866f06977cf4d6f8a18b4c92df1dbfdef94aed6276fa3b204e7e216af6b288ae958a36f8a335d261a875193534c1c";
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(bytes.len(), 553);
    let format = FramePdfs::new(1, 2)?;
    let hop = HopId::new(8)?;
    let packets = format.segment(hop, &bytes)?;
    assert_eq!(packets.len(), 3);
    assert_eq!(&packets[2].payload()[41..], &[0x45, 0x3e, 0xb6, 0xba]);
    assert_eq!(format.decode(hop, &packets)?, bytes);
    Ok(())
}

#[test]
fn boundary_frames_keep_the_complete_crc_in_final_packet() -> TestResult {
    let format = FramePdfs::new(13, 14)?;
    let hop = HopId::new(127)?;
    for size in [1, 252, 253, 254, 255, 256, 257, 511, 512, 4095, 4096] {
        let bytes = vec![0x96; size];
        let packets = format.segment(hop, &bytes)?;
        assert!(packets.last().ok_or("missing EOF")?.payload().len() >= 4);
        assert_eq!(format.decode(hop, &packets)?, bytes);
        for packet in &packets {
            assert!(packet.payload().len() <= 256);
        }
    }
    let packets = format.segment(hop, &[0; 256])?;
    assert_eq!(
        packets[1].payload().len(),
        4,
        "CRC-only EOF must be allowed"
    );
    Ok(())
}

#[test]
fn invalid_input_and_corrupt_or_incomplete_frames_are_rejected() -> TestResult {
    for (start, end) in [(0, 1), (1, 0), (15, 1), (1, 15), (2, 2)] {
        assert_eq!(
            FramePdfs::new(start, end),
            Err(FrameError::Pdf { start, end })
        );
    }
    let format = FramePdfs::new(1, 2)?;
    let hop = HopId::new(8)?;
    assert_eq!(format.segment(hop, &[]), Err(FrameError::Length(0)));
    assert_eq!(
        format.segment(hop, &[0; 4097]),
        Err(FrameError::Length(4097))
    );
    assert!(matches!(
        format.segment(HopId::new(0)?, &[0; 1]),
        Err(FrameError::Header(_))
    ));
    assert!(matches!(
        format.segment(HopId::new(0)?, &[0; 253]),
        Err(FrameError::Header(_))
    ));
    assert_eq!(format.decode(hop, &[]), Err(FrameError::Empty));
    let packets = format.segment(hop, &[7; 513])?;
    assert_eq!(
        format.decode(HopId::new(9)?, &packets),
        Err(FrameError::PacketOrder(0))
    );
    let mut unordered = packets.clone();
    unordered.swap(0, 1);
    assert_eq!(
        format.decode(hop, &unordered),
        Err(FrameError::PacketOrder(0))
    );
    assert_eq!(
        format.decode(hop, &packets[..2]),
        Err(FrameError::PacketOrder(1))
    );
    let short = TunneledPacket::new(TunneledHeader::new(2, hop, 1)?, &[0])?;
    assert_eq!(format.decode(hop, &[short]), Err(FrameError::ShortCrc));
    let invalid_crc = TunneledPacket::new(TunneledHeader::new(2, hop, 5)?, &[1, 0, 0, 0, 0])?;
    assert_eq!(format.decode(hop, &[invalid_crc]), Err(FrameError::Crc));
    let empty = TunneledPacket::new(TunneledHeader::new(2, hop, 4)?, &[0; 4])?;
    assert_eq!(format.decode(hop, &[empty]), Err(FrameError::Length(0)));
    let first = TunneledPacket::new(TunneledHeader::new(1, hop, 256)?, &[0; 256])?;
    let middle = TunneledPacket::new(TunneledHeader::new(0, hop, 256)?, &[0; 256])?;
    let mut too_long = vec![first];
    too_long.extend(vec![middle; 16]);
    too_long.push(TunneledPacket::new(
        TunneledHeader::new(2, hop, 4)?,
        &[0; 4],
    )?);
    assert_eq!(format.decode(hop, &too_long), Err(FrameError::Length(4352)));
    Ok(())
}
