// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Turns assembly text into instruction words, in two passes.
//!
//! The syntax is documented in `docs/isa.md` (Assembly syntax). Labels are collected in the
//! first pass and resolved in the second, so a jump may name a label defined further
//! down the program.

use std::collections::HashMap;

use crate::isa::{AluOp, Cond, Dst, EncodeError, IMEM_WORDS, Instr, MEM_WORDS, NUM_REGS, Src};

const MAX_ADDRESS: u32 = IMEM_WORDS as u32 - 1;
const MAX_MEM_ADDRESS: u32 = MEM_WORDS as u32 - 1;
const MAX_PIN: u32 = 7;
const MAX_IMMEDIATE: u32 = 0xFF;
const MAX_DELAY: u32 = 0xFFF;

/// Holds one assembled word and the statement it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assembled {
    pub word: u16,
    /// Holds the 1-based line number in the source.
    pub line: usize,
    /// Holds the statement as written, without its label or comment.
    pub text: String,
}

/// Describes an error in the source, with the 1-based line it was found on.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {message}")]
pub struct AsmError {
    pub line: usize,
    pub message: String,
}

/// Maps lower-cased label names to addresses, so a jump can name its target.
type Labels = HashMap<String, usize>;

/// Holds a statement with its label and comment removed, ready for encoding.
struct Statement<'a> {
    line: usize,
    text: &'a str,
}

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

/// Lists the operand syntax of each mnemonic, which error messages quote.
const FORMS: [(&str, &str); 16] = [
    (".word", ".word value"),
    ("nop", "nop"),
    ("ldi", "ldi rN, imm"),
    ("ld", "ld rN, addr"),
    ("st", "st rN, addr"),
    ("out", "out rN"),
    ("in", "in rN"),
    ("wait", "wait high|low, pin"),
    ("dly", "dly n"),
    ("jmp", "jmp target"),
    ("jz", "jz target"),
    ("jnz", "jnz target"),
    ("jc", "jc target"),
    ("jnc", "jnc target"),
    ("jph", "jph pin, target"),
    ("jpl", "jpl pin, target"),
];

/// Assembles a whole program. The error names the first line that fails.
pub fn assemble(source: &str) -> Result<Vec<Assembled>, AsmError> {
    let mut labels = Labels::new();
    let mut statements = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let line = index + 1;
        let code = raw.split_once(';').map_or(raw, |(code, _)| code).trim();
        let text = match code.split_once(':') {
            Some((name, rest)) => {
                define_label(&mut labels, name.trim(), statements.len())
                    .map_err(|message| AsmError { line, message })?;
                rest.trim()
            }
            None => code,
        };
        if !text.is_empty() {
            statements.push(Statement { line, text });
        }
    }
    if let Some(extra) = statements.get(IMEM_WORDS) {
        return Err(AsmError {
            line: extra.line,
            message: format!(
                "program has {} words, instruction memory holds {IMEM_WORDS}",
                statements.len()
            ),
        });
    }
    statements
        .iter()
        .map(|statement| assemble_statement(statement, &labels))
        .collect()
}

/// Encodes one statement and tags any failure with its line, so the error names the source line.
fn assemble_statement(statement: &Statement<'_>, labels: &Labels) -> Result<Assembled, AsmError> {
    let (mnemonic, operands) = split_operands(statement.text);
    let word = encode(&mnemonic, &operands, labels).map_err(|message| AsmError {
        line: statement.line,
        message,
    })?;
    Ok(Assembled {
        word,
        line: statement.line,
        text: statement.text.to_string(),
    })
}

/// Records the address of a label. A label defined twice is an error, because a jump could mean
/// either address.
fn define_label(labels: &mut Labels, name: &str, address: usize) -> Result<(), String> {
    let key = label_name(name)?;
    if labels.insert(key, address).is_some() {
        return Err(format!("duplicate label {name:?}"));
    }
    Ok(())
}

/// Checks that `text` is a valid label name and returns it lower-cased, so labels ignore case.
fn label_name(text: &str) -> Result<String, String> {
    let valid = !text.is_empty()
        && text
            .chars()
            .enumerate()
            .all(|(i, c)| c == '_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()));
    if valid {
        Ok(text.to_ascii_lowercase())
    } else {
        Err(format!("bad label name {text:?}"))
    }
}

/// Splits `mnemonic op, op, ...` into a lower-case mnemonic and its operands.
fn split_operands(text: &str) -> (String, Vec<&str>) {
    let (mnemonic, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let operands = if rest.trim().is_empty() {
        Vec::new()
    } else {
        rest.split(',').map(str::trim).collect()
    };
    (mnemonic.to_ascii_lowercase(), operands)
}

/// Returns the ALU operation that `mnemonic` names, or nothing if it names none.
fn alu_op(mnemonic: &str) -> Option<AluOp> {
    ALU_OPS
        .iter()
        .find(|(name, _)| *name == mnemonic)
        .map(|&(_, op)| op)
}

/// Encodes one statement. `.word` emits a literal word, which is how tests make the
/// illegal words that no mnemonic can produce.
fn encode(mnemonic: &str, ops: &[&str], labels: &Labels) -> Result<u16, String> {
    if mnemonic == ".word" {
        return match ops {
            [value] => Ok(number(value, 0xFFFF, "word")? as u16),
            _ => Err(usage_error(mnemonic)),
        };
    }
    let instr = encode_instr(mnemonic, ops, labels)?;
    instr.encode().map_err(encode_failure)
}

/// Describes a field that does not fit in its bits, as the assembler reports it.
fn encode_failure(error: EncodeError) -> String {
    error.to_string()
}

/// Builds the instruction for `mnemonic` from its operands, which are already split and trimmed.
fn encode_instr(mnemonic: &str, ops: &[&str], labels: &Labels) -> Result<Instr, String> {
    if let Some(op) = alu_op(mnemonic) {
        return match ops {
            [source, destination, a, b] => Ok(Instr::Alu {
                op,
                src: named(&SOURCES, source, "source")?,
                dst: named(&DESTINATIONS, destination, "destination")?,
                a: register(a)?,
                b: register(b)?,
            }),
            _ => Err(usage_error(mnemonic)),
        };
    }
    Ok(match (mnemonic, ops) {
        ("nop", []) => Instr::Nop,
        ("ldi", [reg, imm]) => Instr::Ldi {
            reg: register(reg)?,
            imm: number(imm, MAX_IMMEDIATE, "immediate")? as u8,
        },
        ("ld", [reg, addr]) => Instr::Load {
            reg: register(reg)?,
            addr: number(addr, MAX_MEM_ADDRESS, "address")? as u8,
        },
        ("st", [reg, addr]) => Instr::Store {
            reg: register(reg)?,
            addr: number(addr, MAX_MEM_ADDRESS, "address")? as u8,
        },
        ("out", [reg]) => Instr::Out {
            reg: register(reg)?,
        },
        ("in", [reg]) => Instr::In {
            reg: register(reg)?,
        },
        ("wait", [sense, pin]) => Instr::Wait {
            high: level(sense)?,
            pin: number(pin, MAX_PIN, "pin")? as u8,
        },
        ("dly", [cycles]) => Instr::Dly {
            cycles: number(cycles, MAX_DELAY, "delay")? as u16,
        },
        ("jmp", [addr]) => jump(Cond::Always, addr, labels)?,
        ("jz", [addr]) => jump(Cond::Zero, addr, labels)?,
        ("jnz", [addr]) => jump(Cond::NotZero, addr, labels)?,
        ("jc", [addr]) => jump(Cond::Carry, addr, labels)?,
        ("jnc", [addr]) => jump(Cond::NotCarry, addr, labels)?,
        ("jph", [pin, addr]) => pin_jump(Cond::PinHigh, pin, addr, labels)?,
        ("jpl", [pin, addr]) => pin_jump(Cond::PinLow, pin, addr, labels)?,
        _ => return Err(usage_error(mnemonic)),
    })
}

/// Builds a jump on `cond` to `addr`. The pin field is zero, because only the pin conditions read
/// it.
fn jump(cond: Cond, addr: &str, labels: &Labels) -> Result<Instr, String> {
    Ok(Instr::Jmp {
        cond,
        pin: 0,
        addr: target(addr, labels)?,
    })
}

/// Builds a jump on `cond` to `addr`, with the pin field set from the pin operand.
fn pin_jump(cond: Cond, pin: &str, addr: &str, labels: &Labels) -> Result<Instr, String> {
    Ok(Instr::Jmp {
        cond,
        pin: number(pin, MAX_PIN, "pin")? as u8,
        addr: target(addr, labels)?,
    })
}

/// Returns the error for a mnemonic given the wrong operands, quoting the syntax it expects.
fn usage_error(mnemonic: &str) -> String {
    if alu_op(mnemonic).is_some() {
        return format!("expected `{mnemonic} src, dst, rA, rB`");
    }
    match FORMS.iter().find(|(name, _)| *name == mnemonic) {
        Some((_, form)) => format!("expected `{form}`"),
        None => format!("unknown mnemonic {mnemonic:?}"),
    }
}

/// Parses a register name from `r0` to `r7`, ignoring case.
fn register(text: &str) -> Result<u8, String> {
    text.to_ascii_lowercase()
        .strip_prefix('r')
        .and_then(|digits| digits.parse::<u8>().ok())
        .filter(|&reg| usize::from(reg) < NUM_REGS)
        .ok_or_else(|| format!("bad register {text:?}, expected r0..r7"))
}

/// Parses a decimal or `0x` hexadecimal number that is at most `max`. `what` names the field in
/// the error.
fn number(text: &str, max: u32, what: &str) -> Result<u32, String> {
    let lower = text.to_ascii_lowercase();
    let parsed = match lower.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => lower.parse::<u32>(),
    };
    let value = parsed.map_err(|_| format!("bad {what} {text:?}"))?;
    if value <= max {
        Ok(value)
    } else {
        Err(format!("{what} {value} out of range 0..={max}"))
    }
}

/// Parses the level of a WAIT, which is `high` or `low`.
fn level(text: &str) -> Result<bool, String> {
    match text.to_ascii_lowercase().as_str() {
        "high" => Ok(true),
        "low" => Ok(false),
        _ => Err(format!("bad level {text:?}, expected high or low")),
    }
}

/// Looks up `text` in `table`, ignoring case. The error lists the names that the table accepts.
fn named<T: Copy>(table: &[(&str, T)], text: &str, what: &str) -> Result<T, String> {
    let lower = text.to_ascii_lowercase();
    table
        .iter()
        .find(|(name, _)| *name == lower)
        .map(|&(_, value)| value)
        .ok_or_else(|| {
            let names: Vec<&str> = table.iter().map(|&(name, _)| name).collect();
            format!("bad {what} {text:?}, expected {}", names.join(", "))
        })
}

/// Resolves a jump target, which is a label or a literal address below `IMEM_WORDS`.
fn target(text: &str, labels: &Labels) -> Result<u8, String> {
    let address = match labels.get(&text.to_ascii_lowercase()) {
        Some(&address) => address,
        None => number(text, MAX_ADDRESS, "address")? as usize,
    };
    if address < IMEM_WORDS {
        Ok(address as u8)
    } else {
        Err(format!(
            "label {text:?} at address {address} is past the end of instruction memory"
        ))
    }
}

#[cfg(test)]
#[path = "../tests/unit/asm.rs"]
mod tests;
