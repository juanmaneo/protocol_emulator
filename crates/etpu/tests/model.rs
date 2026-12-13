// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the eTPU model against hand-computed results, including the wrap and ReLU edges at every
//! accumulator width. The model registers the operation port, so an operation takes effect on the
//! step after it is presented, and a READ's result shows one step later.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use etpu::{DEFAULT_ACC_W, Etpu, Op, Output, parse_ops};

/// Packs two INT8 values into an operand word, the first in the low byte.
const fn pack(first: i8, second: i8) -> u16 {
    u16::from_le_bytes([first as u8, second as u8])
}

const fn out(valid: bool, data: u32) -> Output {
    Output { valid, data }
}

fn unit(acc_w: u32) -> Etpu {
    Etpu::with_acc_width(acc_w).expect("the width is valid")
}

fn run(ops: &[Op]) -> Vec<Output> {
    let mut model = Etpu::default();
    ops.iter().map(|op| model.step(*op)).collect()
}

/// Issues a READ and the NOP after it. The NOP's output shows the row that the READ returned.
fn read_row(model: &mut Etpu) -> Output {
    model.step(Op::Read);
    model.step(Op::Nop)
}

/// Loads `weights` into row 0 and zeros into row 1 of a unit `acc_w` bits wide, streams `count`
/// copies of `acts`, and reads row 0 back.
fn row0_after_streams(acc_w: u32, weights: [i8; 2], acts: [i8; 2], count: u32) -> Output {
    let mut model = unit(acc_w);
    model.step(Op::Load(pack(weights[0], weights[1])));
    model.step(Op::Load(pack(0, 0)));
    for _ in 0..count {
        model.step(Op::Stream(pack(acts[0], acts[1])));
    }
    read_row(&mut model)
}

/// Returns the ReLU of `sum` wrapped to an `acc_w`-bit two's complement word, which is the value
/// that `out_data` shows for an accumulator holding `sum`.
fn wrapped_relu(sum: i64, acc_w: u32) -> u32 {
    let modulus = 1_i64 << acc_w;
    let mut value = sum.rem_euclid(modulus);
    if value >= modulus / 2 {
        value -= modulus;
    }
    u32::try_from(value.max(0)).expect("a ReLU output fits in 32 bits")
}

/// A 64-bit generator with a fixed seed, so every run replays the same operands.
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    const fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// The INT8 values at the edges of the range. A random draw picks one a quarter of the time.
const EDGES: [i8; 4] = [i8::MIN, -1, 0, i8::MAX];

/// Returns an edge value when the low two bits of `draw` are zero, and otherwise a byte of it.
const fn random_i8(draw: u64) -> i8 {
    if draw & 3 == 0 {
        EDGES[((draw >> 2) & 3) as usize]
    } else {
        (draw >> 8) as i8
    }
}

const fn random_pair(rng: &mut SplitMix64) -> [i8; 2] {
    [random_i8(rng.next_u64()), random_i8(rng.next_u64())]
}

#[test]
fn matmul_vector_matches_hand_computed_outputs() {
    // Output i shows the operation on line i - 1, so the outputs lag the file by one line.
    let text = include_str!("vectors/matmul.ops");
    let ops = parse_ops(text).expect("the vector file parses");
    let got = run(&ops);
    let want = [
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(false, 0),
        out(true, 4),
        out(true, 6),
        out(false, 6),
        out(true, 0),
        out(true, 0),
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
    let mut model = Etpu::default();
    model.step(Op::Load(pack(1, 1)));
    model.step(Op::Load(pack(1, 1)));
    model.step(Op::Stream(pack(1, 1)));
    assert_eq!(read_row(&mut model), out(true, 2));
    assert_eq!(read_row(&mut model), out(true, 2));
    assert_eq!(read_row(&mut model), out(true, 0));
    assert_eq!(read_row(&mut model), out(true, 0));
}

#[test]
fn relu_passes_zero_and_positive_and_clamps_negative() {
    let mut model = Etpu::default();
    model.step(Op::Load(pack(-1, 0)));
    model.step(Op::Load(pack(1, 0)));
    model.step(Op::Stream(pack(1, 0)));
    assert_eq!(read_row(&mut model), out(true, 0));
    assert_eq!(read_row(&mut model), out(true, 1));

    let mut model = Etpu::default();
    model.step(Op::Load(pack(0, 0)));
    model.step(Op::Load(pack(0, 0)));
    assert_eq!(read_row(&mut model), out(true, 0));
    assert_eq!(read_row(&mut model), out(true, 0));
}

#[test]
fn int8_extremes_multiply_as_signed() {
    let mut model = Etpu::default();
    model.step(Op::Load(pack(-128, -128)));
    model.step(Op::Load(pack(127, -128)));
    model.step(Op::Stream(pack(-128, 127)));
    // Row 0: (-128)(-128) + (-128)(127) = 16384 - 16256 = 128.
    // Row 1: (127)(-128) + (-128)(127) = -16256 - 16256 = -32512, clamped to 0 by ReLU.
    assert_eq!(read_row(&mut model), out(true, 128));
    assert_eq!(read_row(&mut model), out(true, 0));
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
    assert_eq!(read_row(&mut model), out(true, wrapped as u32));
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
    assert_eq!(read_row(&mut model), out(true, 0));
}

#[test]
fn accumulator_wraps_at_its_width() {
    // Each stream adds 32258 to row 0. 260 streams sum to 8,387,080, just below 2^23, so 24 bits
    // still hold it as positive. 261 pass 2^23 and wrap negative. 600 streams sum to 19,354,800,
    // which wraps to 2,577,584 at 24 bits.
    assert_eq!(
        row0_after_streams(24, [127, 127], [127, 127], 260),
        out(true, 8_387_080)
    );
    assert_eq!(
        row0_after_streams(24, [127, 127], [127, 127], 261),
        out(true, 0)
    );
    assert_eq!(
        row0_after_streams(24, [127, 127], [127, 127], 600),
        out(true, 2_577_584)
    );
    assert_eq!(
        row0_after_streams(32, [127, 127], [127, 127], 261),
        out(true, 8_419_338)
    );
    // 66,572 streams sum to 2,147,479,576, just below 2^31. One more passes it and wraps negative.
    assert_eq!(
        row0_after_streams(32, [127, 127], [127, 127], 66_572),
        out(true, 2_147_479_576)
    );
    assert_eq!(
        row0_after_streams(32, [127, 127], [127, 127], 66_573),
        out(true, 0)
    );
}

#[test]
fn worst_case_streams_wrap_at_every_width_from_16_to_32_bits() {
    // Two products of (-128) x (-128) add 2^15 per stream. The accumulator holds 2^(W-16) - 1 of
    // them without wrapping, and one more sets its sign bit.
    for acc_w in 16..=32 {
        let streams = (1_u32 << (acc_w - 16)) - 1;
        let largest = (1_u32 << (acc_w - 1)) - (1_u32 << 15);
        assert_eq!(
            row0_after_streams(acc_w, [-128, -128], [-128, -128], streams),
            out(true, largest),
            "{acc_w} bits"
        );
        assert_eq!(
            row0_after_streams(acc_w, [-128, -128], [-128, -128], streams + 1),
            out(true, 0),
            "{acc_w} bits"
        );
    }
}

#[test]
fn relu_reads_the_top_accumulator_bit_at_every_width_from_8_to_16() {
    // A stream of (1, 0) into row 0 adds 1. The largest positive value is 2^(W-1) - 1, and one
    // more stream sets the sign bit, so ReLU must clamp the row to zero.
    for acc_w in 8..=16 {
        let largest = (1_u32 << (acc_w - 1)) - 1;
        assert_eq!(
            row0_after_streams(acc_w, [1, 0], [1, 0], largest),
            out(true, largest),
            "{acc_w} bits"
        );
        assert_eq!(
            row0_after_streams(acc_w, [1, 0], [1, 0], largest + 1),
            out(true, 0),
            "{acc_w} bits"
        );
    }
}

#[test]
fn every_width_from_8_to_32_matches_the_exact_sum_wrapped_to_its_width() {
    // Random operands, with edge values drawn often, so the sums cross the wrap boundary at the
    // narrow widths. Each width runs the same operands, and the outputs must equal the exact sums
    // wrapped to that width.
    for acc_w in 8..=32 {
        let mut rng = SplitMix64::new(0x5EED_0ACC);
        let weights = [random_pair(&mut rng), random_pair(&mut rng)];
        let mut model = unit(acc_w);
        model.step(Op::Load(pack(weights[0][0], weights[0][1])));
        model.step(Op::Load(pack(weights[1][0], weights[1][1])));
        let mut sums = [0_i64; 2];
        for _ in 0..300 {
            let acts = random_pair(&mut rng);
            model.step(Op::Stream(pack(acts[0], acts[1])));
            for (sum, row) in sums.iter_mut().zip(weights) {
                *sum +=
                    i64::from(row[0]) * i64::from(acts[0]) + i64::from(row[1]) * i64::from(acts[1]);
            }
        }
        assert_eq!(
            read_row(&mut model),
            out(true, wrapped_relu(sums[0], acc_w)),
            "row 0 at {acc_w} bits"
        );
        assert_eq!(
            read_row(&mut model),
            out(true, wrapped_relu(sums[1], acc_w)),
            "row 1 at {acc_w} bits"
        );
    }
}

#[test]
fn acc_width_must_be_8_to_32_bits() {
    assert!(Etpu::with_acc_width(7).is_none());
    assert!(Etpu::with_acc_width(8).is_some());
    assert!(Etpu::with_acc_width(32).is_some());
    assert!(Etpu::with_acc_width(33).is_none());
}

// The vectors and the hw_marlin test compare the RTL at its default ACC_W with this model at
// DEFAULT_ACC_W, so the two defaults must match.
#[test]
fn default_width_is_the_rtl_default() {
    let rtl = include_str!("../../../systemverilog/rtl/etpu.sv");
    assert!(
        rtl.contains(&format!("parameter int ACC_W = {DEFAULT_ACC_W}")),
        "systemverilog/rtl/etpu.sv must default ACC_W to {DEFAULT_ACC_W}"
    );
}

#[test]
fn acc24_vector_wraps_at_the_24_bit_width() {
    // The 24-bit file wraps the second block of 256 streams and the last block of 600. At 32 bits
    // the same operations keep their full sums.
    let ops = parse_ops(include_str!("vectors/acc24/wrap.ops")).expect("the vector file parses");
    let valid_data = |acc_w: u32| -> Vec<u32> {
        let mut model = unit(acc_w);
        ops.iter()
            .map(|op| model.step(*op))
            .filter(|output| output.valid)
            .map(|output| output.data)
            .collect()
    };
    assert_eq!(valid_data(24), [8_355_840, 8_355_840, 0, 0, 2_577_584, 0]);
    assert_eq!(
        valid_data(32),
        [8_355_840, 8_355_840, 8_388_608, 8_388_608, 19_354_800, 0]
    );
}

#[test]
fn nop_holds_the_output_and_clears_valid() {
    let mut model = Etpu::default();
    model.step(Op::Load(pack(1, 0)));
    model.step(Op::Load(pack(0, 0)));
    model.step(Op::Stream(pack(7, 0)));
    assert_eq!(model.step(Op::Read), out(false, 0));
    assert_eq!(model.step(Op::Nop), out(true, 7));
    assert_eq!(model.step(Op::Nop), out(false, 7));
}

#[test]
fn read_result_appears_one_clock_after_the_read() {
    let mut model = Etpu::default();
    model.step(Op::Load(pack(3, 0)));
    model.step(Op::Load(pack(0, 0)));
    model.step(Op::Stream(pack(2, 0)));
    assert_eq!(model.step(Op::Read), out(false, 0));
    assert_eq!(model.step(Op::Nop), out(true, 6));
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
