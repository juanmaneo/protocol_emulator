// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use anyhow::Context;
use protocol_emulator::asm::{AsmError, assemble};
use protocol_emulator::isa::{AluOp, Cond, Dst, EncodeError, Instr, Src};

#[test]
fn every_delay_and_byte_operand_preserves_its_exact_bits() -> anyhow::Result<()> {
    for cycles in 0..=4095_u16 {
        let source = format!("dly {cycles}");
        let program = assemble(&source).with_context(|| format!("valid delay: {source}"))?;
        assert_eq!(program[0].word, 0xD000 | cycles, "{source}");
    }
    for byte in 0..=255_u16 {
        for reg in 0..8_u16 {
            let source = format!("ldi r{reg}, {byte}");
            let program =
                assemble(&source).with_context(|| format!("valid immediate: {source}"))?;
            assert_eq!(program[0].word, 0xC000 | reg << 9 | byte, "{source}");
        }
    }
    for value in [0, 1, 255, 256, 4095, 4096, 65535_u16] {
        let source = format!(".word 0x{value:04X}");
        assert_eq!(
            assemble(&source).with_context(|| format!("valid literal: {source}"))?[0].word,
            value,
            "{source}"
        );
    }
    Ok(())
}

#[test]
fn register_pin_and_address_fields_do_not_overlap() -> anyhow::Result<()> {
    for reg in 0..8_u16 {
        for address in 0..128_u16 {
            let source = format!("ld r{reg}, {address}\nst r{reg}, {address}");
            let program =
                assemble(&source).with_context(|| format!("valid memory operands: {source}"))?;
            assert_eq!(
                program[0].word,
                0xF000 | reg << 8 | address,
                "load {source}"
            );
            assert_eq!(
                program[1].word,
                0xF800 | reg << 8 | address,
                "store {source}"
            );
        }
        for address in 0..64_u16 {
            let source = format!("jph {reg}, {address}\njpl {reg}, {address}");
            let program =
                assemble(&source).with_context(|| format!("valid jump operands: {source}"))?;
            assert_eq!(
                program[0].word,
                0x8A00 | reg << 6 | address,
                "high {source}"
            );
            assert_eq!(program[1].word, 0x8C00 | reg << 6 | address, "low {source}");
        }
    }
    Ok(())
}

#[test]
fn range_syntax_and_first_operand_errors_keep_their_messages_and_source_lines() {
    for (statement, message) in [
        ("ldi r256, bad", r#"bad register "r256", expected r0..r7"#),
        ("ldi r8, 256", r#"bad register "r8", expected r0..r7"#),
        ("wait bad, 8", r#"bad level "bad", expected high or low"#),
        ("jph 8, missing", "pin 8 out of range 0..=7"),
        (
            "ld r0, 4294967295",
            "address 4294967295 out of range 0..=127",
        ),
        ("jmp 4294967295", "address 4294967295 out of range 0..=63"),
        (
            "ldi r0, 4294967295",
            "immediate 4294967295 out of range 0..=255",
        ),
        ("wait high, 4294967295", "pin 4294967295 out of range 0..=7"),
        ("dly 4294967295", "delay 4294967295 out of range 0..=4095"),
        (".word 4294967295", "word 4294967295 out of range 0..=65535"),
        ("jmp 4294967296", r#"bad address "4294967296""#),
        ("ldi r0, 4294967296", r#"bad immediate "4294967296""#),
        ("wait high, 4294967296", r#"bad pin "4294967296""#),
        ("dly 4294967296", r#"bad delay "4294967296""#),
        (".word 4294967296", r#"bad word "4294967296""#),
    ] {
        let source = format!("; header\nlabel: nop\n  {statement} ; comment");
        assert_eq!(
            assemble(&source),
            Err(AsmError {
                line: 3,
                message: message.into()
            }),
            "{statement}"
        );
    }
}

#[test]
fn public_encoder_preserves_all_delay_values_or_the_exact_range_error() {
    for cycles in 0..=u16::MAX {
        let expected = if cycles <= 4095 {
            Ok(0xD000 | cycles)
        } else {
            Err(EncodeError {
                field: "DLY count",
                value: u32::from(cycles),
                bits: 12,
            })
        };
        assert_eq!(
            Instr::Dly { cycles }.encode(),
            expected,
            "delay {cycles} must not truncate"
        );
    }
}

#[test]
fn public_encoder_still_validates_each_native_byte_field() {
    for value in 8..=u8::MAX {
        for instruction in [
            Instr::Alu {
                op: AluOp::Add,
                src: Src::Aq,
                dst: Dst::Q,
                a: value,
                b: 0,
            },
            Instr::Alu {
                op: AluOp::Add,
                src: Src::Aq,
                dst: Dst::Q,
                a: 0,
                b: value,
            },
            Instr::Out { reg: value },
            Instr::In { reg: value },
            Instr::Ldi {
                reg: value,
                imm: 255,
            },
            Instr::Load {
                reg: value,
                addr: 127,
            },
            Instr::Store {
                reg: value,
                addr: 127,
            },
        ] {
            assert_eq!(
                instruction.encode(),
                Err(EncodeError {
                    field: "register",
                    value: u32::from(value),
                    bits: 3
                }),
                "{instruction:?}"
            );
        }
        for instruction in [
            Instr::Wait {
                high: true,
                pin: value,
            },
            Instr::Jmp {
                cond: Cond::Always,
                pin: value,
                addr: 0,
            },
        ] {
            assert_eq!(
                instruction.encode(),
                Err(EncodeError {
                    field: "pin",
                    value: u32::from(value),
                    bits: 3
                }),
                "{instruction:?}"
            );
        }
    }
    for address in 64..=u8::MAX {
        let instruction = Instr::Jmp {
            cond: Cond::Always,
            pin: 0,
            addr: address,
        };
        assert_eq!(
            instruction.encode(),
            Err(EncodeError {
                field: "address",
                value: u32::from(address),
                bits: 6
            }),
            "{instruction:?}"
        );
    }
    for address in 128..=u8::MAX {
        for instruction in [
            Instr::Load {
                reg: 0,
                addr: address,
            },
            Instr::Store {
                reg: 0,
                addr: address,
            },
        ] {
            assert_eq!(
                instruction.encode(),
                Err(EncodeError {
                    field: "address",
                    value: u32::from(address),
                    bits: 7
                }),
                "{instruction:?}"
            );
        }
    }
}
