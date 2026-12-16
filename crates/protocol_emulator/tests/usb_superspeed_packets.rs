// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public wire tests; residuals are specified in USB 3.2 Rev 1.1 §7.2.1.
use protocol_emulator::usb::superspeed::framing::Gen1Framing;
use protocol_emulator::usb::superspeed::link_commands::Gen1HeaderSequenceNumber;
use protocol_emulator::usb::superspeed::packet::{
    DataPayload, HeaderPacket, LinkControl, PacketError,
};
use protocol_emulator::usb::superspeed::{ControlSymbol, Symbol};
use std::error::Error;
type TestResult = Result<(), Box<dyn Error>>;

fn header() -> Result<HeaderPacket, Box<dyn Error>> {
    Ok(HeaderPacket::new(
        *b"hello world!",
        LinkControl::new(Gen1HeaderSequenceNumber::new(7)?, 5, true, true)?,
    ))
}

// Polynomial long division over the transmitted bits, independent of the byte-wise encoder.
fn residual(symbols: &[Symbol], width: u32, polynomial: u64) -> u64 {
    let mut dividend = (1_u64 << width) - 1;
    for symbol in symbols {
        if let Symbol::Data(byte) = symbol {
            for bit in 0..8 {
                let incoming = u64::from((byte >> bit) & 1);
                let top = dividend >> (width - 1);
                dividend = (dividend << 1) & ((1 << width) - 1);
                if top ^ incoming != 0 {
                    dividend ^= polynomial;
                }
            }
        }
    }
    dividend
}

#[test]
fn header_crcs_have_specified_residuals_and_preserve_fields() -> TestResult {
    let original = header()?;
    let symbols = original.symbols();
    assert_eq!(symbols.len(), 20);
    assert_eq!(residual(&symbols[4..18], 16, 0x100b), 0xf6aa);
    assert_eq!(residual(&symbols[18..20], 5, 5), 12);
    assert_eq!(HeaderPacket::decode(&symbols)?, original);
    assert_eq!(original.information(), b"hello world!");
    assert_eq!(original.control().sequence(), 7);
    assert!(original.control().delayed());
    assert_eq!(original.control().raw() & 0x1c0, 5 << 6);
    assert_eq!(
        LinkControl::new(Gen1HeaderSequenceNumber::new(0)?, 8, false, false),
        Err(PacketError::HubDepth(8))
    );
    Ok(())
}

#[test]
fn every_header_data_bit_is_protected_and_framing_is_checked() -> TestResult {
    let symbols = header()?.symbols();
    for index in 4..20 {
        for bit in 0..8 {
            let mut corrupt = symbols.clone();
            if let Symbol::Data(byte) = corrupt[index] {
                corrupt[index] = Symbol::Data(byte ^ (1 << bit));
            }
            assert!(matches!(
                HeaderPacket::decode(&corrupt),
                Err(PacketError::HeaderCrc | PacketError::Link(_))
            ));
        }
        let mut control = symbols.clone();
        control[index] = Symbol::Control(ControlSymbol::K28_0);
        assert_eq!(
            HeaderPacket::decode(&control),
            Err(PacketError::ExpectedData(index))
        );
    }
    assert_eq!(HeaderPacket::decode(&[]), Err(PacketError::Length(0)));
    let mut framing = symbols;
    framing[..4].copy_from_slice(&Gen1Framing::DataPacketStart.symbols());
    assert_eq!(
        HeaderPacket::decode(&framing),
        Err(PacketError::UnexpectedFraming(Gen1Framing::DataPacketStart))
    );
    framing[..4].fill(Symbol::Data(0));
    assert!(matches!(
        HeaderPacket::decode(&framing),
        Err(PacketError::Framing(_))
    ));
    Ok(())
}

#[test]
fn payload_crc_matches_known_check_and_spec_residual_at_boundaries() -> TestResult {
    for size in [0, 1, 2, 9, 1023, 1024] {
        let data = vec![0xa5; size];
        let packet = DataPayload::new(&data)?;
        let symbols = packet.symbols();
        assert_eq!(
            residual(&symbols[4..symbols.len() - 4], 32, 0x04c1_1db7),
            0xc704_dd7b
        );
        assert_eq!(DataPayload::decode(&symbols)?.bytes(), data);
    }
    let check = DataPayload::new(b"123456789")?.symbols();
    assert_eq!(
        &check[13..17],
        &[
            Symbol::Data(0x26),
            Symbol::Data(0x39),
            Symbol::Data(0xf4),
            Symbol::Data(0xcb)
        ]
    );
    assert_eq!(DataPayload::new(&[0; 1025]), Err(PacketError::Length(1025)));
    Ok(())
}

#[test]
fn payload_rejects_corruption_nullification_and_unexpected_symbols() -> TestResult {
    let symbols = DataPayload::new(b"123456789")?.symbols();
    for index in 4..symbols.len() - 4 {
        let mut corrupt = symbols.clone();
        if let Symbol::Data(byte) = corrupt[index] {
            corrupt[index] = Symbol::Data(byte ^ 1);
        }
        assert_eq!(DataPayload::decode(&corrupt), Err(PacketError::PayloadCrc));
    }
    assert_eq!(DataPayload::decode(&[]), Err(PacketError::Length(0)));
    let mut short = Gen1Framing::DataPacketStart.symbols().to_vec();
    short.extend(Gen1Framing::DataPacketAbort.symbols());
    assert_eq!(DataPayload::decode(&short), Err(PacketError::Aborted));
    short[4..].copy_from_slice(&Gen1Framing::DataPacketEnd.symbols());
    assert_eq!(DataPayload::decode(&short), Err(PacketError::Length(8)));
    let mut bad = symbols.clone();
    bad[4] = Symbol::Control(ControlSymbol::K28_0);
    assert_eq!(DataPayload::decode(&bad), Err(PacketError::ExpectedData(4)));
    let end = bad.len() - 4;
    bad[end..].copy_from_slice(&Gen1Framing::LinkCommandStart.symbols());
    assert_eq!(
        DataPayload::decode(&bad),
        Err(PacketError::UnexpectedFraming(
            Gen1Framing::LinkCommandStart
        ))
    );
    bad[end..].fill(Symbol::Data(0));
    assert!(matches!(
        DataPayload::decode(&bad),
        Err(PacketError::Framing(_))
    ));
    bad = symbols;
    bad[..4].copy_from_slice(&Gen1Framing::HeaderPacketStart.symbols());
    assert_eq!(
        DataPayload::decode(&bad),
        Err(PacketError::UnexpectedFraming(
            Gen1Framing::HeaderPacketStart
        ))
    );
    Ok(())
}
