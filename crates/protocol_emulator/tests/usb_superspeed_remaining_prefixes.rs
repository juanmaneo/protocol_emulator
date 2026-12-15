// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Exhaustive next-symbol checks for the surviving-layout invariant.

use protocol_emulator::usb::superspeed::ordered_sets::{
    Gen1OrderedSet, Gen1TrainingEvent, Gen1TrainingReceiver, LinkConfiguration, OrderedSetError,
};
use protocol_emulator::usb::superspeed::{ControlSymbol, Encoder, RunningDisparity, Symbol};

#[test]
fn every_next_symbol_after_a_valid_prefix_has_a_layout_or_an_exact_symbol_error() {
    let layouts = [
        Gen1OrderedSet::Skp,
        Gen1OrderedSet::Ts1(LinkConfiguration::from_bits(0)),
        Gen1OrderedSet::Ts2(LinkConfiguration::from_bits(0)),
        Gen1OrderedSet::Tseq,
    ];
    let controls = [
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
    for layout in layouts {
        let symbols = layout.symbols();
        for prefix_len in 1..symbols.len() {
            for next in (u8::MIN..=u8::MAX)
                .map(Symbol::Data)
                .chain(controls.map(Symbol::Control))
            {
                let mut candidate = symbols[..prefix_len].to_vec();
                candidate.push(next);
                let expected_length = layouts
                    .iter()
                    .filter(|possible| {
                        let template = possible.symbols();
                        candidate.len() <= template.len()
                            && candidate.iter().zip(template).enumerate().all(
                                |(index, (&received, required))| {
                                    received == required
                                        || (matches!(
                                            possible,
                                            Gen1OrderedSet::Ts1(_) | Gen1OrderedSet::Ts2(_)
                                        ) && matches!(index, 4 | 5)
                                            && matches!(received, Symbol::Data(_)))
                                },
                            )
                    })
                    .map(|possible| possible.symbol_count())
                    .min();
                let mut encoder = Encoder::new(RunningDisparity::Negative);
                let mut receiver = Gen1TrainingReceiver::new(RunningDisparity::Negative);
                for &prefix_symbol in &symbols[..prefix_len] {
                    assert_eq!(
                        receiver.receive(encoder.encode(prefix_symbol)),
                        Ok(Gen1TrainingEvent::Pending),
                        "a proper {layout:?} prefix must remain incomplete"
                    );
                }
                let result = receiver.receive(encoder.encode(next));
                match expected_length {
                    None => assert_eq!(
                        result,
                        Err(OrderedSetError::InvalidSymbol {
                            index: prefix_len,
                            symbol: next,
                        }),
                        "no surviving layout after {layout:?}[..{prefix_len}] and {next:?}"
                    ),
                    Some(length) if candidate.len() < length => {
                        assert_eq!(
                            result,
                            Ok(Gen1TrainingEvent::Pending),
                            "a surviving incomplete layout must remain pending"
                        );
                        assert_eq!(
                            receiver.finish(),
                            Err(OrderedSetError::Truncated {
                                received: candidate.len(),
                                expected: length,
                            }),
                            "the shortest surviving layout determines the required length"
                        );
                    }
                    Some(_) => {
                        let decoded = Gen1OrderedSet::decode(&candidate)
                            .expect("a complete surviving layout must decode");
                        assert_eq!(
                            result,
                            Ok(Gen1TrainingEvent::OrderedSet(decoded)),
                            "streaming and exact-length parsing must agree on a complete layout"
                        );
                        assert_eq!(
                            receiver.finish(),
                            Ok(()),
                            "a complete layout leaves no prefix"
                        );
                    }
                }
            }
        }
    }
}
