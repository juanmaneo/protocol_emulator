// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the public USB 3.2 Gen 1 8b/10b symbol codec.

use protocol_emulator::usb::superspeed::gen2::{ControlBlockMode, Gen2Error, Scrambler23};
use protocol_emulator::usb::superspeed::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler,
    RunningDisparity, Symbol,
};

const DISPARITIES: [RunningDisparity; 2] = [RunningDisparity::Negative, RunningDisparity::Positive];

#[test]
fn gen1_scrambler_matches_the_spec_seed_sequence() {
    let mut scrambler = Gen1Scrambler::default();
    assert_eq!(
        scrambler.process(Symbol::Data(0x00), Gen1Context::Normal),
        Symbol::Data(0xFF)
    );
    assert_eq!(
        scrambler.process(Symbol::Data(0x00), Gen1Context::Normal),
        Symbol::Data(0x17)
    );
}

#[test]
fn gen1_scrambler_is_symmetric_for_scrambling_and_descrambling() {
    let source = [0x00, 0x53, 0xFF, 0x81];
    let mut transmitter = Gen1Scrambler::new();
    let scrambled: Vec<Symbol> = source
        .into_iter()
        .map(|byte| transmitter.process(Symbol::Data(byte), Gen1Context::Normal))
        .collect();
    let mut receiver = Gen1Scrambler::new();
    let descrambled: Vec<Symbol> = scrambled
        .into_iter()
        .map(|symbol| receiver.process(symbol, Gen1Context::Normal))
        .collect();
    assert_eq!(
        descrambled,
        source.map(Symbol::Data),
        "the receiver must recover each transmitted data byte"
    );
}

#[test]
fn gen1_com_resets_and_skp_does_not_advance_the_scrambler() {
    let mut scrambler = Gen1Scrambler::new();
    scrambler.process(Symbol::Data(0x00), Gen1Context::Normal);
    assert_eq!(
        scrambler.process(Symbol::Control(ControlSymbol::K28_5), Gen1Context::Normal),
        Symbol::Control(ControlSymbol::K28_5)
    );
    assert_eq!(
        scrambler.process(Symbol::Data(0x00), Gen1Context::Normal),
        Symbol::Data(0xFF),
        "COM resets the Gen 1 scrambler seed"
    );
    let mut skipped = Gen1Scrambler::new();
    assert_eq!(
        skipped.process(Symbol::Control(ControlSymbol::K28_1), Gen1Context::Normal),
        Symbol::Control(ControlSymbol::K28_1)
    );
    assert_eq!(
        skipped.process(Symbol::Data(0x00), Gen1Context::Normal),
        Symbol::Data(0xFF),
        "SKP leaves the Gen 1 scrambler state unchanged"
    );
}

#[test]
fn gen1_training_bypasses_data_but_advances_and_control_advances() {
    let mut training = Gen1Scrambler::new();
    assert_eq!(
        training.process(Symbol::Data(0x12), Gen1Context::Training),
        Symbol::Data(0x12)
    );
    assert_eq!(
        training.process(Symbol::Data(0x00), Gen1Context::Normal),
        Symbol::Data(0x17)
    );
    let mut control = Gen1Scrambler::new();
    assert_eq!(
        control.process(Symbol::Control(ControlSymbol::K28_0), Gen1Context::Normal),
        Symbol::Control(ControlSymbol::K28_0)
    );
    assert_eq!(
        control.process(Symbol::Data(0x00), Gen1Context::Normal),
        Symbol::Data(0x17)
    );
}

#[test]
fn gen2_scrambler_matches_the_spec_seed_sequence_lsb_first() {
    let mut scrambler = Scrambler23::usb3_gen2();
    assert_eq!(scrambler.process_byte_lsb_first(0), 0x6C);
    assert_eq!(scrambler.process_byte_lsb_first(0), 0xBD);
    assert_eq!(scrambler.process_byte_lsb_first(0), 0x94);
    assert_eq!(scrambler.process_byte_lsb_first(0), 0x98);
}

#[test]
fn gen2_data_block_has_the_data_header_and_round_trips_payload() {
    let payload = std::array::from_fn(|index| {
        u8::try_from(index * 13).expect("payload byte remains in range")
    });
    let mut transmitter = Scrambler23::usb3_gen2();
    let block = transmitter.encode_data_block(payload);
    assert_eq!(&block[..4], &[true, true, false, false]);
    let mut receiver = Scrambler23::usb3_gen2();
    assert_eq!(receiver.decode_data_block(&block), Ok(payload));
    assert_eq!(receiver.state(), transmitter.state());
}

#[test]
fn gen2_scrambler_accepts_the_documented_usb4_seeds() {
    assert_eq!(
        Scrambler23::new(0x1F_EEDD)
            .expect("23-bit USB4 seed")
            .state(),
        0x1F_EEDD
    );
    assert_eq!(
        Scrambler23::new(0x06_07BB)
            .expect("23-bit lane seed")
            .state(),
        0x06_07BB
    );
}

#[test]
fn gen2_scrambler_rejects_zero_or_oversized_seeds() {
    assert_eq!(Scrambler23::new(0), Err(Gen2Error::InvalidSeed(0)));
    assert_eq!(
        Scrambler23::new(0x80_0000),
        Err(Gen2Error::InvalidSeed(0x80_0000))
    );
}

#[test]
fn gen2_data_block_decoder_rejects_a_control_header() {
    let mut block = [false; 132];
    block[..4].copy_from_slice(&[false, false, true, true]);
    let mut receiver = Scrambler23::usb3_gen2();
    assert_eq!(
        receiver.decode_data_block(&block),
        Err(Gen2Error::InvalidDataHeader(0b1100))
    );
    assert_eq!(receiver.state(), Scrambler23::usb3_gen2().state());
}

#[test]
fn gen2_training_control_block_bypasses_and_advances_specified_symbols() {
    let payload = [0; 16];
    let mut transmitter = Scrambler23::usb3_gen2();
    let block =
        transmitter.encode_control_block(payload, ControlBlockMode::Training { dc_balance: true });
    assert_eq!(&block[..4], &[false, false, true, true]);
    assert!(block[4..12].iter().all(|bit| !bit));
    assert!(block[12..20].iter().any(|bit| *bit));
    assert!(block[4 + 14 * 8..].iter().all(|bit| !bit));

    let mut receiver = Scrambler23::usb3_gen2();
    assert_eq!(
        receiver.decode_control_block(&block, ControlBlockMode::Training { dc_balance: true }),
        Ok(payload)
    );
    assert_eq!(receiver.state(), transmitter.state());
}

#[test]
fn gen2_training_control_block_scrambles_final_symbols_without_dc_balance() {
    let payload = [0; 16];
    let mut transmitter = Scrambler23::usb3_gen2();
    let block =
        transmitter.encode_control_block(payload, ControlBlockMode::Training { dc_balance: false });
    assert!(block[4 + 14 * 8..].iter().any(|bit| *bit));
    let mut receiver = Scrambler23::usb3_gen2();
    assert_eq!(
        receiver.decode_control_block(&block, ControlBlockMode::Training { dc_balance: false }),
        Ok(payload)
    );
    assert_eq!(receiver.state(), transmitter.state());
}

#[test]
fn gen2_sds_control_block_bypasses_symbols_and_advances_scrambler() {
    let payload: [u8; 16] =
        std::array::from_fn(|index| u8::try_from(index * 11).expect("SDS payload bytes fit"));
    let mut transmitter = Scrambler23::usb3_gen2();
    let block = transmitter.encode_control_block(payload, ControlBlockMode::Sds);
    let expected_bits: [bool; 128] =
        std::array::from_fn(|index| payload[index / 8] & (1 << (index % 8)) != 0);
    assert_eq!(&block[4..], &expected_bits);

    let mut receiver = Scrambler23::usb3_gen2();
    assert_eq!(
        receiver.decode_control_block(&block, ControlBlockMode::Sds),
        Ok(payload)
    );
    assert_eq!(receiver.state(), transmitter.state());
}

#[test]
fn gen2_sync_control_block_bypasses_payload_and_resets_scrambler() {
    let payload = [0xa5; 16];
    let mut transmitter = Scrambler23::usb3_gen2();
    transmitter.process_byte_lsb_first(0);
    let block = transmitter.encode_control_block(payload, ControlBlockMode::Sync);
    assert_eq!(transmitter.state(), Scrambler23::usb3_gen2().state());

    let mut receiver = Scrambler23::new(0x0012_3456).expect("nonzero 23-bit seed");
    assert_eq!(
        receiver.decode_control_block(&block, ControlBlockMode::Sync),
        Ok(payload)
    );
    assert_eq!(receiver.state(), Scrambler23::usb3_gen2().state());
}

#[test]
fn gen2_skp_control_block_has_192_payload_bits_without_advancing_scrambler() {
    let payload: [u8; 24] =
        std::array::from_fn(|index| u8::try_from(index * 9).expect("SKP payload bytes fit"));
    let scrambler = Scrambler23::usb3_gen2();
    let block = scrambler.encode_skp_control_block(payload);
    assert_eq!(&block[..4], &[false, false, true, true]);
    assert_eq!(scrambler.decode_skp_control_block(&block), Ok(payload));
    assert_eq!(scrambler.state(), Scrambler23::usb3_gen2().state());
}

#[test]
fn gen2_control_block_decoders_reject_wrong_headers_without_advancing() {
    let invalid_control = [false; 132];
    let invalid_skp = [false; 196];
    let mut receiver = Scrambler23::usb3_gen2();
    assert_eq!(
        receiver.decode_control_block(&invalid_control, ControlBlockMode::Sds),
        Err(Gen2Error::InvalidControlHeader(0))
    );
    assert_eq!(
        receiver.decode_skp_control_block(&invalid_skp),
        Err(Gen2Error::InvalidControlHeader(0))
    );
    assert_eq!(receiver.state(), Scrambler23::usb3_gen2().state());
}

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
