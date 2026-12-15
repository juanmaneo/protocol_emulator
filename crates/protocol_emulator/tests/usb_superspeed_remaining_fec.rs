// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-API regressions for a partial-root, beyond-radius RS-FEC candidate.

#![cfg(test)]

use protocol_emulator::usb::superspeed::gen4::{
    Gen4Error, Gen4TernarySymbol, SymbolKind, binary_to_ternary, correct_rs_fec,
    decode_gen4_data_block, encode_rs_fec, verify_rs_fec,
};

fn codeword() -> [u16; 504] {
    let payload = std::array::from_fn(|index| {
        u16::try_from((index * 37 + 0x155) & 0x07ff).expect("masked payload fits eleven bits")
    });
    encode_rs_fec(&payload).expect("payload must encode")
}

fn corrupt(block: &mut [u16; 504], count: usize) {
    for index in 0..count {
        block[index * 37] ^= u16::try_from((index + 1) * 14 + 1).expect("small error magnitude");
    }
}

#[test]
fn partial_locator_correction_is_rejected_without_committing_any_symbol() {
    let original = codeword();
    let mut damaged = original;
    corrupt(&mut damaged, 13);
    let received = damaged;

    // Independent GF(2^11) calculation gives a degree-12 locator with only the root at
    // position 24. Solving that one location gives magnitude 119, not a valid codeword.
    let mut tentative = damaged;
    tentative[24] ^= 119;
    assert!(
        matches!(
            verify_rs_fec(&tentative),
            Err(Gen4Error::RsParityMismatch { .. })
        ),
        "the plausible single-root correction must still have invalid parity"
    );
    assert_eq!(
        correct_rs_fec(&mut damaged),
        Err(Gen4Error::RsUncorrectable),
        "a partial locator must not authorize committing an invalid candidate"
    );
    assert_eq!(
        damaged, received,
        "failure must not commit even the tentative correction at undamaged position 24"
    );
}

#[test]
fn the_same_error_family_is_correctable_at_the_twelve_symbol_boundary() {
    let original = codeword();
    let mut damaged = original;
    corrupt(&mut damaged, 12);
    assert_eq!(
        correct_rs_fec(&mut damaged),
        Ok(12),
        "all twelve errors in the neighboring within-radius vector must be corrected"
    );
    assert_eq!(
        damaged, original,
        "correction must recover the complete codeword"
    );
    assert_eq!(
        verify_rs_fec(&damaged),
        Ok(()),
        "recovered parity must verify"
    );
}

#[test]
fn ternary_decode_propagates_partial_locator_rejection() {
    let mut damaged = codeword();
    corrupt(&mut damaged, 13);
    let encoded = damaged.map(|value| {
        let trits = binary_to_ternary(value, SymbolKind::Data).expect("damaged symbol fits");
        Gen4TernarySymbol::new(trits, SymbolKind::Data).expect("trits represent a valid symbol")
    });
    let received = encoded;
    assert_eq!(
        decode_gen4_data_block(&encoded),
        Err(Gen4Error::RsUncorrectable),
        "valid ternary symbols must not hide uncorrectable RS-FEC damage"
    );
    assert_eq!(
        encoded, received,
        "decoding must preserve the received symbols"
    );
}
