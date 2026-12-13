// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the public USB 3.2 Gen 1 8b/10b symbol codec.

use protocol_emulator::usb::superspeed::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, RunningDisparity, Symbol,
};

const DISPARITIES: [RunningDisparity; 2] = [RunningDisparity::Negative, RunningDisparity::Positive];

#[test]
fn every_data_byte_round_trips_from_both_running_disparities() {
    for starting_disparity in DISPARITIES {
        let mut encoder = Encoder::new(starting_disparity);
        let mut decoder = Decoder::new(starting_disparity);
        for byte in u8::MIN..=u8::MAX {
            let symbol = Symbol::Data(byte);
            let codeword = encoder.encode(symbol);
            assert_eq!(decoder.decode(codeword), Ok(symbol), "byte {byte:02X}");
            assert_eq!(
                decoder.running_disparity(),
                encoder.running_disparity(),
                "byte {byte:02X}"
            );
        }
    }
}

#[test]
fn every_defined_control_symbol_round_trips_from_both_running_disparities() {
    const CONTROLS: [ControlSymbol; 12] = [
        ControlSymbol::K28_0,
        ControlSymbol::K28_1,
        ControlSymbol::K28_2,
        ControlSymbol::K28_3,
        ControlSymbol::K28_4,
        ControlSymbol::K28_5,
        ControlSymbol::K28_6,
        ControlSymbol::K28_7,
        ControlSymbol::K23_7,
        ControlSymbol::K27_7,
        ControlSymbol::K29_7,
        ControlSymbol::K30_7,
    ];
    for starting_disparity in DISPARITIES {
        let mut encoder = Encoder::new(starting_disparity);
        let mut decoder = Decoder::new(starting_disparity);
        for control in CONTROLS {
            let symbol = Symbol::Control(control);
            let codeword = encoder.encode(symbol);
            assert_eq!(decoder.decode(codeword), Ok(symbol), "{control:?}");
            assert_eq!(
                decoder.running_disparity(),
                encoder.running_disparity(),
                "{control:?}"
            );
        }
    }
}

#[test]
fn standard_data_and_comma_codewords_match_the_usb_table() {
    let mut negative_encoder = Encoder::new(RunningDisparity::Negative);
    assert_eq!(
        negative_encoder.encode(Symbol::Data(0x00)).get(),
        0b1001110100
    );
    let mut comma_encoder = Encoder::new(RunningDisparity::Negative);
    assert_eq!(
        comma_encoder
            .encode(Symbol::Control(ControlSymbol::K28_5))
            .get(),
        0b0011111010
    );
}

#[test]
fn ten_bit_word_returns_bits_in_transmission_order() {
    let word = CodeWord10::new(0b1001110100).expect("word fits ten bits");
    assert_eq!(
        word.bits(),
        [
            true, false, false, true, true, true, false, true, false, false
        ]
    );
}

#[test]
fn codeword_constructor_rejects_values_wider_than_ten_bits() {
    assert_eq!(
        CodeWord10::new(0x0400),
        Err(CodecError::CodeWordOutOfRange(0x0400))
    );
}

#[test]
fn decoder_rejects_an_undefined_codeword() {
    let codeword = CodeWord10::new(0).expect("zero fits ten bits");
    let mut decoder = Decoder::new(RunningDisparity::Negative);
    assert_eq!(
        decoder.decode(codeword),
        Err(CodecError::InvalidCodeWord(0))
    );
}

#[test]
fn decoder_reports_a_codeword_from_the_wrong_disparity_column() {
    let mut encoder = Encoder::new(RunningDisparity::Negative);
    let codeword = encoder.encode(Symbol::Control(ControlSymbol::K28_5));
    let mut decoder = Decoder::new(RunningDisparity::Positive);
    assert_eq!(
        decoder.decode(codeword),
        Err(CodecError::RunningDisparityMismatch {
            codeword: codeword.get(),
            expected: RunningDisparity::Positive,
        })
    );
}
