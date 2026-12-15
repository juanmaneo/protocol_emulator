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

/// A field validated once, before instruction packing. Only widths up to 16 are used.
#[derive(Clone, Copy)]
pub(crate) struct Field<const BITS: u32>(u16);

impl<const BITS: u32> Field<BITS> {
    pub(crate) const MAX: usize = (u16::MAX as usize) >> (u16::BITS - BITS);

    pub(crate) const fn new(value: usize) -> Option<Self> {
        if value <= Self::MAX {
            // The width check proves this conversion lossless for every supported field.
            Some(Self(value as u16))
        } else {
            None
        }
    }

    pub(crate) const fn value(self) -> u16 {
        self.0
    }
}

/// Compile-time field sequences reject an out-of-range endpoint during constant evaluation.
pub(crate) struct FieldValues<const BITS: u32, const LEN: usize>;

impl<const BITS: u32, const LEN: usize> FieldValues<BITS, LEN> {
    pub(crate) const VALUES: [Field<BITS>; LEN] = {
        assert!(LEN <= Field::<BITS>::MAX + 1);
        let mut fields = [Field(0); LEN];
        let mut index = 0;
        while index < LEN {
            // The endpoint assertion proves every index fits, including the u16 conversion.
            fields[index] = Field(index as u16);
            index += 1;
        }
        fields
    };
}

/// Register and pin constants cannot carry an out-of-range value.
pub(crate) const THREE_BIT_VALUES: [Field<3>; 8] = FieldValues::<3, 8>::VALUES;

impl Field<12> {
    pub(crate) const fn from_byte(value: u8) -> Self {
        Self(value as u16)
    }
}

/// Returns a width-checked field while retaining the public encoder's error contract.
pub(crate) const fn fits<const BITS: u32>(
    field: &'static str,
    value: u32,
) -> Result<Field<BITS>, EncodeError> {
    match Field::new(value as usize) {
        Some(encoded) => Ok(encoded),
        None => Err(EncodeError {
            field,
            value,
            bits: BITS,
        }),
    }
}

/// The shared packer accepts only fields whose widths have already been validated.
pub(crate) enum Encoding {
    Alu {
        op: AluOp,
        src: Src,
        dst: Dst,
        a: Field<3>,
        b: Field<3>,
    },
    Jmp {
        cond: Cond,
        pin: Field<3>,
        addr: Field<6>,
    },
    Out {
        reg: Field<3>,
    },
    In {
        reg: Field<3>,
    },
    Wait {
        high: bool,
        pin: Field<3>,
    },
    Ldi {
        reg: Field<3>,
        imm: u8,
    },
    Load {
        reg: Field<3>,
        addr: Field<7>,
    },
    Store {
        reg: Field<3>,
        addr: Field<7>,
    },
    Dly {
        cycles: Field<12>,
    },
    Nop,
}

impl Encoding {
    pub(crate) const fn encode(self) -> u16 {
        match self {
            Self::Alu { op, src, dst, a, b } => {
                (op as u16) << 12
                    | (src as u16) << 9
                    | (dst as u16) << 6
                    | a.value() << 3
                    | b.value()
            }
            Self::Jmp { cond, pin, addr } => {
                ctrl(SUB_JMP) | (cond as u16) << 9 | pin.value() << 6 | addr.value()
            }
            Self::Out { reg } => ctrl(SUB_OUT) | reg.value() << 9,
            Self::In { reg } => ctrl(SUB_IN) | reg.value() << 9,
            Self::Wait { high, pin } => ctrl(SUB_WAIT) | (high as u16) << 11 | pin.value() << 8,
            Self::Ldi { reg, imm } => ctrl(SUB_LDI) | reg.value() << 9 | imm as u16,
            Self::Load { reg, addr } => ctrl(SUB_MEM) | reg.value() << 8 | addr.value(),
            Self::Store { reg, addr } => {
                ctrl(SUB_MEM) | MEM_STORE_BIT | reg.value() << 8 | addr.value()
            }
            Self::Dly { cycles } => ctrl(SUB_DLY) | cycles.value(),
            Self::Nop => ctrl(SUB_NOP),
        }
    }
}

impl Instr {
    /// Returns the 16-bit word for this instruction, or the field that does not fit in its bits,
    /// so the assembler can report it.
    pub const fn encode(self) -> Result<u16, EncodeError> {
        let encoding = match self {
            Instr::Alu { op, src, dst, a, b } => Encoding::Alu {
                op,
                src,
                dst,
                a: try_const!(fits("register", a as u32)),
                b: try_const!(fits("register", b as u32)),
            },
            Instr::Jmp { cond, pin, addr } => Encoding::Jmp {
                cond,
                pin: try_const!(fits("pin", pin as u32)),
                addr: try_const!(fits("address", addr as u32)),
            },
            Instr::Out { reg } => Encoding::Out {
                reg: try_const!(fits("register", reg as u32)),
            },
            Instr::In { reg } => Encoding::In {
                reg: try_const!(fits("register", reg as u32)),
            },
            Instr::Wait { high, pin } => Encoding::Wait {
                high,
                pin: try_const!(fits("pin", pin as u32)),
            },
            Instr::Ldi { reg, imm } => Encoding::Ldi {
                reg: try_const!(fits("register", reg as u32)),
                imm,
            },
            Instr::Load { reg, addr } => Encoding::Load {
                reg: try_const!(fits("register", reg as u32)),
                addr: try_const!(fits("address", addr as u32)),
            },
            Instr::Store { reg, addr } => Encoding::Store {
                reg: try_const!(fits("register", reg as u32)),
                addr: try_const!(fits("address", addr as u32)),
            },
            Instr::Dly { cycles } => Encoding::Dly {
                cycles: try_const!(fits("DLY count", cycles as u32)),
            },
            Instr::Nop => Encoding::Nop,
        };
        Ok(encoding.encode())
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
