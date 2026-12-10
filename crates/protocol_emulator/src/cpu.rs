// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models the five-stage pipelined CPU: IF, ID, EX, MEM, WB. One `step` is one clock cycle.
//!
//! Each latch holds the instruction that the *next* stage works on this cycle:
//! `if_id` is decoded in ID, `id_ex` executes in EX, `ex_mem` is driven in MEM and
//! `mem_wb` is written back in WB. Stages read their input latch and write the
//! output latch, so all stages see the state from the start of the cycle.
//!
//! Data memory is behind the `DataMemory` trait. `Cpu<SLICES>` uses `IdealMemory`, where every
//! access completes in its EX cycle. The brick (`crate::brick`) serves accesses from bridge SRAM,
//! which can stall EX for several cycles.

use crate::isa::{
    AluOp, Cond, Dst, IMEM_WORDS, IllegalWord, Instr, MEM_WORDS, NOP_WORD, Src, decode,
};
use crate::slice::Datapath;

/// An illegal instruction reached EX. The machine halts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("illegal instruction 0x{word:04X} at pc 0x{pc:02X}")]
pub struct Trap {
    pub pc: u8,
    pub word: u16,
}

/// Names a program that does not fit in instruction memory, so the machine cannot load it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{words} words, instruction memory holds {capacity}")]
pub struct ProgramTooLong {
    pub words: usize,
    pub capacity: usize,
}

type RegWrite = (u8, u32);

/// Describes a data memory access made in one cycle, which the events output reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Reads word `addr`. `value` is the whole 32-bit word, before the register keeps its low bits.
    Load { addr: u8, value: u32 },
    /// Writes `value` to word `addr`, zero-extended to 32 bits.
    Store { addr: u8, value: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fetched {
    pc: u8,
    word: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decoded {
    pc: u8,
    instr: Result<Instr, IllegalWord>,
}

/// Holds what an instruction leaves for MEM and WB. A bubble leaves nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    /// Holds the register write, which is performed in WB.
    wb: Option<RegWrite>,
    /// Holds the output pin value, which is driven in MEM.
    pin_out: Option<u8>,
}

impl Pending {
    const IDLE: Pending = Pending {
        wb: None,
        pin_out: None,
    };
}

enum Exec {
    Done(Pending),
    /// EX keeps its instruction and IF/ID hold (WAIT not yet satisfied, DLY running).
    Stall,
    /// A taken jump squashes ID and IF, and fetch restarts at the target.
    Taken(u8),
}

/// Selects the direction of the RAM shift for `RamShr` and `RamShl`.
#[derive(Clone, Copy, Debug)]
enum Shift {
    Left,
    Right,
}

impl Shift {
    /// Shifts `value` through the datapath, so bits cross slice boundaries as docs/isa.md section 2
    /// requires.
    const fn apply<const SLICES: usize>(self, dp: &Datapath<SLICES>, value: u32) -> u32 {
        match self {
            Shift::Left => dp.shift_left(value),
            Shift::Right => dp.shift_right(value),
        }
    }
}

/// Serves the data memory accesses of the CPU. An access that is still pending returns `None`,
/// which stalls EX, and the instruction is retried in the next cycle.
pub trait DataMemory {
    /// Performs one access to word `addr`, writing `wdata` if `write` is set. Returns the word that
    /// the access completes with, or `None` while it is pending.
    fn access(&mut self, write: bool, addr: u8, wdata: u32) -> Option<u32>;
}

/// Holds the data memory of the single CPU, in which every access completes in its EX cycle.
#[derive(Clone, Debug)]
pub struct IdealMemory {
    words: [u32; MEM_WORDS],
}

impl IdealMemory {
    /// Returns a memory with every word zero.
    pub const fn new() -> Self {
        Self {
            words: [0; MEM_WORDS],
        }
    }
}

impl Default for IdealMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl DataMemory for IdealMemory {
    fn access(&mut self, write: bool, addr: u8, wdata: u32) -> Option<u32> {
        let word = &mut self.words[addr as usize];
        if write {
            *word = wdata;
        }
        Some(*word)
    }
}

/// Models the five-stage pipeline over `SLICES` bit slices. Each stage register holds what the
/// next stage needs, so one `step` moves every instruction forward together. `M` serves the data
/// memory.
pub struct Cpu<const SLICES: usize, M: DataMemory = IdealMemory> {
    imem: [u16; IMEM_WORDS],
    pc: u8,
    dp: Datapath<SLICES>,
    z: bool,
    c: bool,
    pins_in: u8,
    pins_out: u8,
    if_id: Option<Fetched>,
    id_ex: Option<Decoded>,
    ex_mem: Pending,
    mem_wb: Option<RegWrite>,
    delay_left: Option<u16>,
    cycles: u64,
    trap: Option<Trap>,
    /// Holds the data memory. An access that is pending stalls EX until it completes.
    memory: M,
    /// Holds the pin value that the last cycle drove in MEM, if any.
    out_written: Option<u8>,
    /// Holds the memory access that the last cycle made in EX, if any.
    access: Option<Access>,
}

impl<const SLICES: usize> Default for Cpu<SLICES> {
    /// Returns the CPU at reset, as `new` does, so `Default` and `new` cannot drift apart.
    fn default() -> Self {
        Self::new()
    }
}

impl<const SLICES: usize> Cpu<SLICES> {
    /// Returns a CPU at reset with ideal data memory. Instruction memory holds NOPs and the
    /// pipeline is empty, so the first step fetches address 0.
    pub const fn new() -> Self {
        Self::with_memory(IdealMemory::new())
    }
}

impl<const SLICES: usize, M: DataMemory> Cpu<SLICES, M> {
    /// Returns a CPU at reset that serves its data memory through `memory`.
    pub const fn with_memory(memory: M) -> Self {
        Self {
            imem: [NOP_WORD; IMEM_WORDS],
            pc: 0,
            dp: Datapath::new(),
            z: false,
            c: false,
            pins_in: 0,
            pins_out: 0,
            if_id: None,
            id_ex: None,
            ex_mem: Pending::IDLE,
            mem_wb: None,
            delay_left: None,
            cycles: 0,
            trap: None,
            memory,
            out_written: None,
            access: None,
        }
    }

    /// Returns the data memory.
    pub const fn memory(&self) -> &M {
        &self.memory
    }

    /// Returns the data memory mutably, so the owner of the CPU can serve its accesses.
    pub const fn memory_mut(&mut self) -> &mut M {
        &mut self.memory
    }

    /// Loads `words` at address 0. The rest of instruction memory is NOP.
    pub const fn load(&mut self, words: &[u16]) -> Result<(), ProgramTooLong> {
        if words.len() > IMEM_WORDS {
            return Err(ProgramTooLong {
                words: words.len(),
                capacity: IMEM_WORDS,
            });
        }
        self.imem = [NOP_WORD; IMEM_WORDS];
        let mut i = 0;
        while i < words.len() {
            self.imem[i] = words[i];
            i += 1;
        }
        Ok(())
    }

    /// Sets the input pins. IN, WAIT and JMP sample them in EX, so the caller sets them before
    /// each step.
    pub const fn set_pins_in(&mut self, pins: u8) {
        self.pins_in = pins;
    }

    /// Returns the output pins, which change only when an OUT reaches MEM.
    pub const fn pins_out(&self) -> u8 {
        self.pins_out
    }

    /// Returns the address of the next instruction to be fetched.
    pub const fn pc(&self) -> u8 {
        self.pc
    }

    /// Returns the number of completed cycles. A trapping cycle is not counted, because the trace
    /// stops before it.
    pub const fn cycles(&self) -> u64 {
        self.cycles
    }

    /// Returns the pin value that the last cycle drove in MEM, or `None` if no OUT reached MEM.
    pub const fn last_out(&self) -> Option<u8> {
        self.out_written
    }

    /// Returns the data memory access that the last cycle made in EX, or `None` if it made none.
    pub const fn last_access(&self) -> Option<Access> {
        self.access
    }

    /// Returns register `reg` as one word, so a test can read it without knowing the slice layout.
    pub const fn reg(&self, reg: u8) -> u32 {
        self.dp.read_reg(reg)
    }

    /// Returns Q as one word, so a test can read it without knowing the slice layout.
    pub const fn q(&self) -> u32 {
        self.dp.q()
    }

    /// Returns the flags as `(zero, carry)`, the state that the JMP conditions test.
    pub const fn flags(&self) -> (bool, bool) {
        (self.z, self.c)
    }

    /// Runs `cycles` steps, stopping early at the first trap.
    pub fn run(&mut self, cycles: u64) -> Result<(), Trap> {
        let mut done = 0;
        while done < cycles {
            self.step()?;
            done += 1;
        }
        Ok(())
    }

    /// Runs one clock cycle. Once a trap has halted the machine, every further call returns that
    /// trap.
    pub fn step(&mut self) -> Result<(), Trap> {
        self.out_written = None;
        self.access = None;
        if let Some(trap) = self.trap {
            return Err(trap);
        }
        let (if_id, id_ex, ex_mem) = (self.if_id, self.id_ex, self.ex_mem);

        // WB runs first, so EX below reads the register file with this value already in.
        if let Some((reg, value)) = self.mem_wb {
            self.dp.write_reg(reg, value);
        }
        // MEM drives the output pins and passes the register write on to WB.
        if let Some(pin) = ex_mem.pin_out {
            self.pins_out = pin;
            self.out_written = Some(pin);
        }
        self.mem_wb = ex_mem.wb;

        let exec = match id_ex {
            None => Exec::Done(Pending::IDLE),
            Some(decoded) => match self.execute(decoded, ex_mem) {
                Ok(exec) => exec,
                Err(trap) => {
                    // A trap is precise: the instruction that was in MEM still retires,
                    // because no later cycle will run its WB.
                    if let Some((reg, value)) = self.mem_wb.take() {
                        self.dp.write_reg(reg, value);
                    }
                    self.trap = Some(trap);
                    return Err(trap);
                }
            },
        };

        let (next_ex_mem, next_id_ex, next_if_id, next_pc) = match exec {
            Exec::Done(pending) => (
                pending,
                if_id.map(|f| Decoded {
                    pc: f.pc,
                    instr: decode(f.word),
                }),
                Some(Fetched {
                    pc: self.pc,
                    word: self.imem[self.pc as usize],
                }),
                (self.pc + 1) % IMEM_WORDS as u8,
            ),
            Exec::Stall => (Pending::IDLE, id_ex, if_id, self.pc),
            Exec::Taken(target) => (Pending::IDLE, None, None, target),
        };
        self.ex_mem = next_ex_mem;
        self.id_ex = next_id_ex;
        self.if_id = next_if_id;
        self.pc = next_pc;
        self.cycles += 1;
        Ok(())
    }

    /// Runs the instruction in EX against the current state. The instruction in MEM is passed in
    /// so that operands can be forwarded from it.
    fn execute(&mut self, decoded: Decoded, ex_mem: Pending) -> Result<Exec, Trap> {
        let instr = match decoded.instr {
            Ok(instr) => instr,
            Err(IllegalWord(word)) => {
                return Err(Trap {
                    pc: decoded.pc,
                    word,
                });
            }
        };
        let exec = match instr {
            Instr::Alu { op, src, dst, a, b } => {
                let (r, s) = match src {
                    Src::Aq => (self.operand(a, ex_mem), self.dp.q()),
                    Src::Ab => (self.operand(a, ex_mem), self.operand(b, ex_mem)),
                    Src::Zq => (0, self.dp.q()),
                    Src::Zb => (0, self.operand(b, ex_mem)),
                    Src::Za => (0, self.operand(a, ex_mem)),
                };
                let carry_in = match op {
                    AluOp::Adc | AluOp::Sbc => self.c,
                    AluOp::Sub => true,
                    _ => false,
                };
                let out = self.dp.alu(op, r, s, carry_in);
                let f = out.f;
                self.z = f == 0;
                if let Some(carry) = out.carry {
                    self.c = carry;
                }
                let wb = match dst {
                    Dst::Nop => None,
                    Dst::Q => {
                        self.dp.set_q(f);
                        None
                    }
                    Dst::Ram => Some((b, f)),
                    Dst::RamShr => Some(self.shift_into_ram(f, b, Shift::Right)),
                    Dst::RamShl => Some(self.shift_into_ram(f, b, Shift::Left)),
                };
                Exec::Done(Pending { wb, pin_out: None })
            }
            Instr::Jmp { cond, pin, addr } => {
                if self.condition(cond, pin) {
                    Exec::Taken(addr)
                } else {
                    Exec::Done(Pending::IDLE)
                }
            }
            Instr::Out { reg } => Exec::Done(Pending {
                wb: None,
                pin_out: Some(self.operand(reg, ex_mem) as u8),
            }),
            Instr::In { reg } => Exec::Done(Pending {
                wb: Some((reg, (self.pins_in as u32) & self.dp.mask())),
                pin_out: None,
            }),
            Instr::Wait { high, pin } => {
                if self.pin(pin) == high {
                    Exec::Done(Pending::IDLE)
                } else {
                    Exec::Stall
                }
            }
            Instr::Ldi { reg, imm } => Exec::Done(Pending {
                wb: Some((reg, (imm as u32) & self.dp.mask())),
                pin_out: None,
            }),
            // Written with `map_or` so that `IdealMemory`, which never stalls, leaves no branch
            // that is never taken.
            Instr::Load { reg, addr } => {
                let loaded = self.memory.access(false, addr, 0);
                loaded.map_or(Exec::Stall, |value| {
                    self.access = Some(Access::Load { addr, value });
                    // The register is written now, so an older write to it still waiting in MEM
                    // is dropped. Otherwise that write would land in WB after this load.
                    if matches!(self.mem_wb, Some((older, _)) if older == reg) {
                        self.mem_wb = None;
                    }
                    self.dp.write_reg(reg, value & self.dp.mask());
                    Exec::Done(Pending::IDLE)
                })
            }
            Instr::Store { reg, addr } => {
                let value = self.operand(reg, ex_mem);
                let stored = self.memory.access(true, addr, value);
                stored.map_or(Exec::Stall, |_| {
                    self.access = Some(Access::Store { addr, value });
                    Exec::Done(Pending::IDLE)
                })
            }
            Instr::Dly { cycles } => {
                let left = match self.delay_left {
                    Some(left) => left,
                    None => cycles,
                };
                if left == 0 {
                    self.delay_left = None;
                    Exec::Done(Pending::IDLE)
                } else {
                    self.delay_left = Some(left - 1);
                    Exec::Stall
                }
            }
            Instr::Nop => Exec::Done(Pending::IDLE),
        };
        Ok(exec)
    }

    /// Reads a register operand in EX. The instruction in MEM has its result in
    /// `ex_mem` and is forwarded. Otherwise the register file is read, which already
    /// includes this cycle's WB.
    const fn operand(&self, reg: u8, ex_mem: Pending) -> u32 {
        match ex_mem.wb {
            Some((r, value)) if r == reg => value,
            _ => self.dp.read_reg(reg),
        }
    }

    /// Shifts Q and F by the same amount, as `RamShr` and `RamShl` require. Returns the B write.
    const fn shift_into_ram(&mut self, f: u32, b: u8, shift: Shift) -> RegWrite {
        let q = self.dp.q();
        self.dp.set_q(shift.apply(&self.dp, q));
        (b, shift.apply(&self.dp, f))
    }

    /// Returns whether pin `pin` is high in pins_in, which WAIT and JMP sample in EX.
    const fn pin(&self, pin: u8) -> bool {
        (self.pins_in >> pin) & 1 == 1
    }

    /// Evaluates a JMP condition against the flags and the pins sampled in EX.
    const fn condition(&self, cond: Cond, pin: u8) -> bool {
        match cond {
            Cond::Always => true,
            Cond::Zero => self.z,
            Cond::NotZero => !self.z,
            Cond::Carry => self.c,
            Cond::NotCarry => !self.c,
            Cond::PinHigh => self.pin(pin),
            Cond::PinLow => !self.pin(pin),
        }
    }
}
