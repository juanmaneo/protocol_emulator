// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Software model of the eTPU: a 2 × 2 INT8 weight-stationary MAC array with `acc_w`-bit
//! accumulators (32 by default), a ReLU on the read-out and a small sequencer. It is the reference
//! for `systemverilog/rtl/etpu.sv`, and the two agree cycle for cycle on every trace in `tests/vectors/`. The RTL
//! registers the operation port on entry, so each operation takes effect one clock after it is
//! presented.

/// Holds the rows and columns of the MAC array.
pub const DIM: usize = 2;

/// Holds the accumulator width of a unit made by `Etpu::default()`. It is the default `ACC_W` of
/// `systemverilog/rtl/etpu.sv`, so the two change together.
pub const DEFAULT_ACC_W: u32 = 32;

/// Names one operation on the `op` port. The codes match the localparams in `systemverilog/rtl/etpu.sv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Does nothing. The output holds.
    Nop,
    /// Loads the next weight row. The word holds two INT8 weights, the first in the low byte.
    Load(u16),
    /// Streams one activation pair. The word holds two INT8 activations, the first in the low
    /// byte, and adds one step of both dot products to the accumulators.
    Stream(u16),
    /// Returns the ReLU of the next accumulator row. After the second row, the accumulators clear.
    Read,
}

impl Op {
    /// Returns the two-bit code on the `op` port.
    pub const fn code(self) -> u8 {
        match self {
            Op::Nop => 0,
            Op::Load(_) => 1,
            Op::Stream(_) => 2,
            Op::Read => 3,
        }
    }

    /// Returns the 16-bit `op_data` word. Operations that take no data drive zero.
    pub const fn data(self) -> u16 {
        match self {
            Op::Nop | Op::Read => 0,
            Op::Load(word) | Op::Stream(word) => word,
        }
    }

    /// Builds an operation from its code and data, or returns `None` if the pair is not valid.
    pub const fn from_parts(code: u8, data: u16) -> Option<Op> {
        match (code, data) {
            (0, 0) => Some(Op::Nop),
            (1, _) => Some(Op::Load(data)),
            (2, _) => Some(Op::Stream(data)),
            (3, 0) => Some(Op::Read),
            _ => None,
        }
    }
}

/// Holds what the `out_valid` and `out_data` pins show after a clock edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub valid: bool,
    pub data: u32,
}

/// Holds the state of the unit: the weights, the accumulators, the operation waiting on the port,
/// the products of a STREAM whose MAC completes on the next step, and the output registers.
/// `Default` is the power-on state at `DEFAULT_ACC_W`, with every weight and accumulator at zero.
#[derive(Clone, Debug)]
pub struct Etpu {
    acc_w: u32,
    pending: Op,
    weights: [[i8; DIM]; DIM],
    acc: [i32; DIM],
    /// Registered products of the stream in flight: one per row, low operand word first. The MAC
    /// completes on the step after the stream, which is what the RTL's stage-1 registers hold.
    s1: [[i32; DIM]; DIM],
    /// Whether `s1` holds the products of the previous step's STREAM.
    s1_valid: bool,
    load_row: usize,
    read_row: usize,
    out: Output,
}

impl Default for Etpu {
    fn default() -> Self {
        Self {
            acc_w: DEFAULT_ACC_W,
            pending: Op::Nop,
            weights: [[0; DIM]; DIM],
            acc: [0; DIM],
            s1: [[0; DIM]; DIM],
            s1_valid: false,
            load_row: 0,
            read_row: 0,
            out: Output::default(),
        }
    }
}

/// Wraps `value` to a `width`-bit two's complement word and sign-extends it back to 32 bits. The
/// accumulators hold their values this way, so bit `width - 1` is their sign.
const fn wrap(value: i32, width: u32) -> i32 {
    let shift = 32 - width;
    (value << shift) >> shift
}

/// Returns the ReLU of an accumulator value as the 32-bit word on `out_data`. An accumulator is
/// sign-extended from its width, so `value < 0` is the same test as its sign bit.
const fn relu(value: i32) -> u32 {
    if value < 0 { 0 } else { value as u32 }
}

impl Etpu {
    /// Builds a unit with `acc_w`-bit accumulators, or returns `None` if `acc_w` is not 8 to 32.
    /// The RTL's `ACC_W` takes the same range. A narrower accumulator would leave operand bits
    /// unused, which the RTL's Verilator lint rejects.
    pub fn with_acc_width(acc_w: u32) -> Option<Self> {
        if (8..=32).contains(&acc_w) {
            Some(Self {
                acc_w,
                ..Self::default()
            })
        } else {
            None
        }
    }

    /// Advances the unit by one clock with `op` on the port, and returns the output registers after
    /// that edge. The operation takes effect on the following clock, so the output returned here
    /// reflects the operation presented on the clock before. Accumulator arithmetic wraps modulo
    /// 2^acc_w. The MAC is two-stage, as in `systemverilog/rtl/etpu.sv`: a STREAM registers its products on the
    /// step it applies and adds them into the accumulators on the next step, and a READ that lands
    /// on that completing step returns the completing value.
    pub fn step(&mut self, op: Op) -> Output {
        let applied = std::mem::replace(&mut self.pending, op);
        self.out.valid = false;
        let mac_busy = self.s1_valid;
        // Stage 2 value: the sums the completing step adds into the accumulators. Computed before
        // any write so a READ on this step sees the value that the step itself stores.
        let mac_value: [i32; DIM] = std::array::from_fn(|row| {
            wrap(
                self.acc[row]
                    .wrapping_add(self.s1[row][0])
                    .wrapping_add(self.s1[row][1]),
                self.acc_w,
            )
        });
        if mac_busy {
            self.acc = mac_value;
        }
        match applied {
            Op::Nop => {}
            Op::Load(word) => {
                let [first, second] = word.to_le_bytes();
                self.weights[self.load_row] = [first as i8, second as i8];
                self.load_row = (self.load_row + 1) % DIM;
            }
            Op::Stream(word) => {
                // Stage 1: register the products; the MAC completes on the next step.
                let [a0, a1] = word.to_le_bytes().map(|byte| i32::from(byte as i8));
                for (prod, row) in self.s1.iter_mut().zip(self.weights) {
                    let [w0, w1] = row.map(i32::from);
                    prod[0] = wrap(w0 * a0, self.acc_w);
                    prod[1] = wrap(w1 * a1, self.acc_w);
                }
            }
            Op::Read => {
                let value = if mac_busy {
                    mac_value[self.read_row]
                } else {
                    self.acc[self.read_row]
                };
                self.out = Output {
                    valid: true,
                    data: relu(value),
                };
                self.read_row = (self.read_row + 1) % DIM;
                if self.read_row == 0 {
                    self.acc = [0; DIM];
                }
            }
        }
        // The MAC is busy only on the step after the STREAM that registered its products, exactly
        // as the RTL clears its stage-1 valid every clock without a STREAM.
        self.s1_valid = matches!(applied, Op::Stream(_));
        self.out
    }
}

/// Parses an operation file. Each line holds an opcode and a data word, both in hex, and `#`
/// starts a comment. Blank lines are skipped.
pub fn parse_ops(text: &str) -> Result<Vec<Op>, String> {
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let line = line.split('#').next().unwrap_or_default();
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields.as_slice() {
                [] => None,
                [code, data] => {
                    Some(parse_line(code, data).map_err(|e| format!("line {}: {e}", index + 1)))
                }
                _ => Some(Err(format!(
                    "line {}: expected an opcode and a data word",
                    index + 1
                ))),
            }
        })
        .collect()
}

fn parse_line(code: &str, data: &str) -> Result<Op, String> {
    let code_value = u8::from_str_radix(code, 16).map_err(|e| format!("opcode {code}: {e}"))?;
    let data_value = u16::from_str_radix(data, 16).map_err(|e| format!("data {data}: {e}"))?;
    Op::from_parts(code_value, data_value)
        .ok_or_else(|| format!("no operation with opcode {code_value:X} and data {data_value:04X}"))
}
