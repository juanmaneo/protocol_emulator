// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Drives `systemverilog/rtl/etpu.sv` through Marlin's Verilator runtime and checks it against the `etpu`
//! software model. The model is the reference: every test compares `out_valid` and `out_data`
//! after every clock edge, not only the final result.
//!
//! Environment overrides, both relative to the workspace root when not absolute:
//! - `MARLIN_TEST_BUILD_DIR`: Verilator artifact directory (default `target/marlin`).
//! - `MARLIN_ETPU_RTL`: SystemVerilog file under test (default `systemverilog/rtl/etpu.sv`).

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use etpu::{Etpu, Op, Output, parse_ops};
use marlin::verilator::{
    AsDynamicVerilatedModel, PortDirection, VerilatedModelConfig, VerilatorRuntime,
    VerilatorRuntimeOptions,
    dynamic::{DynamicVerilatedModel, VerilatorValue},
};

const MODULE: &str = "etpu";
const PORTS: [(&str, usize, usize, PortDirection); 6] = [
    ("clk", 0, 0, PortDirection::Input),
    ("rst_n", 0, 0, PortDirection::Input),
    ("op", 1, 0, PortDirection::Input),
    ("op_data", 15, 0, PortDirection::Input),
    ("out_valid", 0, 0, PortDirection::Output),
    ("out_data", 31, 0, PortDirection::Output),
];

/// The INT8 values at the edges of the range, used in every lane of the boundary sweep.
const EDGE_BYTES: [u8; 5] = [0x00, 0x01, 0x7F, 0x80, 0xFF];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root exists")
}

fn resolve(var: &str, default: &str) -> PathBuf {
    match std::env::var_os(var) {
        Some(value) => {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                workspace_root().join(path)
            }
        }
        None => workspace_root().join(default),
    }
}

/// Builds a runtime for the RTL. Verilator compiles the model on first use and reuses it while
/// the RTL file is not newer than the cached library.
fn runtime(rtl: &Path) -> VerilatorRuntime {
    let artifacts = resolve("MARLIN_TEST_BUILD_DIR", "target/marlin");
    let options = VerilatorRuntimeOptions::default()
        .verilator_executable(env!("MARLIN_VERILATOR_EXECUTABLE").into());
    VerilatorRuntime::new(&artifacts, &[rtl], &[], std::iter::empty(), options)
        .expect("Verilator builds systemverilog/rtl/etpu.sv")
}

/// Drives the ports of the Verilated `etpu` module and reads its outputs.
struct Dut<'ctx> {
    model: DynamicVerilatedModel<'ctx>,
}

impl<'ctx> Dut<'ctx> {
    /// Creates the model and resets it. The reset is held for two clocks, with `op` at NOP.
    fn new(runtime: &'ctx VerilatorRuntime, source: &str) -> Self {
        let model = runtime
            .create_dyn_model(MODULE, source, &PORTS, VerilatedModelConfig::default())
            .expect("the etpu model is created");
        let mut dut = Self { model };
        dut.clock(false, Op::Nop);
        dut.clock(false, Op::Nop);
        dut
    }

    /// Sets the inputs while `clk` is low, then raises `clk` so the rising edge samples them.
    fn clock(&mut self, rst_n: bool, op: Op) {
        self.model
            .pin("rst_n", u8::from(rst_n))
            .expect("rst_n is an input");
        self.model.pin("op", op.code()).expect("op is an input");
        self.model
            .pin("op_data", op.data())
            .expect("op_data is an input");
        self.model.pin("clk", 0u8).expect("clk is an input");
        self.model.eval();
        self.model.pin("clk", 1u8).expect("clk is an input");
        self.model.eval();
    }

    fn read(&self, port: &str) -> u32 {
        match self.model.read(port).expect("the output exists") {
            VerilatorValue::CData(value) => u32::from(value),
            VerilatorValue::IData(value) => value,
            other => panic!("port {port} has an unexpected width: {other}"),
        }
    }

    fn output(&self) -> Output {
        Output {
            valid: self.read("out_valid") != 0,
            data: self.read("out_data"),
        }
    }

    fn step(&mut self, op: Op) -> Output {
        self.clock(true, op);
        self.output()
    }
}

/// Runs `ops` through the RTL and the model from the same reset state, and checks the outputs
/// after every clock.
fn check_against_model(ops: &[Op]) {
    let rtl = resolve("MARLIN_ETPU_RTL", "systemverilog/rtl/etpu.sv");
    let source = rtl.to_str().expect("the RTL path is UTF-8");
    let runtime = runtime(&rtl);
    let mut dut = Dut::new(&runtime, source);
    assert_eq!(dut.output(), Output::default(), "outputs after reset");

    let mut model = Etpu::default();
    for (cycle, op) in ops.iter().enumerate() {
        let want = model.step(*op);
        let got = dut.step(*op);
        assert_eq!(got, want, "cycle {cycle}: {op:?}");
    }
}

/// Packs two INT8 values into an operand word, the first in the low byte.
const fn pack(first: i8, second: i8) -> u16 {
    u16::from_le_bytes([first as u8, second as u8])
}

/// A 64-bit generator with a fixed seed, so every run replays the same operations.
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

fn random_ops(seed: u64, count: usize) -> Vec<Op> {
    let mut rng = SplitMix64::new(seed);
    (0..count)
        .map(|_| {
            let word = rng.next_u64() as u16;
            match rng.next_u64() % 8 {
                0 => Op::Nop,
                1 | 2 => Op::Load(word),
                3..=5 => Op::Stream(word),
                _ => Op::Read,
            }
        })
        .collect()
}

/// Every pair of edge bytes, low byte first, as an operand word.
fn boundary_words() -> Vec<u16> {
    EDGE_BYTES
        .iter()
        .flat_map(|&low| {
            EDGE_BYTES
                .iter()
                .map(move |&high| u16::from_le_bytes([low, high]))
        })
        .collect()
}

/// Loads every pair of edge weights into both rows, streams every pair of edge activations,
/// and reads both rows out. This covers the INT8 extremes and the ReLU on both signs.
fn boundary_sweep() -> Vec<Op> {
    let words = boundary_words();
    let mut ops = Vec::new();
    for &row0 in &words {
        for &row1 in &words {
            ops.push(Op::Load(row0));
            ops.push(Op::Load(row1));
            ops.extend(words.iter().map(|&word| Op::Stream(word)));
            ops.push(Op::Read);
            ops.push(Op::Read);
            ops.push(Op::Nop);
        }
    }
    ops
}

/// Streams the largest positive products into row 0 until the 32-bit accumulator wraps.
fn repeated_stream(count: usize) -> Vec<Op> {
    let mut ops = vec![Op::Load(pack(127, 127)), Op::Load(pack(0, 0))];
    ops.extend(std::iter::repeat_n(Op::Stream(pack(127, 127)), count));
    ops.extend([Op::Read, Op::Read, Op::Nop]);
    ops
}

#[test]
fn matmul_vector_matches_model() {
    let ops = parse_ops(include_str!("../../etpu/tests/vectors/matmul.ops")).expect("parses");
    check_against_model(&ops);
}

#[test]
fn edges_vector_matches_model() {
    let ops = parse_ops(include_str!("../../etpu/tests/vectors/edges.ops")).expect("parses");
    check_against_model(&ops);
}

#[test]
fn int8_boundary_sweep_matches_model() {
    check_against_model(&boundary_sweep());
}

#[test]
fn accumulator_wrap_matches_model() {
    // Matches the model's 133,200-stream wrap test, which ends past 2^32.
    check_against_model(&repeated_stream(133_200));
}

#[test]
fn negative_wrap_clamps_matches_model() {
    // Matches the model's 66,600-stream test, where row 0 wraps negative and ReLU clamps it.
    check_against_model(&repeated_stream(66_600));
}

#[test]
fn random_sequences_match_model() {
    for seed in [0x5EED_0001_u64, 0x5EED_0002, 0x5EED_0003, 0x5EED_0004] {
        check_against_model(&random_ops(seed, 20_000));
    }
}
