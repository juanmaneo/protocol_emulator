// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Encodes and decodes the instruction set of the protocol emulator.
//!
//! Every instruction is one 16-bit word. Bit 15 selects the class: `0` is an ALU
//! operation, `1` is a control, I/O or timing operation. See `docs/isa.md`.

/// Sets the program counter width, so instruction memory holds `1 << PC_BITS` words.
pub const PC_BITS: u32 = 6;
/// Sets the instruction memory size, which the program counter can address in full.
pub const IMEM_WORDS: usize = 1 << PC_BITS;
/// Sets the data memory size in 32-bit words. A memory word address has 7 bits.
pub const MEM_WORDS: usize = 128;
/// Sets the number of architectural registers, R0 to R7.
pub const NUM_REGS: usize = 8;
/// Holds the NOP word that fills instruction memory after reset, so a fetch past the program
/// does nothing.
pub const NOP_WORD: u16 = 0xE000;

/// Holds bit 15, which is set in every control word.
const CTRL_BIT: u16 = 0x8000;

/// Holds the sub-opcodes of the control class, which sit in bits 14:12 of a control word.
const SUB_JMP: u16 = 0;
const SUB_OUT: u16 = 1;
const SUB_IN: u16 = 2;
const SUB_WAIT: u16 = 3;
const SUB_LDI: u16 = 4;
const SUB_DLY: u16 = 5;
const SUB_NOP: u16 = 6;
/// Sub-opcode 7 holds LD and ST. Bit 11 selects the store, and bit 7 must be zero.
const SUB_MEM: u16 = 7;
const MEM_STORE_BIT: u16 = 0x0800;
const MEM_ZERO_BIT: u16 = 0x0080;

/// Starts a control word: sets bit 15 and places the sub-opcode in bits 14:12.
const fn ctrl(sub: u16) -> u16 {
    CTRL_BIT | sub << 12
}

/// Returns the 3-bit field at `shift`, the width of every register and pin field in a word.
const fn three_bits(word: u16, shift: u32) -> usize {
    ((word >> shift) & 7) as usize
}

/// The `?` operator is not allowed in a `const fn`, so `try_const!` returns the error by hand.
macro_rules! try_const {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => return Err(error),
        }
    };
}

/// Selects the ALU function from bits 14:12 of an ALU word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AluOp {
    /// Adds S to R. C is set from the carry out.
    Add = 0,
    /// Adds S and the carry C to R, so sums longer than one word can chain.
    Adc = 1,
    /// Subtracts S from R. C is set when there is no borrow.
    Sub = 2,
    /// Subtracts S and the borrow from R, so differences longer than one word can chain. C is set
    /// when there is no borrow.
    Sbc = 3,
    /// Sets each bit of F to R AND S. C is left unchanged.
    And = 4,
    /// Sets each bit of F to R OR S. C is left unchanged.
    Or = 5,
    /// Sets each bit of F to R XOR S. C is left unchanged.
    Xor = 6,
    /// Clears each bit of R that is set in S. C is left unchanged.
    Andn = 7,
}

impl AluOp {
    /// Lists every operation in encoding order, so tests can check each encoding.
    pub const ALL: [AluOp; 8] = [
        AluOp::Add,
        AluOp::Adc,
        AluOp::Sub,
        AluOp::Sbc,
        AluOp::And,
        AluOp::Or,
        AluOp::Xor,
        AluOp::Andn,
    ];

    /// Returns whether the operation sets C. Logic operations leave C unchanged.
    pub const fn is_arithmetic(self) -> bool {
        matches!(self, AluOp::Add | AluOp::Adc | AluOp::Sub | AluOp::Sbc)
    }
}

/// Selects the R and S operands from bits 11:9 of an ALU word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Src {
    /// Takes R from A and S from Q.
    Aq = 0,
    /// Takes R from A and S from B.
    Ab = 1,
    /// Zeroes R and takes S from Q.
    Zq = 2,
    /// Zeroes R and takes S from B.
    Zb = 3,
    /// Zeroes R and takes S from A.
    Za = 4,
}

/// Selects where F goes, from bits 8:6 of an ALU word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Dst {
    /// Sends F to Q.
    Q = 0,
    /// Discards F, so nothing is written.
    Nop = 1,
    /// Writes F to the register that B addresses.
    Ram = 2,
    /// Shifts F right by one into B, and Q right by one.
    RamShr = 3,
    /// Shifts F left by one into B, and Q left by one.
    RamShl = 4,
}

/// Selects the jump condition from bits 11:9 of a JMP word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Cond {
    Always = 0,
    Zero = 1,
    NotZero = 2,
    Carry = 3,
    NotCarry = 4,
    PinHigh = 5,
    PinLow = 6,
}

/// Lists every source in encoding order, so tests can check each one.
pub const SRCS: [Src; 5] = [Src::Aq, Src::Ab, Src::Zq, Src::Zb, Src::Za];
/// Lists every destination in encoding order, so tests can check each one.
pub const DSTS: [Dst; 5] = [Dst::Q, Dst::Nop, Dst::Ram, Dst::RamShr, Dst::RamShl];
/// Lists every jump condition in encoding order, so tests can check each one.
pub const CONDS: [Cond; 7] = [
    Cond::Always,
    Cond::Zero,
    Cond::NotZero,
    Cond::Carry,
    Cond::NotCarry,
    Cond::PinHigh,
    Cond::PinLow,
];

/// Describes one decoded instruction, with the fields that its class needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instr {
    /// Runs `op` on the operands that `src` selects and stores the result where `dst` says. `a`
    /// addresses the A port, which is the R operand, and `b` addresses the B port, which is the S
    /// operand and the RAM write address.
    Alu {
        op: AluOp,
        src: Src,
        dst: Dst,
        a: u8,
        b: u8,
    },
    /// Jumps to `addr` if `cond` holds. `pin` is used only by the pin conditions.
    Jmp {
        cond: Cond,
        pin: u8,
        addr: u8,
    },
    /// Drives the low 8 bits of `reg` onto the output pins.
    Out {
        reg: u8,
    },
    /// Loads the input pins into `reg`.
    In {
        reg: u8,
    },
    /// Stalls until pin `pin` equals `high`.
    Wait {
        high: bool,
        pin: u8,
    },
    /// Loads an 8-bit immediate into `reg`.
    Ldi {
        reg: u8,
        imm: u8,
    },
    /// Loads data memory word `addr` into `reg`. The register keeps the low bits of the word.
    Load {
        reg: u8,
        addr: u8,
    },
    /// Stores `reg`, zero-extended, into data memory word `addr`.
    Store {
        reg: u8,
        addr: u8,
    },
    /// Stalls EX for one cycle more than `cycles`, so an encoded zero still takes one cycle.
    Dly {
        cycles: u16,
    },
    Nop,
}

/// Describes a word whose sub-opcode or reserved field value is not defined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("illegal instruction 0x{0:04X}")]
pub struct IllegalWord(pub u16);

/// Describes an instruction field whose value does not fit in its bits of the encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{field} {value} does not fit in {bits} bits")]
pub struct EncodeError {
    pub field: &'static str,
    pub value: u32,
    pub bits: u32,
}

/// Returns `value` as an encoded field of `bits` bits, or an error if it is wider.
const fn fits(field: &'static str, value: u32, bits: u32) -> Result<u16, EncodeError> {
    if value < 1 << bits {
        Ok(value as u16)
    } else {
        Err(EncodeError { field, value, bits })
    }
}

impl Instr {
    /// Returns the 16-bit word for this instruction, or the field that does not fit in its bits,
    /// so the assembler can report it.
    pub const fn encode(self) -> Result<u16, EncodeError> {
        Ok(match self {
            Instr::Alu { op, src, dst, a, b } => {
                (op as u16) << 12
                    | (src as u16) << 9
                    | (dst as u16) << 6
                    | try_const!(fits("register", a as u32, 3)) << 3
                    | try_const!(fits("register", b as u32, 3))
            }
            Instr::Jmp { cond, pin, addr } => {
                ctrl(SUB_JMP)
                    | (cond as u16) << 9
                    | try_const!(fits("pin", pin as u32, 3)) << 6
                    | try_const!(fits("address", addr as u32, 6))
            }
            Instr::Out { reg } => ctrl(SUB_OUT) | try_const!(fits("register", reg as u32, 3)) << 9,
            Instr::In { reg } => ctrl(SUB_IN) | try_const!(fits("register", reg as u32, 3)) << 9,
            Instr::Wait { high, pin } => {
                ctrl(SUB_WAIT) | (high as u16) << 11 | try_const!(fits("pin", pin as u32, 3)) << 8
            }
            Instr::Ldi { reg, imm } => {
                ctrl(SUB_LDI) | try_const!(fits("register", reg as u32, 3)) << 9 | imm as u16
            }
            Instr::Load { reg, addr } => {
                ctrl(SUB_MEM)
                    | try_const!(fits("register", reg as u32, 3)) << 8
                    | try_const!(fits("address", addr as u32, 7))
            }
            Instr::Store { reg, addr } => {
                ctrl(SUB_MEM)
                    | MEM_STORE_BIT
                    | try_const!(fits("register", reg as u32, 3)) << 8
                    | try_const!(fits("address", addr as u32, 7))
            }
            Instr::Dly { cycles } => {
                ctrl(SUB_DLY) | try_const!(fits("DLY count", cycles as u32, 12))
            }
            Instr::Nop => ctrl(SUB_NOP),
        })
    }
}

/// Returns `table[index]`, or `word` as illegal when the field value has no table entry.
const fn lookup<T: Copy>(table: &[T], index: usize, word: u16) -> Result<T, IllegalWord> {
    if index < table.len() {
        Ok(table[index])
    } else {
        Err(IllegalWord(word))
    }
}

/// Decodes one word. Unused bits are ignored.
pub const fn decode(word: u16) -> Result<Instr, IllegalWord> {
    if word & CTRL_BIT == 0 {
        return Ok(Instr::Alu {
            op: AluOp::ALL[three_bits(word, 12)],
            src: try_const!(lookup(&SRCS, three_bits(word, 9), word)),
            dst: try_const!(lookup(&DSTS, three_bits(word, 6), word)),
            a: three_bits(word, 3) as u8,
            b: three_bits(word, 0) as u8,
        });
    }
    let instr = match three_bits(word, 12) as u16 {
        SUB_JMP => Instr::Jmp {
            cond: try_const!(lookup(&CONDS, three_bits(word, 9), word)),
            pin: three_bits(word, 6) as u8,
            addr: (word & 0x3F) as u8,
        },
        SUB_OUT => Instr::Out {
            reg: three_bits(word, 9) as u8,
        },
        SUB_IN => Instr::In {
            reg: three_bits(word, 9) as u8,
        },
        SUB_WAIT => Instr::Wait {
            high: word & 0x0800 != 0,
            pin: three_bits(word, 8) as u8,
        },
        SUB_LDI => Instr::Ldi {
            reg: three_bits(word, 9) as u8,
            imm: word as u8,
        },
        SUB_DLY => Instr::Dly {
            cycles: word & 0x0FFF,
        },
        SUB_NOP => Instr::Nop,
        // Sub-opcode 7 is the last value of the 3-bit field, so it is the only one left for this arm.
        _ => {
            if word & MEM_ZERO_BIT != 0 {
                return Err(IllegalWord(word));
            }
            let reg = three_bits(word, 8) as u8;
            let addr = (word & 0x7F) as u8;
            if word & MEM_STORE_BIT != 0 {
                Instr::Store { reg, addr }
            } else {
                Instr::Load { reg, addr }
            }
        }
    };
    Ok(instr)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
