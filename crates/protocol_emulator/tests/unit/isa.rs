// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use protocol_emulator::isa::{
    AluOp, CONDS, Cond, DSTS, Dst, EncodeError, IllegalWord, Instr, MEM_WORDS, NOP_WORD, SRCS, Src,
    decode,
};

#[test]
fn known_encodings() {
    assert_eq!(Instr::Nop.encode(), Ok(NOP_WORD));
    assert_eq!(Instr::Ldi { reg: 1, imm: 1 }.encode(), Ok(0xC201));
    assert_eq!(Instr::Dly { cycles: 3 }.encode(), Ok(0xD003));
    assert_eq!(Instr::Out { reg: 1 }.encode(), Ok(0x9200));
    assert_eq!(
        Instr::Jmp {
            cond: Cond::Always,
            pin: 0,
            addr: 0
        }
        .encode(),
        Ok(0x8000)
    );
    assert_eq!(Instr::Wait { high: true, pin: 0 }.encode(), Ok(0xB800));
    assert_eq!(Instr::Load { reg: 1, addr: 5 }.encode(), Ok(0xF105));
    assert_eq!(Instr::Store { reg: 1, addr: 5 }.encode(), Ok(0xF905));
    assert_eq!(Instr::Load { reg: 0, addr: 69 }.encode(), Ok(0xF045));
    assert_eq!(
        Instr::Alu {
            op: AluOp::Add,
            src: Src::Ab,
            dst: Dst::Ram,
            a: 1,
            b: 2
        }
        .encode(),
        Ok(0x028A)
    );
}

#[test]
fn every_instruction_round_trips() {
    let mut all = Vec::new();
    for op in AluOp::ALL {
        for src in SRCS {
            for dst in DSTS {
                all.push(Instr::Alu {
                    op,
                    src,
                    dst,
                    a: 7,
                    b: 0,
                });
            }
        }
    }
    for cond in CONDS {
        for pin in 0..8 {
            all.push(Instr::Jmp {
                cond,
                pin,
                addr: 63,
            });
        }
    }
    for reg in 0..8 {
        all.push(Instr::Out { reg });
        all.push(Instr::In { reg });
        all.push(Instr::Ldi { reg, imm: 0xA5 });
    }
    for high in [false, true] {
        for pin in 0..8 {
            all.push(Instr::Wait { high, pin });
        }
    }
    for reg in 0..8 {
        for addr in 0..MEM_WORDS as u8 {
            all.push(Instr::Load { reg, addr });
            all.push(Instr::Store { reg, addr });
        }
    }
    all.push(Instr::Dly { cycles: 0xFFF });
    all.push(Instr::Nop);

    for instr in all {
        let word = instr
            .encode()
            .expect("listed instructions fit their fields");
        assert_eq!(decode(word), Ok(instr), "{instr:?}");
    }
}

#[test]
fn decodable_words_are_canonical() {
    for word in 0..=u16::MAX {
        if let Ok(instr) = decode(word) {
            let encoded = instr.encode().expect("decoded fields fit their fields");
            assert_eq!(decode(encoded), Ok(instr), "word {word:04X}");
        }
    }
}

#[test]
fn reserved_fields_are_illegal() {
    for word in [0x0E00, 0x0140, 0x8E00, 0xF080, 0xF880] {
        assert_eq!(decode(word), Err(IllegalWord(word)), "word {word:04X}");
    }
}

#[test]
fn memory_words_select_load_or_store_by_bit_eleven() {
    assert_eq!(decode(0xF105), Ok(Instr::Load { reg: 1, addr: 5 }));
    assert_eq!(decode(0xF905), Ok(Instr::Store { reg: 1, addr: 5 }));
}

#[test]
fn encode_error_names_the_field_and_width() {
    assert_eq!(
        EncodeError {
            field: "DLY count",
            value: 4096,
            bits: 12,
        }
        .to_string(),
        "DLY count 4096 does not fit in 12 bits"
    );
}

#[test]
fn illegal_word_message_names_the_word() {
    assert_eq!(
        IllegalWord(0x8E00).to_string(),
        "illegal instruction 0x8E00"
    );
}

#[test]
fn every_out_of_range_field_is_an_error() {
    let alu = |a, b| Instr::Alu {
        op: AluOp::Add,
        src: Src::Ab,
        dst: Dst::Nop,
        a,
        b,
    };
    let cases = [
        (alu(8, 0), "register", 8, 3),
        (alu(0, 8), "register", 8, 3),
        (
            Instr::Jmp {
                cond: Cond::PinHigh,
                pin: 8,
                addr: 0,
            },
            "pin",
            8,
            3,
        ),
        (
            Instr::Jmp {
                cond: Cond::Always,
                pin: 0,
                addr: 64,
            },
            "address",
            64,
            6,
        ),
        (Instr::Out { reg: 8 }, "register", 8, 3),
        (Instr::In { reg: 8 }, "register", 8, 3),
        (Instr::Wait { high: true, pin: 8 }, "pin", 8, 3),
        (Instr::Ldi { reg: 8, imm: 0 }, "register", 8, 3),
        (Instr::Dly { cycles: 4096 }, "DLY count", 4096, 12),
        (Instr::Load { reg: 8, addr: 0 }, "register", 8, 3),
        (Instr::Load { reg: 0, addr: 128 }, "address", 128, 7),
        (Instr::Store { reg: 8, addr: 0 }, "register", 8, 3),
        (Instr::Store { reg: 0, addr: 128 }, "address", 128, 7),
    ];
    for (instr, field, value, bits) in cases {
        assert_eq!(
            instr.encode(),
            Err(EncodeError { field, value, bits }),
            "{instr:?}"
        );
    }
}
