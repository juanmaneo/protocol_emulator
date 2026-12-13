// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks USB4 Gen 4 symbol conversion and RS-FEC through the public API.

use protocol_emulator::usb::superspeed::gen4::{
    Gen4Error, SymbolKind, binary_to_ternary, correct_rs_fec, encode_rs_fec, ternary_to_binary,
    verify_rs_fec,
};

#[test]
fn spec_binary_to_ternary_example_matches() {
    assert_eq!(
        binary_to_ternary(0b10101110110, SymbolKind::Data),
        Ok([2, 2, 0, 2, 1, 2, 1])
    );
}

#[test]
fn spec_ternary_to_binary_example_matches() {
    assert_eq!(
        ternary_to_binary([2, 1, 0, 2, 0, 1, 1], SymbolKind::Data),
        Ok(0b11010011101)
    );
}

#[test]
fn every_eleven_bit_data_symbol_round_trips() {
    for symbol in 0_u16..=0x07ff {
        let trits = binary_to_ternary(symbol, SymbolKind::Data).expect("symbol is eleven bits");
        assert_eq!(
            ternary_to_binary(trits, SymbolKind::Data),
            Ok(symbol),
            "binary symbol {symbol:03X}"
        );
    }
}

#[test]
fn control_marker_replaces_and_restores_the_reserved_ternary_prefix() {
    let symbol = 0x04c0;
    assert_eq!(
        binary_to_ternary(symbol, SymbolKind::Data),
        Ok([2, 1, 0, 0, 0, 0, 0])
    );
    let control_trits = binary_to_ternary(symbol, SymbolKind::Control)
        .expect("control marker maps reserved prefix");
    assert_eq!(control_trits, [1, 1, 1, 0, 0, 0, 0]);
    assert_eq!(
        ternary_to_binary(control_trits, SymbolKind::Control),
        Ok(symbol)
    );
}

#[test]
fn binary_symbol_rejects_values_over_eleven_bits() {
    assert_eq!(
        binary_to_ternary(0x0800, SymbolKind::Data),
        Err(Gen4Error::BinarySymbolOutOfRange(0x0800))
    );
}

#[test]
fn ternary_symbol_rejects_trits_above_two() {
    assert_eq!(
        ternary_to_binary([0, 0, 0, 0, 0, 0, 3], SymbolKind::Data),
        Err(Gen4Error::InvalidTrit { index: 6, value: 3 })
    );
}

#[test]
fn ternary_symbol_rejects_an_undefined_code() {
    assert_eq!(
        ternary_to_binary([0, 0, 0, 1, 1, 1, 1], SymbolKind::Data),
        Err(Gen4Error::UndefinedTernarySymbol)
    );
}

#[test]
fn rs_fec_encodes_zero_payload_as_zero_redundancy() {
    let block = encode_rs_fec(&[0; 480]).expect("zero symbols fit eleven bits");
    assert!(block.iter().all(|symbol| *symbol == 0));
    assert_eq!(verify_rs_fec(&block), Ok(()));
}

#[test]
fn rs_fec_matches_the_spec_single_final_symbol_example() {
    let mut payload = [0; 480];
    payload[479] = 1;
    let block = encode_rs_fec(&payload).expect("payload symbols fit eleven bits");
    assert_eq!(
        &block[480..],
        &[
            1984, 701, 1575, 1495, 996, 1879, 1362, 979, 1524, 640, 897, 645, 1812, 1605, 1096,
            1173, 173, 1891, 286, 1498, 457, 1788, 722, 1455,
        ]
    );
    assert_eq!(verify_rs_fec(&block), Ok(()));
}

#[test]
fn rs_fec_decoder_accepts_an_uncorrupted_block() {
    let original = encode_rs_fec(&[0; 480]).expect("zero symbols fit eleven bits");
    let mut received = original;
    assert_eq!(correct_rs_fec(&mut received), Ok(0));
    assert_eq!(received, original);
}

#[test]
fn rs_fec_decoder_corrects_one_symbol_error() {
    let original = encode_rs_fec(&[0; 480]).expect("zero symbols fit eleven bits");
    let mut received = original;
    received[503] ^= 0x0123;
    assert_eq!(correct_rs_fec(&mut received), Ok(1));
    assert_eq!(received, original);
}

#[test]
fn rs_fec_decoder_corrects_twelve_symbol_errors() {
    let original = encode_rs_fec(&[0; 480]).expect("zero symbols fit eleven bits");
    let positions = [0, 37, 111, 200, 333, 479, 480, 485, 490, 495, 500, 503];
    let mut received = original;
    for (index, position) in positions.into_iter().enumerate() {
        let error = u16::try_from((index + 1) * 7).expect("error magnitude fits");
        received[position] ^= error;
    }
    assert_eq!(correct_rs_fec(&mut received), Ok(12));
    assert_eq!(received, original);
}

#[test]
fn rs_fec_decoder_rejects_more_than_twelve_symbol_errors() {
    let original = encode_rs_fec(&[0; 480]).expect("zero symbols fit eleven bits");
    let mut received = original;
    for index in 0..13 {
        received[index * 17] ^= u16::try_from((index + 1) * 7).expect("error magnitude fits");
    }
    assert_eq!(
        correct_rs_fec(&mut received),
        Err(Gen4Error::RsUncorrectable)
    );
}

#[test]
fn rs_fec_decoder_rejects_symbols_over_eleven_bits() {
    let mut received = [0; 504];
    received[300] = 0x0800;
    assert_eq!(
        correct_rs_fec(&mut received),
        Err(Gen4Error::RsSymbolOutOfRange {
            index: 300,
            value: 0x0800,
        })
    );
}

#[test]
fn rs_fec_rejects_an_input_symbol_over_eleven_bits() {
    let mut payload = [0; 480];
    payload[12] = 0x0800;
    assert_eq!(
        encode_rs_fec(&payload),
        Err(Gen4Error::RsSymbolOutOfRange {
            index: 12,
            value: 0x0800,
        })
    );
}

#[test]
fn rs_fec_verifier_rejects_an_out_of_range_symbol() {
    let mut block = [0; 504];
    block[300] = 0x0800;
    assert_eq!(
        verify_rs_fec(&block),
        Err(Gen4Error::RsSymbolOutOfRange {
            index: 300,
            value: 0x0800,
        })
    );
}

#[test]
fn rs_fec_verifier_reports_the_first_bad_parity_symbol() {
    let mut block = encode_rs_fec(&[0; 480]).expect("zero symbols fit eleven bits");
    block[500] = 1;
    assert_eq!(
        verify_rs_fec(&block),
        Err(Gen4Error::RsParityMismatch {
            index: 20,
            received: 1,
            expected: 0,
        })
    );
}
