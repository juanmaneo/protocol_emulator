// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the eTPU model against hand-computed results, including the wrap and ReLU edges.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use etpu::{Etpu, Op, Output, parse_ops};

/// Packs two INT8 values into an operand word, the first in the low byte.
const fn pack(first: i8, second: i8) -> u16 {
    u16::from_le_bytes([first as u8, second as u8])
}

fn run(ops: &[Op]) -> Vec<Output> {
    let mut model = Etpu::default();
    ops.iter().map(|op| model.step(*op)).collect()
}

const fn out(valid: bool, data: u32) -> Output {
    Output { valid, data }
}

#[test]
fn matmul_vector_matches_hand_computed_outputs() {
    let text = include_str!("vectors/matmul.ops");
    let ops = parse_ops(text).expect("the vector file parses");
    let got = run(&ops);
    let want = [
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(true, 4),
        out(true, 6),
        out(false, 6),
        out(true, 0),
        out(true, 0),
        out(false, 0),
    ];
    assert_eq!(got, want);
}

#[test]
fn edges_vector_matches_hand_computed_outputs() {
    let text = include_str!("vectors/edges.ops");
    let ops = parse_ops(text).expect("the vector file parses");
    let got = run(&ops);
    let want = [
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(true, 128),
        out(true, 0),
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(true, 32_258),
        out(true, 0),
    ];
    assert_eq!(got, want);
}

#[test]
fn read_clears_accumulators_after_the_last_row() {
    let ops = [
        Op::Load(pack(1, 1)),
        Op::Load(pack(1, 1)),
        Op::Stream(pack(1, 1)),
        Op::Read,
        Op::Read,
        Op::Read,
        Op::Read,
    ];
    let got = run(&ops);
    assert_eq!(got[3], out(true, 2));
    assert_eq!(got[4], out(true, 2));
    assert_eq!(got[5], out(true, 0));
    assert_eq!(got[6], out(true, 0));
}

#[test]
fn relu_passes_zero_and_positive_and_clamps_negative() {
    let mut model = Etpu::default();
    model.step(Op::Load(pack(-1, 0)));
    model.step(Op::Load(pack(1, 0)));
    model.step(Op::Stream(pack(1, 0)));
    assert_eq!(model.step(Op::Read), out(true, 0));
    assert_eq!(model.step(Op::Read), out(true, 1));

    let mut model = Etpu::default();
    model.step(Op::Load(pack(0, 0)));
    model.step(Op::Load(pack(0, 0)));
    assert_eq!(model.step(Op::Read), out(true, 0));
    assert_eq!(model.step(Op::Read), out(true, 0));
}

#[test]
fn int8_extremes_multiply_as_signed() {
    let mut model = Etpu::default();
    model.step(Op::Load(pack(-128, -128)));
    model.step(Op::Load(pack(127, -128)));
    model.step(Op::Stream(pack(-128, 127)));
    // Row 0: (-128)(-128) + (-128)(127) = 16384 - 16256 = 128.
    // Row 1: (127)(-128) + (-128)(127) = -16256 - 16256 = -32512, clamped to 0 by ReLU.
    assert_eq!(model.step(Op::Read), out(true, 128));
    assert_eq!(model.step(Op::Read), out(true, 0));
}

#[test]
fn accumulator_wraps_in_32_bits_instead_of_saturating() {
    // Each stream adds 127 * 127 + 127 * 127 = 32258 to row 0. After 133,200 streams the true sum
    // is 4,296,765,600, which is past 2^32, so the wrapped value is 1,798,304. A saturating
    // accumulator would give i32::MAX here.
    const STEPS: i64 = 133_200;
    let mut model = Etpu::default();
    model.step(Op::Load(pack(127, 127)));
    model.step(Op::Load(pack(0, 0)));
    for _ in 0..STEPS {
        model.step(Op::Stream(pack(127, 127)));
    }
    let true_sum = STEPS * 32_258;
    let wrapped = (true_sum as u32) as i32;
    assert_eq!(wrapped, 1_798_304);
    assert_eq!(model.step(Op::Read), out(true, wrapped as u32));
}

#[test]
fn negative_wrap_clamps_to_zero() {
    // 66,600 streams push row 0 past 2^31, so it wraps negative and ReLU clamps it to 0.
    let mut model = Etpu::default();
    model.step(Op::Load(pack(127, 127)));
    model.step(Op::Load(pack(0, 0)));
    for _ in 0..66_600 {
        model.step(Op::Stream(pack(127, 127)));
    }
    assert_eq!(model.step(Op::Read), out(true, 0));
}

#[test]
fn nop_holds_the_output_and_clears_valid() {
    let mut model = Etpu::default();
    model.step(Op::Load(pack(1, 0)));
    model.step(Op::Load(pack(0, 0)));
    model.step(Op::Stream(pack(7, 0)));
    assert_eq!(model.step(Op::Read), out(true, 7));
    assert_eq!(model.step(Op::Nop), out(false, 7));
}

#[test]
fn op_round_trips_through_its_code_and_data() {
    for op in [Op::Nop, Op::Load(0xFE03), Op::Stream(0x00FF), Op::Read] {
        assert_eq!(Op::from_parts(op.code(), op.data()), Some(op));
    }
}

#[test]
fn op_rejects_data_on_nop_and_read() {
    assert_eq!(Op::from_parts(0, 1), None);
    assert_eq!(Op::from_parts(3, 1), None);
    assert_eq!(Op::from_parts(4, 0), None);
}

#[test]
fn parser_reports_the_line_of_a_bad_word() {
    let err = parse_ops("1 0001\n9 0000\n").expect_err("opcode 9 is not an operation");
    assert!(err.starts_with("line 2:"), "{err}");
}

#[test]
fn parser_skips_comments_and_blank_lines() {
    let ops = parse_ops("# header\n\n3 0000  # read\n").expect("the file parses");
    assert_eq!(ops, vec![Op::Read]);
}
