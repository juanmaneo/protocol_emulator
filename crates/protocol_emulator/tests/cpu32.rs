// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the 32-bit CPU, `Cpu<8>`: four 8-bit tiny CPUs that share one fetch block. Each program
//! is assembly source, so a test states the arithmetic it relies on. Carries and shifts must cross
//! the byte links at bits 7/8, 15/16 and 23/24, and the zero flag must cover all 32 bits.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use protocol_emulator::asm::assemble;
use protocol_emulator::cpu::{Access, Cpu, Trap};
use testkit::program;

/// Holds the cycles a program runs before its state is checked. Every program here is shorter than
/// the 64-word instruction memory and ends in a self-loop, so its state settles well before this.
const SETTLE: u64 = 200;
/// Holds the self-loop that ends a program, so its final state holds.
const HALT: &str = "halt: jmp halt\n";

/// Assembles `source` into instruction words, which fails the test if the source has an error.
fn assemble_words(source: &str) -> Vec<u16> {
    assemble(source)
        .expect("test program assembles")
        .iter()
        .map(|item| item.word)
        .collect()
}

/// Runs `source` followed by `HALT` on the 32-bit CPU, and returns the CPU once it has settled.
fn run32(source: &str, pins_in: u8) -> Cpu<8> {
    let mut cpu = Cpu::<8>::new();
    cpu.load(&assemble_words(&format!("{source}{HALT}")))
        .expect("program fits instruction memory");
    cpu.set_pins_in(pins_in);
    cpu.run(SETTLE).expect("no trap expected");
    cpu
}

/// Returns the source that leaves R2 = 2^k - 1, so a carry can start at bit 0 and end at bit k. It
/// writes 0 - 1 to R2, then shifts right 32 - k times.
fn ones(k: usize) -> String {
    let shifts = "add za, shr, r2, r2\n".repeat(32 - k);
    format!("ldi r2, 1\nsub zb, ram, r0, r2\n{shifts}")
}

/// Returns the source that leaves R1 = 2^k, computed as (2^k - 1) + 1, so the carry ripples through
/// every bit below k. At k = 32 the sum wraps to 0 and sets C.
fn ones_plus_one(k: usize) -> String {
    let setup = ones(k);
    format!("{setup}ldi r1, 1\nadd ab, ram, r2, r1\n")
}

/// Runs `setup`, then a conditional jump with mnemonic `jump`, and returns the output pins once the
/// program settles: 0x22 if the jump is taken and 0x11 if it falls through.
fn branch_pins(setup: &str, jump: &str) -> u8 {
    let source = format!(
        "{setup}{jump} taken\n\
         ldi r3, 0x11\n\
         out r3\n\
         jmp done\n\
         taken: ldi r3, 0x22\n\
         out r3\n\
         done: jmp done\n"
    );
    run32(&source, 0).pins_out()
}

/// Runs `words` for `cycles` cycles with `pins_in` on the input, and returns `(pc, pins_out)` after
/// each cycle. Comparing two widths with this checks control flow and the pins, cycle by cycle.
fn pc_and_pins<const SLICES: usize>(words: &[u16], pins_in: u8, cycles: usize) -> Vec<(u8, u8)> {
    let mut cpu = Cpu::<SLICES>::new();
    cpu.load(words).expect("program fits instruction memory");
    cpu.set_pins_in(pins_in);
    (0..cycles)
        .map(|_| {
            cpu.step().expect("no trap expected");
            (cpu.pc(), cpu.pins_out())
        })
        .collect()
}

#[test]
fn reset_state_is_zero() {
    let cpu = Cpu::<8>::new();
    assert_eq!((cpu.pc(), cpu.pins_out(), cpu.cycles()), (0, 0, 0));
    assert_eq!((cpu.flags(), cpu.q()), ((false, false), 0));
    for reg in 0..8 {
        assert_eq!(cpu.reg(reg), 0, "R{reg}");
    }
}

#[test]
fn carry_crosses_all_three_byte_links() {
    // The carry leaves bits 7, 15 and 23 in turn, so it crosses the links L1 to L3.
    let cpu = run32(&ones_plus_one(24), 0);
    assert_eq!(cpu.reg(1), 0x0100_0000);
    assert_eq!(cpu.flags(), (false, false));
}

#[test]
fn carry_out_of_bit_thirty_one_sets_c_and_z() {
    let cpu = run32(&ones_plus_one(32), 0);
    assert_eq!(cpu.reg(1), 0);
    assert_eq!(cpu.flags(), (true, true));
}

#[test]
fn single_bit_carry_crosses_each_link() {
    // A lone bit at 7 moves up by `shifts` places, then doubles. Its carry leaves bit 7, 15 or 23
    // and crosses the link above it. From bit 31 the carry leaves the word, so R1 = 0 with C set.
    let cases: [(usize, u32, (bool, bool)); 4] = [
        (0, 0x100, (false, false)),
        (8, 0x1_0000, (false, false)),
        (16, 0x100_0000, (false, false)),
        (24, 0, (true, true)),
    ];
    for (shifts, value, flags) in cases {
        let shl = "add za, shl, r1, r1\n".repeat(shifts);
        let cpu = run32(&format!("ldi r1, 0x80\n{shl}add ab, ram, r1, r1\n"), 0);
        assert_eq!((cpu.reg(1), cpu.flags()), (value, flags), "shifts {shifts}");
    }
}

#[test]
fn subtraction_borrows_across_the_byte_links() {
    // R2 = 0x00FF_FFFF and R1 = 0x0100_0000, so R2 - R1 borrows through every link.
    let cpu = run32(&format!("{}sub ab, ram, r2, r1\n", ones_plus_one(24)), 0);
    assert_eq!(cpu.reg(1), 0xFFFF_FFFF);
    assert_eq!(cpu.flags(), (false, false));

    // R1 - R2 = 1 with no borrow, so C is set.
    let cpu = run32(&format!("{}sub ab, ram, r1, r2\n", ones_plus_one(24)), 0);
    assert_eq!(cpu.reg(2), 1);
    assert_eq!(cpu.flags(), (false, true));
}

#[test]
fn shift_left_walks_through_all_thirty_two_bits() {
    for shifts in 0..=32 {
        let shl = "add za, shl, r1, r1\n".repeat(shifts);
        let cpu = run32(&format!("ldi r1, 1\n{shl}"), 0);
        assert_eq!(cpu.reg(1), (1u64 << shifts) as u32, "shifts {shifts}");
        assert_eq!(cpu.flags(), (false, false), "shifts {shifts}");
    }
}

#[test]
fn shift_right_walks_through_all_thirty_two_bits() {
    // Bit 7 is moved up to bit 31 first, then shifted down one place at a time.
    let shl = "add za, shl, r1, r1\n".repeat(24);
    for shifts in 0..=32 {
        let shr = "add za, shr, r1, r1\n".repeat(shifts);
        let cpu = run32(&format!("ldi r1, 0x80\n{shl}{shr}"), 0);
        assert_eq!(
            cpu.reg(1),
            (0x8000_0000u64 >> shifts) as u32,
            "shifts {shifts}"
        );
    }
}

#[test]
fn q_holds_the_full_word_and_shifts_across_bytes() {
    let cpu = run32("ldi r1, 0x80\nadd za, q, r1, r0\n", 0);
    assert_eq!(cpu.q(), 0x80);

    // The 0x80 in Q moves up 17 places to bit 24, then one place back down. Each shift writes
    // F to R7, and F is zero because S is R0, so R7 stays zero.
    let shl = "add za, shl, r0, r7\n".repeat(17);
    let cpu = run32(
        &format!("ldi r1, 0x80\nadd za, q, r1, r0\n{shl}add za, shr, r0, r7\n"),
        0,
    );
    assert_eq!((cpu.q(), cpu.reg(7)), (0x0080_0000, 0));
}

#[test]
fn zero_flag_covers_all_thirty_two_bits() {
    // R1 = 0x100 has a zero low byte, but the 32-bit result is not zero, so JZ falls through.
    assert_eq!(
        branch_pins("ldi r1, 0x80\nadd ab, ram, r1, r1\n", "jz"),
        0x11
    );
    // A zero result sets Z, so JZ is taken.
    assert_eq!(branch_pins("add ab, nop, r0, r0\n", "jz"), 0x22);
    // R1 = 2^24 has zeros in its three low bytes, so only the top byte keeps Z clear.
    let shl = "add za, shl, r1, r1\n".repeat(24);
    let setup = format!("ldi r1, 1\n{shl}add ab, nop, r1, r0\n");
    assert_eq!(branch_pins(&setup, "jz"), 0x11);
}

#[test]
fn carry_steers_jumps_at_thirty_two_bits() {
    assert_eq!(branch_pins(&ones_plus_one(24), "jc"), 0x11);
    assert_eq!(branch_pins(&ones_plus_one(32), "jc"), 0x22);
}

#[test]
fn multi_word_add_carries_into_the_high_word() {
    // The 64-bit sum (R2:R1) + (R3:R4) = 0x0000_0000_FFFF_FFFF + 1 leaves 0x0000_0001_0000_0000 in
    // R3:R4. The carry out of the low word reaches the high word through ADC.
    let cpu = run32(
        "ldi r1, 1\n\
         sub zb, ram, r0, r1\n\
         ldi r2, 0\n\
         ldi r3, 0\n\
         ldi r4, 1\n\
         add ab, ram, r1, r4\n\
         adc ab, ram, r2, r3\n",
        0,
    );
    assert_eq!((cpu.reg(3), cpu.reg(4)), (1, 0));
    assert_eq!(cpu.flags(), (false, false));
}

#[test]
fn in_and_ldi_zero_extend_the_upper_bytes() {
    // R1 starts as all ones, so the test fails if IN leaves the upper bytes alone or sign-extends.
    let cpu = run32(
        "ldi r2, 1\nsub zb, ram, r0, r2\nadd za, ram, r2, r1\nin r1\n",
        0xA5,
    );
    assert_eq!(cpu.reg(1), 0xA5);

    // R2 starts as all ones, so LDI must clear the upper bytes.
    let cpu = run32("ldi r2, 1\nsub zb, ram, r0, r2\nldi r2, 0x5A\n", 0);
    assert_eq!(cpu.reg(2), 0x5A);
}

#[test]
fn out_drives_only_bits_seven_to_zero() {
    // R2 = 0xFFFF_FF01, but the pins show only its low byte.
    let cpu = run32(
        "ldi r1, 1\nsub zb, ram, r0, r1\nldi r2, 0xFE\nsub ab, ram, r1, r2\nout r2\n",
        0,
    );
    assert_eq!((cpu.reg(2), cpu.pins_out()), (0xFFFF_FF01, 0x01));

    // R1 = 0x100: bit 8 is set, but the pins read only bits 7:0, so they show 0.
    let cpu = run32("ldi r1, 0x80\nadd ab, ram, r1, r1\nout r1\n", 0);
    assert_eq!((cpu.reg(1), cpu.pins_out()), (0x100, 0x00));
}

#[test]
fn toggle_example_is_the_same_at_both_widths() {
    let words = program("toggle");
    assert_eq!(
        pc_and_pins::<8>(&words, 0, 100),
        pc_and_pins::<2>(&words, 0, 100)
    );
}

#[test]
fn carry_example_differs_only_where_the_carry_leaves_eight_bits() {
    // carry.asm adds 0x01FF + 1. At two slices the carry out of bit 7 is C, so the high byte
    // becomes 0x02. At 32 bits the same carry lands in bit 8, and C is clear, so the high byte
    // stays 0x01.
    let words = program("carry");
    let narrow = pc_and_pins::<2>(&words, 0, 12);
    let wide = pc_and_pins::<8>(&words, 0, 12);
    assert_eq!(narrow[..10], wide[..10]);
    assert_eq!(narrow[10..], [(0, 0x02), (1, 0x02)]);
    assert_eq!(wide[10..], [(0, 0x01), (1, 0x01)]);
}

#[test]
fn memory_words_keep_all_thirty_two_bits() {
    // R1 = 0xFF + 0xFF = 0x1FE, which needs bit 8. The store and the load keep the whole word.
    let source = "ldi r1, 0xFF\nadd ab, ram, r1, r1\nst r1, 10\nld r4, 10\n";
    let mut cpu = Cpu::<8>::new();
    cpu.load(&assemble_words(&format!("{source}{HALT}")))
        .expect("program fits instruction memory");
    let events: Vec<Access> = (0..SETTLE)
        .filter_map(|_| {
            cpu.step().expect("no trap expected");
            cpu.last_access()
        })
        .collect();
    assert_eq!(
        events,
        [
            Access::Store {
                addr: 10,
                value: 0x1FE
            },
            Access::Load {
                addr: 10,
                value: 0x1FE
            },
        ]
    );
    assert_eq!(cpu.reg(4), 0x1FE);
}

#[test]
fn trap_stops_the_wide_cpu_at_the_same_place() {
    let mut cpu = Cpu::<8>::new();
    cpu.load(&program("trap"))
        .expect("program fits instruction memory");
    assert_eq!(
        cpu.run(10),
        Err(Trap {
            pc: 4,
            word: 0x8E00
        })
    );
    assert_eq!((cpu.cycles(), cpu.pins_out()), (6, 5));
}
