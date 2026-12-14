// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public framing checks against USB 3.2 Rev. 1.1 Tables 6-2, 7-9 and 7-10.

use protocol_emulator::usb::superspeed::framing::{Gen1Framing, Gen1FramingError};
use protocol_emulator::usb::superspeed::{
    ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler, RunningDisparity, Symbol,
};

const FRAMINGS: [(Gen1Framing, ControlSymbol); 5] = [
    (Gen1Framing::HeaderPacketStart, ControlSymbol::K27_7),
    (Gen1Framing::DataPacketStart, ControlSymbol::K28_2),
    (Gen1Framing::DataPacketEnd, ControlSymbol::K29_7),
    (Gen1Framing::DataPacketAbort, ControlSymbol::K28_3),
    (Gen1Framing::LinkCommandStart, ControlSymbol::K30_7),
];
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

#[test]
fn all_five_framing_layouts_use_the_exact_gen1_controls() {
    for (framing, start) in FRAMINGS {
        let expected = [
            Symbol::Control(start),
            Symbol::Control(start),
            Symbol::Control(start),
            Symbol::Control(ControlSymbol::K23_7),
        ];
        assert_eq!(
            framing.symbols(),
            expected,
            "Gen 1 framing must use three specified K-symbols followed by EPF"
        );
        assert_eq!(
            Gen1Framing::decode(&expected),
            Ok(framing),
            "every canonical framing ordered set must be recognized"
        );
    }
}

#[test]
fn every_single_data_or_control_substitution_is_tolerated_in_each_position() {
    for (framing, _) in FRAMINGS {
        for position in 0..4 {
            for replacement in (u8::MIN..=u8::MAX)
                .map(Symbol::Data)
                .chain(CONTROLS.into_iter().map(Symbol::Control))
            {
                let mut received = framing.symbols();
                received[position] = replacement;
                assert_eq!(
                    Gen1Framing::decode(&received),
                    Ok(framing),
                    "{framing:?} must tolerate {replacement:?} at position {position}"
                );
            }
        }
    }
}

#[test]
fn two_or_more_nonframing_substitutions_reject_every_layout() {
    for (framing, _) in FRAMINGS {
        for positions in 0..16_u8 {
            if positions.count_ones() < 2 {
                continue;
            }
            let mut received = framing.symbols();
            for (index, symbol) in received.iter_mut().enumerate() {
                if positions & (1 << index) != 0 {
                    *symbol = Symbol::Data(0);
                }
            }
            assert_eq!(
                Gen1Framing::decode(&received),
                Err(Gen1FramingError::InvalidSymbols(received)),
                "{framing:?} with at least two nonframing symbols cannot be recognized"
            );
        }
    }
}

#[test]
fn framing_order_matters_even_when_the_same_four_symbols_are_present() {
    for (framing, _) in FRAMINGS {
        let mut received = framing.symbols();
        received.swap(0, 3);
        assert_eq!(
            Gen1Framing::decode(&received),
            Err(Gen1FramingError::InvalidSymbols(received)),
            "moving EPF to the front breaks two required positions"
        );
    }
}

#[test]
fn framing_requires_exactly_four_symbols_not_a_prefix_or_padded_input() {
    for length in 0..=12 {
        if length == 4 {
            continue;
        }
        assert_eq!(
            Gen1Framing::decode(&vec![Symbol::Data(0); length]),
            Err(Gen1FramingError::InvalidLength(length)),
            "framing recognition must reject a non-exact input length"
        );
    }
}

#[test]
fn framing_encoding_preserves_disparity_and_advances_but_never_reseeds_the_lfsr() {
    for disparity in [RunningDisparity::Negative, RunningDisparity::Positive] {
        let mut encoder = Encoder::new(disparity);
        let mut decoder = Decoder::new(disparity);
        let mut scrambler = Gen1Scrambler::new();
        let mut reference = Gen1Scrambler::new();
        for byte in [0x93, 0xf0, 0x08] {
            assert_eq!(
                scrambler.process(Symbol::Data(byte), Gen1Context::Normal),
                reference.process(Symbol::Data(byte), Gen1Context::Normal),
                "both LFSRs must start from the same non-initial state"
            );
        }
        for (framing, _) in FRAMINGS {
            let encoded = framing.encode(&mut encoder, &mut scrambler);
            for (word, symbol) in encoded.into_iter().zip(framing.symbols()) {
                assert_eq!(
                    decoder.decode(word),
                    Ok(symbol),
                    "K-symbols must bypass XOR and use the current running disparity"
                );
                reference.process(symbol, Gen1Context::Normal);
            }
            assert_eq!(
                decoder.running_disparity(),
                encoder.running_disparity(),
                "each framing boundary must preserve continuing disparity"
            );
            for probe in 0..16 {
                assert_eq!(
                    scrambler.process(Symbol::Data(probe), Gen1Context::Normal),
                    reference.process(Symbol::Data(probe), Gen1Context::Normal),
                    "all four K-symbols must advance the continuing LFSR without reseeding it"
                );
            }
        }
    }
}
