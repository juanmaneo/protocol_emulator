// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use protocol_emulator::cpu::{Access, Cpu, Trap};
use protocol_emulator::isa::{AluOp, Cond, Dst, IMEM_WORDS, Instr, Src};
use testkit::loaded_cpu;

/// Holds a program that leaves Z=1 and C=0, so a jump test can depend on Z alone.
const ZERO_FLAG: [Instr; 1] = [Instr::Alu {
    op: AluOp::Add,
    src: Src::Za,
    dst: Dst::Nop,
    a: 0,
    b: 0,
}];

/// Holds a program that leaves Z=1 and C=1, computed as 0xFF + 1, so the carry tests start with
/// C set.
const CARRY_FLAG: [Instr; 3] = [
    Instr::Ldi { reg: 1, imm: 0xFF },
    Instr::Ldi { reg: 2, imm: 0x01 },
    Instr::Alu {
        op: AluOp::Add,
        src: Src::Ab,
        dst: Dst::Nop,
        a: 1,
        b: 2,
    },
];

/// Returns a CPU with `program` loaded, so each test lists only the instructions it needs.
fn cpu_with(program: &[Instr]) -> Cpu<2> {
    let words: Vec<u16> = program.iter().copied().map(word).collect();
    loaded_cpu(&words)
}

/// Encodes a test instruction. The instructions in these tests always fit their fields.
fn word(instr: Instr) -> u16 {
    instr.encode().expect("test instructions fit their fields")
}

/// Runs `n` cycles, and a trap fails the test, because no test here expects one.
fn steps(cpu: &mut Cpu<2>, n: usize) {
    for _ in 0..n {
        cpu.step().expect("no trap expected");
    }
}

/// Runs `n` cycles and returns the memory accesses they made, in order.
fn accesses<const SLICES: usize>(cpu: &mut Cpu<SLICES>, n: usize) -> Vec<Access> {
    (0..n)
        .filter_map(|_| {
            cpu.step().expect("no trap expected");
            cpu.last_access()
        })
        .collect()
}

/// Returns the output pins after `cycles` cycles with `pins_in` on the input, so a test checks the
/// pins without building a trace.
fn pins_after(program: &[Instr], pins_in: u8, cycles: usize) -> u8 {
    let mut cpu = cpu_with(program);
    cpu.set_pins_in(pins_in);
    steps(&mut cpu, cycles);
    cpu.pins_out()
}

/// Runs `setup`, then a conditional jump. Outputs 0x22 if the jump is taken and 0x11
/// if it falls through, then halts in a self-loop.
fn branch_outcome(setup: &[Instr], cond: Cond, pin: u8, pins_in: u8) -> u8 {
    let base = setup.len() as u8;
    let mut program = setup.to_vec();
    program.extend([
        Instr::Jmp {
            cond,
            pin,
            addr: base + 4,
        },
        Instr::Ldi { reg: 1, imm: 0x11 },
        Instr::Out { reg: 1 },
        Instr::Jmp {
            cond: Cond::Always,
            pin: 0,
            addr: base + 3,
        },
        Instr::Ldi { reg: 1, imm: 0x22 },
        Instr::Out { reg: 1 },
        Instr::Jmp {
            cond: Cond::Always,
            pin: 0,
            addr: base + 6,
        },
    ]);
    pins_after(&program, pins_in, 40)
}

#[test]
fn alu_result_is_forwarded_from_mem_stage() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 5 },
        Instr::Ldi { reg: 2, imm: 7 },
        Instr::Alu {
            op: AluOp::Add,
            src: Src::Ab,
            dst: Dst::Ram,
            a: 1,
            b: 2,
        },
        Instr::Out { reg: 2 },
    ]);
    steps(&mut cpu, 7);
    assert_eq!(cpu.reg(2), 12);
    assert_eq!(cpu.pins_out(), 12);
}

#[test]
fn toggle_example_has_period_15() {
    let mut cpu = loaded_cpu(&testkit::program("toggle"));
    let mut edges = Vec::new();
    let mut prev = 0;
    for _ in 0..100 {
        cpu.step().expect("no trap expected");
        let pin = cpu.pins_out() & 1;
        if pin == 1 && prev == 0 {
            edges.push(cpu.cycles());
        }
        prev = pin;
    }
    assert!(edges.len() >= 4, "edges: {edges:?}");
    for pair in edges.windows(2) {
        assert_eq!(pair[1] - pair[0], 15, "edges: {edges:?}");
    }
}

#[test]
fn wait_stalls_until_pin_is_high() {
    let mut cpu = cpu_with(&[
        Instr::Wait { high: true, pin: 0 },
        Instr::Ldi { reg: 1, imm: 9 },
        Instr::Out { reg: 1 },
    ]);
    steps(&mut cpu, 20);
    assert_eq!(cpu.pins_out(), 0);

    cpu.set_pins_in(1);
    steps(&mut cpu, 10);
    assert_eq!(cpu.pins_out(), 9);
}

#[test]
fn in_loads_pins_into_register() {
    let mut cpu = cpu_with(&[Instr::In { reg: 4 }, Instr::Out { reg: 4 }]);
    cpu.set_pins_in(0xA5);
    steps(&mut cpu, 6);
    assert_eq!(cpu.reg(4), 0xA5);
    assert_eq!(cpu.pins_out(), 0xA5);
}

#[test]
fn shifts_move_f_and_q_through_the_slices() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 0x81 },
        Instr::Alu {
            op: AluOp::Add,
            src: Src::Za,
            dst: Dst::Q,
            a: 1,
            b: 0,
        },
        Instr::Alu {
            op: AluOp::Add,
            src: Src::Za,
            dst: Dst::RamShr,
            a: 1,
            b: 2,
        },
        Instr::Alu {
            op: AluOp::Add,
            src: Src::Za,
            dst: Dst::RamShl,
            a: 1,
            b: 3,
        },
    ]);
    steps(&mut cpu, 10);
    assert_eq!(cpu.reg(2), 0x40);
    assert_eq!(cpu.reg(3), 0x02);
    assert_eq!(cpu.q(), 0x80);
}

#[test]
fn operand_sources_select_r_and_s() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 0x21 },
        // Loads Q from R1, so the sources that read Q below see a known value.
        Instr::Alu {
            op: AluOp::Add,
            src: Src::Za,
            dst: Dst::Q,
            a: 1,
            b: 0,
        },
        // Aq must read Q as S, so R2 holds R1 twice, which shows Q was the second operand.
        Instr::Alu {
            op: AluOp::Add,
            src: Src::Aq,
            dst: Dst::Ram,
            a: 1,
            b: 2,
        },
        // Zq must take S from Q with R zero, so R3 is the negation of Q.
        Instr::Alu {
            op: AluOp::Sub,
            src: Src::Zq,
            dst: Dst::Ram,
            a: 0,
            b: 3,
        },
        Instr::Ldi { reg: 4, imm: 5 },
        // Zb must take S from B, which is R4 here, so R4 is the negation of its own value.
        Instr::Alu {
            op: AluOp::Sub,
            src: Src::Zb,
            dst: Dst::Ram,
            a: 0,
            b: 4,
        },
    ]);
    steps(&mut cpu, 14);
    assert_eq!(cpu.q(), 0x21);
    assert_eq!(cpu.reg(2), 0x42);
    assert_eq!(cpu.reg(3), 0xDF);
    assert_eq!(cpu.reg(4), 0xFB);
}

#[test]
fn nop_destination_updates_flags_only() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 5 },
        Instr::Ldi { reg: 2, imm: 5 },
        Instr::Alu {
            op: AluOp::Sub,
            src: Src::Ab,
            dst: Dst::Nop,
            a: 1,
            b: 2,
        },
    ]);
    steps(&mut cpu, 8);
    assert_eq!(cpu.reg(2), 5);
    assert_eq!(cpu.flags(), (true, true));
}

#[test]
fn adc_and_sbc_consume_the_carry() {
    let mut program = CARRY_FLAG.to_vec();
    program.extend([
        // Adc adds the carry that 0xFF + 1 left behind, so R3 becomes 0x10 + 1.
        Instr::Ldi { reg: 3, imm: 0x10 },
        Instr::Alu {
            op: AluOp::Adc,
            src: Src::Zb,
            dst: Dst::Ram,
            a: 0,
            b: 3,
        },
        // Sbc with C clear subtracts R2 and one more, which leaves no borrow, so C becomes 1.
        Instr::Alu {
            op: AluOp::Sbc,
            src: Src::Ab,
            dst: Dst::Ram,
            a: 3,
            b: 2,
        },
    ]);
    let mut cpu = cpu_with(&program);
    steps(&mut cpu, 12);
    assert_eq!(cpu.reg(3), 0x11);
    assert_eq!(cpu.reg(2), 0x0F);
    assert_eq!(cpu.flags(), (false, true));
}

#[test]
fn logic_ops_leave_carry_unchanged() {
    let mut program = CARRY_FLAG.to_vec();
    program.push(Instr::Alu {
        op: AluOp::Xor,
        src: Src::Ab,
        dst: Dst::Nop,
        a: 1,
        b: 2,
    });
    assert_eq!(branch_outcome(&program, Cond::Carry, 0, 0), 0x22);
    assert_eq!(branch_outcome(&program, Cond::NotZero, 0, 0), 0x22);
}

#[test]
fn zero_and_carry_flags_select_jump_direction() {
    assert_eq!(branch_outcome(&[], Cond::Zero, 0, 0), 0x11);
    assert_eq!(branch_outcome(&ZERO_FLAG, Cond::Zero, 0, 0), 0x22);
    assert_eq!(branch_outcome(&[], Cond::NotZero, 0, 0), 0x22);
    assert_eq!(branch_outcome(&ZERO_FLAG, Cond::NotZero, 0, 0), 0x11);
    assert_eq!(branch_outcome(&[], Cond::Carry, 0, 0), 0x11);
    assert_eq!(branch_outcome(&CARRY_FLAG, Cond::Carry, 0, 0), 0x22);
    assert_eq!(branch_outcome(&[], Cond::NotCarry, 0, 0), 0x22);
    assert_eq!(branch_outcome(&CARRY_FLAG, Cond::NotCarry, 0, 0), 0x11);
}

#[test]
fn pin_conditions_select_jump_direction() {
    assert_eq!(branch_outcome(&[], Cond::PinHigh, 3, 0x08), 0x22);
    assert_eq!(branch_outcome(&[], Cond::PinHigh, 3, 0x00), 0x11);
    assert_eq!(branch_outcome(&[], Cond::PinLow, 3, 0x00), 0x22);
    assert_eq!(branch_outcome(&[], Cond::PinLow, 3, 0x08), 0x11);
    assert_eq!(branch_outcome(&[], Cond::Always, 0, 0), 0x22);
}

#[test]
fn taken_jump_skips_instructions_on_zero_flag() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 3 },
        Instr::Alu {
            op: AluOp::Sub,
            src: Src::Ab,
            dst: Dst::Ram,
            a: 1,
            b: 1,
        },
        Instr::Jmp {
            cond: Cond::Zero,
            pin: 0,
            addr: 5,
        },
        Instr::Ldi { reg: 2, imm: 0xEE },
        Instr::Nop,
        Instr::Ldi { reg: 4, imm: 0x55 },
        Instr::Out { reg: 4 },
    ]);
    steps(&mut cpu, 12);
    assert_eq!(cpu.pins_out(), 0x55);
    assert_eq!(cpu.reg(2), 0);
    assert_eq!(cpu.reg(1), 0);
}

#[test]
fn memory_starts_zeroed() {
    let mut cpu = cpu_with(&[Instr::Load { reg: 1, addr: 9 }, Instr::Out { reg: 1 }]);
    assert_eq!(accesses(&mut cpu, 8), [Access::Load { addr: 9, value: 0 }]);
    assert_eq!(cpu.reg(1), 0);
    assert_eq!(cpu.pins_out(), 0);
}

#[test]
fn store_is_forwarded_from_mem_and_loaded_back() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 0x5A },
        Instr::Store { reg: 1, addr: 3 },
        Instr::Load { reg: 2, addr: 3 },
        Instr::Out { reg: 2 },
    ]);
    assert_eq!(
        accesses(&mut cpu, 8),
        [
            Access::Store {
                addr: 3,
                value: 0x5A
            },
            Access::Load {
                addr: 3,
                value: 0x5A
            },
        ]
    );
    assert_eq!(cpu.pins_out(), 0x5A);
}

#[test]
fn load_wins_over_an_ldi_still_in_mem_to_the_same_register() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 0x5A },
        Instr::Store { reg: 1, addr: 3 },
        Instr::Ldi { reg: 3, imm: 0x11 },
        Instr::Load { reg: 3, addr: 3 },
        Instr::Out { reg: 3 },
    ]);
    steps(&mut cpu, 10);
    assert_eq!(cpu.reg(3), 0x5A);
    assert_eq!(cpu.pins_out(), 0x5A);
}

#[test]
fn ldi_after_a_load_to_the_same_register_wins() {
    let mut cpu = cpu_with(&[
        Instr::Ldi { reg: 1, imm: 0x5A },
        Instr::Store { reg: 1, addr: 3 },
        Instr::Load { reg: 3, addr: 3 },
        Instr::Ldi { reg: 3, imm: 0x11 },
        Instr::Out { reg: 3 },
    ]);
    steps(&mut cpu, 10);
    assert_eq!(cpu.reg(3), 0x11);
    assert_eq!(cpu.pins_out(), 0x11);
}

#[test]
fn out_event_is_reported_in_the_cycle_it_reaches_mem() {
    let mut cpu = cpu_with(&[Instr::Ldi { reg: 1, imm: 7 }, Instr::Out { reg: 1 }]);
    let outs: Vec<u8> = (0..8)
        .filter_map(|_| {
            cpu.step().expect("no trap expected");
            cpu.last_out()
        })
        .collect();
    assert_eq!(outs, [7]);
}

#[test]
fn illegal_instruction_traps_at_fetch_address() {
    let mut cpu = loaded_cpu(&[0x8E00]);
    let trap = (0..5)
        .find_map(|_| cpu.step().err())
        .expect("trap within 5 cycles");
    assert_eq!(
        trap,
        Trap {
            pc: 0,
            word: 0x8E00
        }
    );
    assert_eq!(cpu.step(), Err(trap), "machine stays halted");
}

#[test]
fn older_instructions_retire_before_trap() {
    let mut cpu = loaded_cpu(&[
        word(Instr::Ldi { reg: 1, imm: 6 }),
        word(Instr::Out { reg: 1 }),
        word(Instr::Ldi { reg: 3, imm: 9 }),
        0x8E00,
    ]);
    let trap = (0..10)
        .find_map(|_| cpu.step().err())
        .expect("trap expected");
    assert_eq!(trap.pc, 3);
    assert_eq!(cpu.pins_out(), 6);
    assert_eq!(cpu.reg(1), 6);
    assert_eq!(cpu.reg(3), 9);
}

#[test]
fn run_executes_cycles_and_reports_the_trap() {
    let mut cpu = loaded_cpu(&[0xE000, 0x8E00]);
    assert_eq!(cpu.run(2), Ok(()));
    assert_eq!(cpu.cycles(), 2);
    assert_eq!(cpu.pc(), 2);
    assert_eq!(
        cpu.run(10),
        Err(Trap {
            pc: 1,
            word: 0x8E00
        })
    );
}

#[test]
fn trap_message_names_word_and_address() {
    let trap = Trap {
        pc: 4,
        word: 0x8E00,
    };
    assert_eq!(trap.to_string(), "illegal instruction 0x8E00 at pc 0x04");
}

#[test]
fn default_cpu_starts_in_reset_state() {
    let cpu = Cpu::<2>::default();
    assert_eq!((cpu.pc(), cpu.cycles()), (0, 0));
    assert_eq!(cpu.flags(), (false, false));
}

#[test]
fn load_rejects_oversized_program() {
    let mut cpu = Cpu::<2>::new();
    let error = cpu
        .load(&[0; IMEM_WORDS + 1])
        .expect_err("65 words do not fit");
    assert_eq!(error.words, IMEM_WORDS + 1);
    assert_eq!(error.capacity, IMEM_WORDS);
}
