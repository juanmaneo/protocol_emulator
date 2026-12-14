// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public wire-contract tests for USB 3.2 Rev. 1.1 Sections 7.2.2 and 7.3.5.

use protocol_emulator::usb::superspeed::framing::{Gen1Framing, Gen1FramingError};
use protocol_emulator::usb::superspeed::link_commands::{
    Gen1HeaderCredit, Gen1HeaderSequenceNumber, Gen1LinkCommand, Gen1LinkError,
};
use protocol_emulator::usb::superspeed::{ControlSymbol, Symbol};
use std::error::Error;

const SLC: Symbol = Symbol::Control(ControlSymbol::K30_7);
const EPF: Symbol = Symbol::Control(ControlSymbol::K23_7);

// The final field identifies reserved fields, not reserved command values (Table 7-4).
fn vectors() -> Result<Vec<(Gen1LinkCommand, u16, u16)>, Gen1LinkError> {
    let mut cases = (0..8)
        .zip([
            0x1000, 0xe801, 0xa802, 0x5003, 0x2804, 0xd005, 0x9006, 0x6807,
        ])
        .map(|(number, word)| {
            let sequence = Gen1HeaderSequenceNumber::new(number)?;
            Ok((Gen1LinkCommand::Lgood(sequence), word, 0x0078))
        })
        .collect::<Result<Vec<_>, Gen1LinkError>>()?;
    cases.extend([
        (Gen1LinkCommand::Lcrd(Gen1HeaderCredit::A), 0xa080, 0x0078),
        (Gen1LinkCommand::Lcrd(Gen1HeaderCredit::B), 0x5881, 0x0078),
        (Gen1LinkCommand::Lcrd(Gen1HeaderCredit::C), 0x1882, 0x0078),
        (Gen1LinkCommand::Lcrd(Gen1HeaderCredit::D), 0xe083, 0x0078),
        (Gen1LinkCommand::Lrty, 0x3900, 0x007f),
        (Gen1LinkCommand::Lbad, 0x8980, 0x007f),
        (Gen1LinkCommand::LgoU1, 0xba01, 0x0070),
        (Gen1LinkCommand::LgoU2, 0xfa02, 0x0070),
        (Gen1LinkCommand::LgoU3, 0x0203, 0x0070),
        (Gen1LinkCommand::Lau, 0xf280, 0x007f),
        (Gen1LinkCommand::Lxu, 0x6b00, 0x007f),
        (Gen1LinkCommand::Lpma, 0xdb80, 0x007f),
        (Gen1LinkCommand::Lup, 0xb400, 0x007f),
        (Gen1LinkCommand::Ldn, 0x2d80, 0x007f),
    ]);
    Ok(cases)
}

// Reflected, right-shifting reference, independent of the production MSb-first LFSR.
fn reference_word(information: u16) -> u16 {
    let mut remainder = 0x1f_u16;
    for bit in 0..11 {
        let feedback = (remainder ^ (information >> bit)) & 1;
        remainder >>= 1;
        if feedback != 0 {
            remainder ^= 0x14;
        }
    }
    information | ((remainder ^ 0x1f) << 11)
}

fn residual(word: u16) -> u16 {
    let mut remainder = 0x1f_u16;
    for bit in 0..16 {
        let feedback = ((remainder >> 4) ^ (word >> bit)) & 1;
        remainder = (remainder << 1) & 0x1f;
        if feedback != 0 {
            remainder ^= 0x05;
        }
    }
    remainder
}

const fn frame_words(first: u16, second: u16) -> [Symbol; 8] {
    let [first_low, first_high] = first.to_le_bytes();
    let [second_low, second_high] = second.to_le_bytes();
    [
        SLC,
        SLC,
        SLC,
        EPF,
        Symbol::Data(first_low),
        Symbol::Data(first_high),
        Symbol::Data(second_low),
        Symbol::Data(second_high),
    ]
}

#[test]
fn sequence_constructor_accepts_only_zero_through_seven_without_wrapping() {
    for value in u8::MIN..=u8::MAX {
        if value <= 7 {
            assert_eq!(
                Gen1HeaderSequenceNumber::new(value)
                    .expect("a three-bit sequence must be accepted")
                    .get(),
                value,
                "a legal sequence number must be preserved"
            );
        } else {
            assert_eq!(
                Gen1HeaderSequenceNumber::new(value),
                Err(Gen1LinkError::SequenceOutOfRange(value)),
                "out-of-range sequences must not be truncated or reduced modulo eight"
            );
        }
    }
}

#[test]
fn all_twenty_two_commands_match_fixed_crc5_word_vectors() {
    let cases = vectors().expect("command fixtures must have valid sequence numbers");
    assert_eq!(cases.len(), 22, "the SuperSpeed command set has 22 values");
    for (command, expected, _) in cases {
        assert_eq!(
            command.word(),
            expected,
            "{command:?} must use the specified class/type/subtype and CRC-5 bit mapping"
        );
        assert_eq!(
            reference_word(expected & 0x07ff),
            expected,
            "the independent reflected CRC must agree with the fixed vector"
        );
    }
}

#[test]
fn every_command_crc_has_the_specified_01100_residual() {
    for (command, _, _) in vectors().expect("command fixtures must have valid sequence numbers") {
        assert_eq!(
            residual(command.word()),
            0b01100,
            "{command:?} must yield the Section 7.2.1.1.3 CRC-5 residual"
        );
    }
}

#[test]
fn commands_have_lcstart_and_two_little_endian_copies_and_round_trip() {
    for (command, expected_word, _) in
        vectors().expect("command fixtures must have valid sequence numbers")
    {
        let expected = frame_words(expected_word, expected_word);
        assert_eq!(
            command.symbols(),
            expected,
            "Table 7-3 requires LCSTART and two low-byte-first command words"
        );
        assert_eq!(
            Gen1LinkCommand::decode(&expected),
            Ok(command),
            "every defined command must decode through the public symbol API"
        );
    }
}

#[test]
fn all_2048_information_values_obey_reserved_field_and_reserved_value_rules() {
    let cases = vectors().expect("command fixtures must have valid sequence numbers");
    let mut accepted = 0;
    for information in 0..=0x07ff_u16 {
        let encoded = reference_word(information);
        let expected = cases
            .iter()
            .find(|(_, canonical, reserved)| information & !*reserved == canonical & 0x07ff);
        let decoded = Gen1LinkCommand::decode(&frame_words(encoded, encoded));
        match expected {
            Some((command, canonical, _)) => {
                assert_eq!(
                    decoded,
                    Ok(*command),
                    "Section 1.8.2.6 requires ignoring reserved fields in 0x{information:03x}"
                );
                assert_eq!(
                    decoded
                        .expect("a defined command with ignored reserved fields must decode")
                        .word(),
                    *canonical,
                    "retransmission must clear every ignored reserved field"
                );
                accepted += 1;
            }
            None => assert_eq!(
                decoded,
                Err(Gen1LinkError::ReservedCommand(information)),
                "undefined class/type/subtype or SuperSpeedPlus-only credits must not decode"
            ),
        }
    }
    assert_eq!(
        accepted, 1112,
        "only defined command values and their reserved-field variants may be accepted"
    );
}

#[test]
fn reserved_fields_are_crc_protected_before_they_are_ignored() {
    let stale_crc = 0x1000 | 0x0010;
    assert_eq!(
        Gen1LinkCommand::decode(&frame_words(stale_crc, stale_crc)),
        Err(Gen1LinkError::Crc5Mismatch {
            word: stale_crc,
            expected: reference_word(0x0010),
        }),
        "changing a reserved bit without updating the CRC must be rejected"
    );
}

#[test]
fn every_single_bit_crc_error_in_either_copy_is_rejected() {
    for (_, valid, _) in vectors().expect("command fixtures must have valid sequence numbers") {
        for bit in 0..16 {
            let corrupt = valid ^ (1 << bit);
            for corrupt_copy in 0..2 {
                let words = if corrupt_copy == 0 {
                    frame_words(corrupt, valid)
                } else {
                    frame_words(valid, corrupt)
                };
                assert_eq!(
                    Gen1LinkCommand::decode(&words),
                    Err(Gen1LinkError::Crc5Mismatch {
                        word: corrupt,
                        expected: reference_word(corrupt & 0x07ff),
                    }),
                    "Gen 1 must reject bit {bit} corruption in copy {corrupt_copy}, even with one good copy"
                );
            }
        }
    }
}

#[test]
fn even_identical_copies_with_bad_crcs_are_invalid() {
    let invalid = 0x1001;
    assert_eq!(
        Gen1LinkCommand::decode(&frame_words(invalid, invalid)),
        Err(Gen1LinkError::Crc5Mismatch {
            word: invalid,
            expected: 0xe801,
        }),
        "matching copies cannot replace CRC validation"
    );
}

#[test]
fn two_valid_but_different_commands_are_not_selected_or_majority_voted() {
    let cases = vectors().expect("command fixtures must have valid sequence numbers");
    for (_, first, _) in &cases {
        for (_, second, _) in &cases {
            if first == second {
                continue;
            }
            assert_eq!(
                Gen1LinkCommand::decode(&frame_words(*first, *second)),
                Err(Gen1LinkError::MismatchedWords {
                    first: *first,
                    second: *second,
                }),
                "SuperSpeed requires identical raw command words, not just two valid CRCs"
            );
        }
    }
}

#[test]
fn copy_equality_includes_reserved_bits_even_when_effective_commands_agree() {
    let first = reference_word(0);
    let second = reference_word(8);
    assert_eq!(
        Gen1LinkCommand::decode(&frame_words(first, second)),
        Err(Gen1LinkError::MismatchedWords { first, second }),
        "ignoring reserved fields must not weaken the raw replica equality requirement"
    );
}

#[test]
fn each_command_data_position_rejects_every_control_symbol() {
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
    for index in 4..8 {
        for control in controls {
            let mut symbols = frame_words(0x1000, 0x1000);
            let invalid = Symbol::Control(control);
            symbols[index] = invalid;
            assert_eq!(
                Gen1LinkCommand::decode(&symbols),
                Err(Gen1LinkError::ExpectedData {
                    index,
                    symbol: invalid,
                }),
                "a command word cannot contain a K-symbol, including a decode-error substitution"
            );
        }
    }
}

#[test]
fn command_parser_requires_exactly_eight_symbols() {
    for length in 0..=16 {
        if length == 8 {
            continue;
        }
        assert_eq!(
            Gen1LinkCommand::decode(&vec![Symbol::Data(0); length]),
            Err(Gen1LinkError::InvalidLength {
                received: length,
                expected: 8,
            }),
            "a command parser must neither pad truncated input nor discard trailing symbols"
        );
    }
}

#[test]
fn valid_packet_framing_is_not_accepted_as_lcstart() {
    for framing in [
        Gen1Framing::HeaderPacketStart,
        Gen1Framing::DataPacketStart,
        Gen1Framing::DataPacketEnd,
        Gen1Framing::DataPacketAbort,
    ] {
        let mut symbols = frame_words(0x1000, 0x1000);
        symbols[..4].copy_from_slice(&framing.symbols());
        assert_eq!(
            Gen1LinkCommand::decode(&symbols),
            Err(Gen1LinkError::UnexpectedFraming(framing)),
            "a valid but different ordered set cannot start a link command"
        );
    }
}

#[test]
fn invalid_lcstart_preserves_the_typed_framing_cause() {
    let mut symbols = frame_words(0x1000, 0x1000);
    symbols[0] = Symbol::Data(0);
    symbols[1] = Symbol::Data(0);
    let received = [symbols[0], symbols[1], symbols[2], symbols[3]];
    let cause = Gen1FramingError::InvalidSymbols(received);
    let error = Gen1LinkCommand::decode(&symbols)
        .expect_err("two invalid LCSTART symbols must reject the command");
    assert_eq!(error, Gen1LinkError::Framing(cause), "typed framing cause");
    assert_eq!(
        error.source().and_then(|source| source.downcast_ref()),
        Some(&cause),
        "the framing error must remain available through the standard error chain"
    );
}

#[test]
fn lcstart_tolerates_one_substitution_at_any_position_without_weakening_word_checks() {
    for position in 0..4 {
        let mut symbols = frame_words(0x0203, 0x0203);
        symbols[position] = Symbol::Data(0);
        assert_eq!(
            Gen1LinkCommand::decode(&symbols),
            Ok(Gen1LinkCommand::LgoU3),
            "Table 7-10 requires one-symbol tolerance at LCSTART position {position}"
        );
        symbols[7] = Symbol::Data(0x12);
        assert_eq!(
            Gen1LinkCommand::decode(&symbols),
            Err(Gen1LinkError::Crc5Mismatch {
                word: 0x1203,
                expected: 0x0203,
            }),
            "framing tolerance must not excuse a corrupt repeated command word"
        );
    }
}
