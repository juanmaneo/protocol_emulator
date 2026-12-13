// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use protocol_emulator::asm::{AsmError, assemble};
use protocol_emulator::isa::{AluOp, Cond, Dst, IMEM_WORDS, Instr, Src};

const ALU_OPS: [(&str, AluOp); 8] = [
    ("add", AluOp::Add),
    ("adc", AluOp::Adc),
    ("sub", AluOp::Sub),
    ("sbc", AluOp::Sbc),
    ("and", AluOp::And),
    ("or", AluOp::Or),
    ("xor", AluOp::Xor),
    ("andn", AluOp::Andn),
];

const SOURCES: [(&str, Src); 5] = [
    ("aq", Src::Aq),
    ("ab", Src::Ab),
    ("zq", Src::Zq),
    ("zb", Src::Zb),
    ("za", Src::Za),
];

const DESTINATIONS: [(&str, Dst); 5] = [
    ("q", Dst::Q),
    ("nop", Dst::Nop),
    ("ram", Dst::Ram),
    ("shr", Dst::RamShr),
    ("shl", Dst::RamShl),
];

/// Assembles `source` and returns its words, so a test checks encodings without the listing.
fn words(source: &str) -> Vec<u16> {
    assemble(source)
        .expect("program assembles")
        .iter()
        .map(|a| a.word)
        .collect()
}

/// Assembles `source` and returns the error, so a test checks each message the assembler gives.
fn rejected(source: &str) -> AsmError {
    assemble(source).expect_err("program is rejected")
}

#[test]
fn every_mnemonic_encodes_like_the_instruction_enum() {
    let source = "
        nop
        ldi r7, 0xA5
        ld r1, 127
        st r2, 0x45
        out r2
        in r3
        wait high, 4
        wait LOW, 0
        dly 4095
        jmp 63
        jz 1
        jnz 2
        jc 3
        jnc 4
        jph 5, 6
        jpl 7, 8
    ";
    let expected = [
        Instr::Nop,
        Instr::Ldi { reg: 7, imm: 0xA5 },
        Instr::Load { reg: 1, addr: 127 },
        Instr::Store { reg: 2, addr: 0x45 },
        Instr::Out { reg: 2 },
        Instr::In { reg: 3 },
        Instr::Wait { high: true, pin: 4 },
        Instr::Wait {
            high: false,
            pin: 0,
        },
        Instr::Dly { cycles: 4095 },
        Instr::Jmp {
            cond: Cond::Always,
            pin: 0,
            addr: 63,
        },
        Instr::Jmp {
            cond: Cond::Zero,
            pin: 0,
            addr: 1,
        },
        Instr::Jmp {
            cond: Cond::NotZero,
            pin: 0,
            addr: 2,
        },
        Instr::Jmp {
            cond: Cond::Carry,
            pin: 0,
            addr: 3,
        },
        Instr::Jmp {
            cond: Cond::NotCarry,
            pin: 0,
            addr: 4,
        },
        Instr::Jmp {
            cond: Cond::PinHigh,
            pin: 5,
            addr: 6,
        },
        Instr::Jmp {
            cond: Cond::PinLow,
            pin: 7,
            addr: 8,
        },
    ];
    let expected: Vec<u16> = expected
        .iter()
        .map(|i| i.encode().expect("listed instructions fit their fields"))
        .collect();
    assert_eq!(words(source), expected);
}

#[test]
fn alu_forms_cover_every_op_source_and_destination() {
    for (name, op) in ALU_OPS {
        for (src_name, src) in SOURCES {
            for (dst_name, dst) in DESTINATIONS {
                let source = format!("{name} {src_name}, {dst_name}, r5, r6");
                let expected = Instr::Alu {
                    op,
                    src,
                    dst,
                    a: 5,
                    b: 6,
                }
                .encode()
                .expect("listed instructions fit their fields");
                assert_eq!(words(&source), [expected], "{source}");
            }
        }
    }
}

#[test]
fn word_directive_emits_the_literal_word() {
    assert_eq!(words(".word 0xF000\n.word 42\n"), [0xF000, 42]);
}

#[test]
fn alu_operand_order_is_a_then_b() {
    assert_eq!(words("add ab, ram, r1, r2"), [0x028A]);
    assert_eq!(words("ADD AB, RAM, R1, R2"), [0x028A]);
}

#[test]
fn labels_resolve_forward_and_backward_in_any_case() {
    let source = "
        start:  ldi r1, 1
        jz end  ; forward reference
        LOOP: out r1
        jmp Loop
        end: jph 0, START
    ";
    assert_eq!(words(source), [0xC201, 0x8204, 0x9200, 0x8002, 0x8A00]);
}

#[test]
fn label_on_its_own_line_names_the_next_statement() {
    assert_eq!(words("a:\n  nop\n  jmp a\n"), [0xE000, 0x8000]);
    assert_eq!(words("_x:\n a1:\n nop\n jmp _x\n"), [0xE000, 0x8000]);
}

#[test]
fn comments_blank_lines_and_text_are_kept() {
    let assembled = assemble("; header\n\n  loop: LDI r1, 2 ; trailing\n").expect("ok");
    assert_eq!(assembled.len(), 1);
    assert_eq!(assembled[0].word, 0xC202);
    assert_eq!(assembled[0].line, 3);
    assert_eq!(assembled[0].text, "LDI r1, 2");
}

#[test]
fn empty_program_assembles_to_nothing() {
    assert!(assemble("; nothing here\n\n").expect("ok").is_empty());
}

#[test]
fn errors_name_the_line_and_the_problem() {
    let cases = [
        ("nop\nfoo", 2, r#"unknown mnemonic "foo""#),
        ("nop r1", 1, "expected `nop`"),
        ("ldi r1", 1, "expected `ldi rN, imm`"),
        ("ldi r8, 1", 1, r#"bad register "r8", expected r0..r7"#),
        ("ldi r1, 256", 1, "immediate 256 out of range 0..=255"),
        ("ldi r1, -1", 1, r#"bad immediate "-1""#),
        ("ldi r1, 0x", 1, r#"bad immediate "0x""#),
        ("ldi r1, 0xZZ", 1, r#"bad immediate "0xZZ""#),
        ("ld r1", 1, "expected `ld rN, addr`"),
        ("ld r1, 128", 1, "address 128 out of range 0..=127"),
        ("ld r1, nowhere", 1, r#"bad address "nowhere""#),
        ("ld r9, 0", 1, r#"bad register "r9", expected r0..r7"#),
        ("st r1", 1, "expected `st rN, addr`"),
        ("st r1, 128", 1, "address 128 out of range 0..=127"),
        ("st r9, 0", 1, r#"bad register "r9", expected r0..r7"#),
        ("out", 1, "expected `out rN`"),
        ("out r9", 1, r#"bad register "r9", expected r0..r7"#),
        ("in r1, r2", 1, "expected `in rN`"),
        ("in r9", 1, r#"bad register "r9", expected r0..r7"#),
        ("wait high", 1, "expected `wait high|low, pin`"),
        (
            "wait sideways, 0",
            1,
            r#"bad level "sideways", expected high or low"#,
        ),
        ("wait high, 8", 1, "pin 8 out of range 0..=7"),
        ("dly", 1, "expected `dly n`"),
        ("dly 4096", 1, "delay 4096 out of range 0..=4095"),
        ("jmp 64", 1, "address 64 out of range 0..=63"),
        ("jmp nowhere", 1, r#"bad address "nowhere""#),
        ("jph 8, 0", 1, "pin 8 out of range 0..=7"),
        ("jpl 0", 1, "expected `jpl pin, target`"),
        ("jpl 0, nowhere", 1, r#"bad address "nowhere""#),
        ("jph 0, 64", 1, "address 64 out of range 0..=63"),
        (
            "add xx, ram, r1, r2",
            1,
            r#"bad source "xx", expected aq, ab, zq, zb, za"#,
        ),
        (
            "add ab, yy, r1, r2",
            1,
            r#"bad destination "yy", expected q, nop, ram, shr, shl"#,
        ),
        (
            "add ab, ram, r9, r2",
            1,
            r#"bad register "r9", expected r0..r7"#,
        ),
        (
            "add ab, ram, r1, q",
            1,
            r#"bad register "q", expected r0..r7"#,
        ),
        ("add ab, ram, r1", 1, "expected `add src, dst, rA, rB`"),
        (":", 1, r#"bad label name """#),
        ("1x: nop", 1, r#"bad label name "1x""#),
        ("a-b: nop", 1, r#"bad label name "a-b""#),
        ("a: nop\nA: nop", 2, r#"duplicate label "A""#),
        ("r1 nop", 1, r#"unknown mnemonic "r1""#),
        (".word", 1, "expected `.word value`"),
        (".word 0x10000", 1, "word 65536 out of range 0..=65535"),
        (".word x", 1, r#"bad word "x""#),
    ];
    for (source, line, message) in cases {
        let error = rejected(source);
        assert_eq!(error.line, line, "{source:?}");
        assert_eq!(error.message, message, "{source:?}");
    }
}

#[test]
fn every_jump_reports_a_bad_target() {
    for mnemonic in ["jmp", "jz", "jnz", "jc", "jnc"] {
        let error = rejected(&format!("{mnemonic} 64"));
        assert_eq!(
            error.message, "address 64 out of range 0..=63",
            "{mnemonic}"
        );
        let error = rejected(&format!("{mnemonic} nowhere"));
        assert_eq!(error.message, r#"bad address "nowhere""#, "{mnemonic}");
    }
}

#[test]
fn label_past_the_end_of_memory_is_rejected() {
    let source = format!("jmp end\n{}end:", "nop\n".repeat(63));
    let error = rejected(&source);
    assert_eq!(error.line, 1);
    assert_eq!(
        error.message,
        r#"label "end" at address 64 is past the end of instruction memory"#
    );
}

#[test]
fn oversized_program_is_rejected_at_the_first_extra_word() {
    let error = rejected(&"nop\n".repeat(IMEM_WORDS + 1));
    assert_eq!(error.line, IMEM_WORDS + 1);
    assert_eq!(
        error.message,
        "program has 65 words, instruction memory holds 64"
    );
}

#[test]
fn full_memory_is_accepted() {
    assert_eq!(words(&"nop\n".repeat(IMEM_WORDS)).len(), IMEM_WORDS);
}

#[test]
fn error_display_names_the_line() {
    let error = AsmError {
        line: 3,
        message: "bad thing".into(),
    };
    assert_eq!(error.to_string(), "line 3: bad thing");
}
