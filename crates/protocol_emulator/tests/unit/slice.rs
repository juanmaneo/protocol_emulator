// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use protocol_emulator::{isa::AluOp, slice::Datapath};

/// Computes the expected result and carry of `op` on one 8-bit word with plain integers, so the
/// sliced ALU is checked against code that does not slice.
const fn reference(op: AluOp, r: u32, s: u32, cin: u32) -> (u32, Option<bool>) {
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
fn carry_crosses_sixteen_bit_boundaries() {
    let dp = Datapath::<4>::new();
    let add = dp.alu(AluOp::Add, 0x00FF, 1, false);
    assert_eq!((add.f, add.carry), (0x0100, Some(false)));
    let sub = dp.alu(AluOp::Sub, 0x0100, 1, true);
    assert_eq!((sub.f, sub.carry), (0x00FF, Some(true)));
}

#[test]
fn carry_crosses_thirty_two_bit_boundaries() {
    let dp = Datapath::<8>::new();
    let wrapped_add = dp.alu(AluOp::Add, 0xFFFF_FFFF, 1, false);
    assert_eq!((wrapped_add.f, wrapped_add.carry), (0, Some(true)));
    let boundary_add = dp.alu(AluOp::Add, 0x00FF_FFFF, 1, false);
    assert_eq!(
        (boundary_add.f, boundary_add.carry),
        (0x0100_0000, Some(false))
    );
    let borrow_sub = dp.alu(AluOp::Sub, 0x0100_0000, 1, true);
    assert_eq!((borrow_sub.f, borrow_sub.carry), (0x00FF_FFFF, Some(true)));
    let underflow_sub = dp.alu(AluOp::Sub, 0, 1, true);
    assert_eq!(
        (underflow_sub.f, underflow_sub.carry),
        (0xFFFF_FFFF, Some(false))
    );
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
}

#[test]
fn logic_ops_leave_carry_alone() {
    let dp = Datapath::<1>::new();
    assert_eq!(dp.alu(AluOp::Xor, 0xF, 0x3, true).carry, None);
}

#[test]
fn register_and_q_round_trip_through_the_public_datapath() {
    let mut dp = Datapath::<2>::new();
    dp.write_reg(3, 0xA5);
    assert_eq!(dp.read_reg(3), 0xA5);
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
