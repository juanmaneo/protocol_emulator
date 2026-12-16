// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
use protocol_emulator::usb::usb4::packet::TunneledPacket;
use protocol_emulator::usb::usb4::wire::{
    self, CreditGrantRecord, CreditSync, CreditTarget, WireError,
};
use protocol_emulator::usb::usb4::{HopId, TunneledHeader};
use std::error::Error;
type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn grants_match_official_header_vector_and_correct_every_single_bit() -> TestResult {
    let records = [
        CreditGrantRecord {
            target: CreditTarget::Path(HopId::new(8)?),
            credits: 255,
        },
        CreditGrantRecord {
            target: CreditTarget::Shared,
            credits: 2,
        },
    ];
    assert_eq!(
        CreditGrantRecord {
            target: CreditTarget::Path(HopId::new(0x13)?),
            credits: 0x14
        }
        .word(),
        0x0013_1404,
        "USB4 Appendix A.8 credit ECC vector"
    );
    let encoded = wire::encode_grants(&records)?;
    assert_eq!(encoded[0], 0x1001_08da, "USB4 Appendix A.1 example 3");
    assert_eq!(wire::decode_grants(&encoded)?, records.map(Ok));
    for bit in 0..32 {
        let mut corrupted = encoded.clone();
        corrupted[0] ^= 1 << bit;
        assert_eq!(wire::decode_grants(&corrupted)?, records.map(Ok));
        for record in records {
            assert_eq!(
                CreditGrantRecord::decode(record.word() ^ (1 << bit))?,
                record
            );
        }
    }
    Ok(())
}

#[test]
fn corrupt_record_is_reported_without_discarding_the_following_record() -> TestResult {
    let record = CreditGrantRecord {
        target: CreditTarget::Shared,
        credits: 9,
    };
    let mut encoded = wire::encode_grants(&[record, record])?;
    encoded[1] ^= 3;
    let decoded = wire::decode_grants(&encoded)?;
    assert!(matches!(decoded[0], Err(WireError::Ecc(_))));
    assert_eq!(decoded[1], Ok(record));
    encoded[0] ^= 3;
    assert!(matches!(
        wire::decode_grants(&encoded),
        Err(WireError::Header(_))
    ));
    Ok(())
}

#[test]
fn grant_lengths_and_non_grant_kinds_are_validated() -> TestResult {
    let record = CreditGrantRecord {
        target: CreditTarget::Shared,
        credits: 0,
    };
    assert_eq!(wire::encode_grants(&[]), Err(WireError::Length(0)));
    assert_eq!(
        wire::encode_grants(&[record; 65]),
        Err(WireError::Length(65))
    );
    let full = wire::encode_grants(&[record; 64])?;
    assert_eq!((full[0] >> 8) & 255, 0);
    assert_eq!(wire::decode_grants(&full)?, vec![Ok(record); 64]);
    assert_eq!(wire::decode_grants(&[]), Err(WireError::Length(0)));
    assert_eq!(wire::decode_grants(&full[..64]), Err(WireError::Length(64)));
    let wrong = CreditSync {
        target: CreditTarget::Shared,
        consumed: 0,
    }
    .dwords();
    assert!(matches!(
        wire::decode_grants(&wrong),
        Err(WireError::Kind(_))
    ));
    // Valid HEC but grant Length=1 is forbidden: records are always full DWs.
    let invalid_length = [TunneledHeader::new(1, HopId::new(1)?, 1)?.raw(), 0];
    assert_eq!(
        wire::decode_grants(&invalid_length),
        Err(WireError::Length(2))
    );
    Ok(())
}

#[test]
fn sync_formats_check_both_ecc_and_hec_and_ignore_reserved_bits() -> TestResult {
    for target in [
        CreditTarget::Shared,
        CreditTarget::Path(HopId::new(0)?),
        CreditTarget::Path(HopId::new(127)?),
    ] {
        let sync = CreditSync {
            target,
            consumed: 255,
        };
        let encoded = sync.dwords();
        assert_eq!(CreditSync::decode(&encoded)?, sync);
        for word in 0..2 {
            for bit in 0..32 {
                let mut damaged = encoded;
                damaged[word] ^= 1 << bit;
                assert_eq!(CreditSync::decode(&damaged)?, sync);
            }
            let mut damaged = encoded;
            damaged[word] ^= 3;
            assert!(CreditSync::decode(&damaged).is_err());
        }
    }
    assert_eq!(CreditSync::decode(&[]), Err(WireError::Length(0)));
    let wrong = wire::encode_grants(&[CreditGrantRecord {
        target: CreditTarget::Shared,
        credits: 0,
    }])?;
    assert!(matches!(
        CreditSync::decode(&wrong),
        Err(WireError::Kind(_))
    ));
    // ECC is the HEC polynomial without its 0x55 xor-out.
    assert_eq!(
        CreditGrantRecord::decode(0x807f_0000 | ecc(0x807f_0000))?,
        CreditGrantRecord {
            target: CreditTarget::Shared,
            credits: 0
        }
    );
    let reserved = 0x07ff_ffff & !255;
    let sync = CreditSync {
        target: CreditTarget::Shared,
        consumed: 255,
    }
    .dwords();
    assert_eq!(
        CreditSync::decode(&[sync[0], reserved | ecc(reserved)])?.consumed,
        255
    );
    Ok(())
}

// Independent bit-polynomial evaluator, also used to construct reserved-field fixtures.
fn ecc(fields: u32) -> u32 {
    let mut remainder = 0_u32;
    for bit in (8..32).rev() {
        let feedback = (remainder >> 7) ^ ((fields >> bit) & 1);
        remainder = (remainder << 1) & 255;
        if feedback != 0 {
            remainder ^= 7;
        }
    }
    remainder
}

#[test]
fn tunneled_padding_is_removed_not_validated_and_payload_is_not_fake_crc_checked() -> TestResult {
    for length in [1_u16, 2, 3, 4, 255, 256] {
        let bytes = vec![0xa5; usize::from(length)];
        let packet = TunneledPacket::new(TunneledHeader::new(4, HopId::new(12)?, length)?, &bytes)?;
        let encoded = wire::encode_tunneled(&packet);
        assert_eq!(encoded.len(), 1 + usize::from(length).div_ceil(4));
        assert_eq!(wire::decode_tunneled(&encoded)?, packet);
        let mut padded = encoded.clone();
        if length % 4 != 0 {
            let last = padded.last_mut().ok_or("packet missing payload")?;
            *last |= (1 << (8 * (4 - length % 4))) - 1;
        }
        assert_eq!(wire::decode_tunneled(&padded)?, packet);
        let mut damaged_payload = encoded;
        damaged_payload[1] ^= 1 << 31;
        assert_ne!(
            wire::decode_tunneled(&damaged_payload)?.payload(),
            bytes,
            "generic transport has no payload-wide checksum"
        );
    }
    let control_fields = 0x0000_0400;
    assert!(matches!(
        wire::decode_tunneled(&[control_fields | ecc(control_fields) ^ 0x55, 0]),
        Err(WireError::Header(_))
    ));
    let sync = CreditSync {
        target: CreditTarget::Path(HopId::new(8)?),
        consumed: 1,
    }
    .dwords();
    assert!(matches!(
        wire::decode_tunneled(&sync),
        Err(WireError::Header(_))
    ));
    Ok(())
}
