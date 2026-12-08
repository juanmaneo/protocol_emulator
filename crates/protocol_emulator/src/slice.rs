// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models the bit-sliced register file and ALU.
//!
//! The datapath is `SLICES` slices of 4 bits. Slice `k` holds bits `4k..4k+4` of every
//! register and of Q, and has its own 4-bit ALU. The carry ripples from slice 0 upwards,
//! like cascaded 4-bit ALU slices in the AM2901 family. The slice count is a const
//! generic, so a count outside `1..=MAX_SLICES` does not compile. Eight slices make the 32-bit
//! CPU: four 8-bit tiny CPUs of two slices each.

use crate::isa::{AluOp, NUM_REGS};

/// Sets the width of one slice in bits.
pub const SLICE_BITS: u32 = 4;
/// Sets the largest slice count the datapath is built for. Eight slices fill the 32 bits of a
/// `u32` word.
pub const MAX_SLICES: usize = 8;

/// Selects the four bits that one slice holds.
const NIBBLE_MASK: u32 = (1 << SLICE_BITS) - 1;

/// Holds one slice: its nibble of every register and of Q.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slice {
    ram: [u8; NUM_REGS],
    q: u8,
}

/// Holds the reset value of a slice, so a new datapath starts with every register zeroed.
const EMPTY_SLICE: Slice = Slice {
    ram: [0; NUM_REGS],
    q: 0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Holds the result of one ALU operation over the whole word, with the carry it produces.
pub struct AluOut {
    pub f: u32,
    /// Holds the carry out of the top slice. It is `None` for logic operations, which leave C
    /// unchanged.
    pub carry: Option<bool>,
}

/// Models the register file and Q of `SLICES` slices, each with its own 4-bit ALU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Datapath<const SLICES: usize> {
    slices: [Slice; SLICES],
}

/// Returns the nibble of `value` that slice `slice` holds, so each slice sees only its own bits.
const fn nibble(value: u32, slice: usize) -> u32 {
    (value >> (SLICE_BITS * slice as u32)) & NIBBLE_MASK
}

/// Models one 4-bit ALU slice. Returns `(result nibble, carry out)`. Logic operations pass the
/// carry through unchanged.
const fn slice_alu(op: AluOp, r: u32, s: u32, carry_in: bool) -> (u32, bool) {
    match op {
        AluOp::Add | AluOp::Adc | AluOp::Sub | AluOp::Sbc => {
            let sum = r + s + carry_in as u32;
            (sum & NIBBLE_MASK, sum > NIBBLE_MASK)
        }
        AluOp::And => (r & s, carry_in),
        AluOp::Or => (r | s, carry_in),
        AluOp::Xor => (r ^ s, carry_in),
        AluOp::Andn => (r & !s & NIBBLE_MASK, carry_in),
    }
}

impl<const SLICES: usize> Default for Datapath<SLICES> {
    /// Returns the datapath at reset, as `new` does, so `Default` and `new` cannot drift apart.
    fn default() -> Self {
        Self::new()
    }
}

impl<const SLICES: usize> Datapath<SLICES> {
    /// Returns a datapath with every register and Q zeroed. The slice count is checked at compile
    /// time, so an out-of-range count does not build.
    pub const fn new() -> Self {
        const {
            assert!(
                SLICES >= 1 && SLICES <= MAX_SLICES,
                "slices must be in 1..=8"
            )
        };
        Self {
            slices: [EMPTY_SLICE; SLICES],
        }
    }

    /// Returns the width of the datapath in bits, which is four bits for each slice.
    pub const fn width(&self) -> u32 {
        SLICE_BITS * SLICES as u32
    }

    /// Returns the mask of `width()` bits, which keeps a result inside the datapath. It is built
    /// by shifting down from all ones, because `1 << 32` overflows at the full 32-bit width.
    pub const fn mask(&self) -> u32 {
        u32::MAX >> (u32::BITS - self.width())
    }

    /// Returns register `reg` as one word, with each slice's nibble in its place.
    pub const fn read_reg(&self, reg: u8) -> u32 {
        let mut value = 0;
        let mut k = 0;
        while k < SLICES {
            value |= (self.slices[k].ram[reg as usize] as u32) << (SLICE_BITS * k as u32);
            k += 1;
        }
        value
    }

    /// Stores each nibble of `value` in the matching slice. Bits above the width are dropped.
    pub const fn write_reg(&mut self, reg: u8, value: u32) {
        let mut k = 0;
        while k < SLICES {
            self.slices[k].ram[reg as usize] = nibble(value, k) as u8;
            k += 1;
        }
    }

    /// Returns Q as one word, so the shifts and the ALU see the full width.
    pub const fn q(&self) -> u32 {
        let mut value = 0;
        let mut k = 0;
        while k < SLICES {
            value |= (self.slices[k].q as u32) << (SLICE_BITS * k as u32);
            k += 1;
        }
        value
    }

    /// Stores `value` as Q, split across the slices.
    pub const fn set_q(&mut self, value: u32) {
        let mut k = 0;
        while k < SLICES {
            self.slices[k].q = nibble(value, k) as u8;
            k += 1;
        }
    }

    /// Shifts the word left by one. Slice `k` receives the top bit of slice `k-1`, and the bottom
    /// slice receives 0.
    pub const fn shift_left(&self, value: u32) -> u32 {
        (value << 1) & self.mask()
    }

    /// Shifts the word right by one. Slice `k` receives the bottom bit of slice `k+1`, and the top
    /// slice receives 0.
    pub const fn shift_right(&self, value: u32) -> u32 {
        value >> 1
    }

    /// Computes `op(r, s)` with `carry_in` entering slice 0. For subtraction the S
    /// operand is inverted, so `Sub` is `r + ~s + 1` (callers pass `carry_in = true`).
    pub const fn alu(&self, op: AluOp, r: u32, s: u32, carry_in: bool) -> AluOut {
        let s = if matches!(op, AluOp::Sub | AluOp::Sbc) {
            !s & self.mask()
        } else {
            s
        };
        let mut carry = carry_in;
        let mut f = 0;
        let mut k = 0;
        while k < SLICES {
            let (nib, carry_out) = slice_alu(op, nibble(r, k), nibble(s, k), carry);
            f |= nib << (SLICE_BITS * k as u32);
            carry = carry_out;
            k += 1;
        }
        AluOut {
            f,
            carry: if op.is_arithmetic() {
                Some(carry)
            } else {
                None
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Computes the expected result and carry of `op` on one 8-bit word with plain integers, so the
    /// sliced ALU is checked against code that does not slice.
    fn reference(op: AluOp, r: u32, s: u32, cin: u32) -> (u32, Option<bool>) {
        match op {
            AluOp::Add | AluOp::Adc => {
                let t = r + s + cin;
                (t & 0xFF, Some(t > 0xFF))
            }
            AluOp::Sub | AluOp::Sbc => {
                let borrow = 1 - cin;
                let t = r as i32 - s as i32 - borrow as i32;
                (t.rem_euclid(256) as u32, Some(r >= s + borrow))
            }
            AluOp::And => (r & s, None),
            AluOp::Or => (r | s, None),
            AluOp::Xor => (r ^ s, None),
            AluOp::Andn => (r & !s & 0xFF, None),
        }
    }

    #[test]
    fn eight_bit_alu_matches_integer_reference() {
        let dp = Datapath::<2>::new();
        for op in AluOp::ALL {
            for cin in 0..2 {
                for r in 0..=255u32 {
                    for s in 0..=255u32 {
                        let out = dp.alu(op, r, s, cin == 1);
                        let (f, carry) = reference(op, r, s, cin);
                        assert_eq!(out.f, f, "{op:?} r={r:02X} s={s:02X} cin={cin}");
                        assert_eq!(out.carry, carry, "{op:?} r={r:02X} s={s:02X} cin={cin}");
                    }
                }
            }
        }
    }

    #[test]
    fn carry_ripples_across_sixteen_bits() {
        let dp = Datapath::<4>::new();
        let add = dp.alu(AluOp::Add, 0x00FF, 1, false);
        assert_eq!((add.f, add.carry), (0x0100, Some(false)));
        let sub = dp.alu(AluOp::Sub, 0x0100, 1, true);
        assert_eq!((sub.f, sub.carry), (0x00FF, Some(true)));
    }

    #[test]
    fn carry_ripples_across_thirty_two_bits() {
        let dp = Datapath::<8>::new();
        let add = dp.alu(AluOp::Add, 0xFFFF_FFFF, 1, false);
        assert_eq!((add.f, add.carry), (0, Some(true)));
        let add = dp.alu(AluOp::Add, 0x00FF_FFFF, 1, false);
        assert_eq!((add.f, add.carry), (0x0100_0000, Some(false)));
        let sub = dp.alu(AluOp::Sub, 0x0100_0000, 1, true);
        assert_eq!((sub.f, sub.carry), (0x00FF_FFFF, Some(true)));
        let sub = dp.alu(AluOp::Sub, 0, 1, true);
        assert_eq!((sub.f, sub.carry), (0xFFFF_FFFF, Some(false)));
    }

    #[test]
    fn full_width_datapath_masks_to_thirty_two_bits() {
        let mut dp = Datapath::<8>::new();
        assert_eq!((dp.width(), dp.mask()), (32, u32::MAX));
        assert_eq!(Datapath::<1>::new().mask(), 0xF);
        assert_eq!(dp.shift_left(0x8000_0001), 0x0000_0002);
        assert_eq!(dp.shift_right(0x8000_0001), 0x4000_0000);
        dp.write_reg(7, 0xDEAD_BEEF);
        dp.set_q(0x0123_4567);
        assert_eq!((dp.read_reg(7), dp.q()), (0xDEAD_BEEF, 0x0123_4567));
        assert_eq!(dp.slices[7].ram[7], 0xD);
        assert_eq!(dp.slices[0].ram[7], 0xF);
    }

    #[test]
    fn logic_ops_leave_carry_alone() {
        let dp = Datapath::<1>::new();
        assert_eq!(dp.alu(AluOp::Xor, 0xF, 0x3, true).carry, None);
    }

    #[test]
    fn register_is_split_into_nibbles() {
        let mut dp = Datapath::<2>::new();
        dp.write_reg(3, 0xA5);
        assert_eq!(dp.read_reg(3), 0xA5);
        assert_eq!(dp.slices[0].ram[3], 0x5);
        assert_eq!(dp.slices[1].ram[3], 0xA);
        dp.set_q(0x3C);
        assert_eq!(dp.q(), 0x3C);
    }

    #[test]
    fn new_datapath_is_zeroed() {
        let dp = Datapath::<2>::default();
        assert_eq!((dp.read_reg(0), dp.q()), (0, 0));
    }

    #[test]
    fn shifts_are_masked_to_width() {
        let dp = Datapath::<2>::new();
        assert_eq!(dp.shift_left(0x81), 0x02);
        assert_eq!(dp.shift_right(0x81), 0x40);
    }
}
