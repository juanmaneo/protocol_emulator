// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models one bridge's eFPGA, as `systemverilog/rtl/br_efpga.sv` and `systemverilog/rtl/br_efpga_client.sv` do. The fabric is
//! four LUT4 cells, each with an optional output register, and a switch matrix over a 16-line bus.
//! Its configuration is a 176-bit scan chain. The serial client turns two fabric outputs into
//! requests on arbiter client 2, so the fabric can reach the shared SRAM. The bit layout is in
//! `docs/brick_model.md`.

use std::array;

use super::bridge::Request;

/// Holds the LUT4 cells of the fabric.
const LUTS: usize = 4;
/// Holds the configuration bits of one LUT: 16 truth bits, four 4-bit input selects and the
/// register bit.
const LUT_BITS: usize = 33;
/// Holds the first input select of a LUT, after its truth table.
const SELECT_AT: usize = 16;
/// Holds the bit of a LUT that chooses the registered output.
const REGISTERED_AT: usize = 32;
/// Holds the width of every bus select.
const SELECT_BITS: usize = 4;
/// Holds the lines that a select can address: the constant zero, the external inputs, the LUT
/// registers, the internal inputs and a zero line that pads the bus to 16.
const BUS_LINES: usize = 1 << SELECT_BITS;
/// Holds the external outputs.
const EXT_OUTPUTS: usize = 8;
/// Holds the internal outputs, which drive the serial client: `bit_in`, `shift` and `go`.
const INT_OUTPUTS: usize = 3;
/// Holds the first routing field, which comes after the LUTs.
const ROUTE_BASE: usize = LUTS * LUT_BITS;
/// Holds the length of the configuration chain: four LUTs and eleven 4-bit routes.
pub const CFG_BITS: usize = ROUTE_BASE + (EXT_OUTPUTS + INT_OUTPUTS) * SELECT_BITS;

/// Returns the bus that the switch matrix selects from. Line 0 is zero, lines 1 to 8 are the
/// external inputs, lines 9 to 12 the LUT values, lines 13 and 14 the internal inputs and line 15
/// is zero.
fn bus(ext_in: u8, int_in: [bool; 2], luts: [bool; LUTS]) -> [bool; BUS_LINES] {
    array::from_fn(|line| match line {
        1..=8 => (ext_in >> (line - 1)) & 1 == 1,
        9..=12 => luts[line - 9],
        13 => int_in[0],
        14 => int_in[1],
        _ => false,
    })
}

/// Returns the `SELECT_BITS`-bit field that starts at bit `at`, least significant bit first.
fn field(bits: &[bool; CFG_BITS], at: usize) -> usize {
    (0..SELECT_BITS).fold(0, |value, bit| value | (usize::from(bits[at + bit]) << bit))
}

/// Returns the output of LUT `lut` for the bus `bus`: the truth-table bit that its four selected
/// inputs address, with input `k` at weight 2^k.
fn lut_comb(bits: &[bool; CFG_BITS], lut: usize, bus: &[bool; BUS_LINES]) -> bool {
    let base = lut * LUT_BITS;
    let index = (0..4).fold(0, |index, input| {
        let line = field(bits, base + SELECT_AT + input * SELECT_BITS);
        index | (usize::from(bus[line]) << input)
    });
    bits[base + index]
}

/// Returns whether LUT `lut` drives its output through its register.
const fn is_registered(bits: &[bool; CFG_BITS], lut: usize) -> bool {
    bits[lut * LUT_BITS + REGISTERED_AT]
}

/// Holds what the fabric drives in one cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outputs {
    /// Holds the external outputs, with bit j on `ext_out[j]`.
    pub ext: u8,
    /// Holds the internal outputs: `bit_in`, `shift` and `go` of the serial client.
    pub int: [bool; INT_OUTPUTS],
}

/// Holds the scan-chain pins of one fabric in one clock: `cfg_shift`, `cfg_in` and `cfg_update` of
/// `br_efpga`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConfigPins {
    /// Shifts `bit` into the chain on this edge.
    pub shift: bool,
    /// Holds the bit that a shift takes in.
    pub bit: bool,
    /// Copies the chain into the configuration on this edge.
    pub update: bool,
}

/// Holds one bridge's fabric: the scan chain, the active configuration and the LUT registers. The
/// model starts from the all-zero state, which is what reset leaves the configuration in.
#[derive(Clone, Debug)]
pub struct Fabric {
    chain: [bool; CFG_BITS],
    cfg: [bool; CFG_BITS],
    lut_reg: [bool; LUTS],
}

impl Default for Fabric {
    /// Returns a fabric whose configuration is all zero, so it drives zero everywhere.
    fn default() -> Self {
        Self {
            chain: [false; CFG_BITS],
            cfg: [false; CFG_BITS],
            lut_reg: [false; LUTS],
        }
    }
}

impl Fabric {
    /// Returns the outputs in this cycle. LUT inputs take only the registered LUT values, so no
    /// configuration makes a combinational loop. A routed output takes a LUT's combinational value
    /// when its register bit is clear.
    pub fn outputs(&self, ext_in: u8, int_in: [bool; 2]) -> Outputs {
        let inputs = bus(ext_in, int_in, self.lut_reg);
        let lut_out: [bool; LUTS] = array::from_fn(|lut| {
            if is_registered(&self.cfg, lut) {
                self.lut_reg[lut]
            } else {
                lut_comb(&self.cfg, lut, &inputs)
            }
        });
        let routed_bus = bus(ext_in, int_in, lut_out);
        let route = |output: usize| routed_bus[field(&self.cfg, ROUTE_BASE + output * SELECT_BITS)];
        Outputs {
            ext: (0..EXT_OUTPUTS).fold(0, |ext, output| ext | (u8::from(route(output)) << output)),
            int: array::from_fn(|output| route(EXT_OUTPUTS + output)),
        }
    }

    /// Advances the fabric by one clock. The LUT registers take this cycle's LUT values. The scan
    /// chain shifts, or the configuration copies the chain, as `pins` say. An update copies the
    /// chain as it was before this edge.
    pub fn clock(&mut self, ext_in: u8, int_in: [bool; 2], pins: ConfigPins) {
        let inputs = bus(ext_in, int_in, self.lut_reg);
        let next_lut: [bool; LUTS] = array::from_fn(|lut| lut_comb(&self.cfg, lut, &inputs));
        if pins.update {
            self.cfg = self.chain;
        }
        if pins.shift {
            self.chain.copy_within(..CFG_BITS - 1, 1);
            self.chain[0] = pins.bit;
        }
        self.lut_reg = next_lut;
    }
}

/// Builds a fabric configuration by LUT and route, so a caller does not compute bit positions. The
/// bits are in scan order: bit 0 is the first bit of the configuration.
#[derive(Clone, Debug)]
pub struct FabricConfig {
    bits: [bool; CFG_BITS],
}

impl Default for FabricConfig {
    /// Returns the all-zero configuration, which drives zero everywhere.
    fn default() -> Self {
        Self {
            bits: [false; CFG_BITS],
        }
    }
}

impl FabricConfig {
    /// Sets LUT `lut` (0 to 3) to the truth table `truth`, with input `k` taking bus line
    /// `inputs[k]`. The output is registered when `registered` is set and combinational otherwise.
    /// Panics if `lut` or a bus line is out of range.
    pub fn lut(&mut self, lut: usize, truth: u16, inputs: [u8; 4], registered: bool) {
        assert!(lut < LUTS, "LUT {lut} is not one of {LUTS}");
        let base = lut * LUT_BITS;
        for bit in 0..SELECT_AT {
            self.bits[base + bit] = (truth >> bit) & 1 == 1;
        }
        for (input, line) in inputs.into_iter().enumerate() {
            self.set_field(base + SELECT_AT + input * SELECT_BITS, line);
        }
        self.bits[base + REGISTERED_AT] = registered;
    }

    /// Routes bus line `line` to external output `output` (0 to 7). Panics if `output` or `line`
    /// is out of range.
    pub fn route_ext(&mut self, output: usize, line: u8) {
        assert!(
            output < EXT_OUTPUTS,
            "external output {output} is not one of {EXT_OUTPUTS}"
        );
        self.set_field(ROUTE_BASE + output * SELECT_BITS, line);
    }

    /// Routes bus line `line` to internal output `output`: 0 drives `bit_in`, 1 `shift` and 2 `go`.
    /// Panics if `output` or `line` is out of range.
    pub fn route_int(&mut self, output: usize, line: u8) {
        assert!(
            output < INT_OUTPUTS,
            "internal output {output} is not one of {INT_OUTPUTS}"
        );
        self.set_field(ROUTE_BASE + (EXT_OUTPUTS + output) * SELECT_BITS, line);
    }

    /// Returns the configuration bits, bit 0 first.
    pub const fn bits(&self) -> &[bool; CFG_BITS] {
        &self.bits
    }

    fn set_field(&mut self, at: usize, line: u8) {
        assert!(
            usize::from(line) < BUS_LINES,
            "bus line {line} does not exist"
        );
        for bit in 0..SELECT_BITS {
            self.bits[at + bit] = (usize::from(line) >> bit) & 1 == 1;
        }
    }
}

/// Holds the phase of the serial client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    /// The command is presented to the arbiter, and the client waits for the grant.
    Issue,
    /// The grant is given, and the client waits for the response.
    Wait,
}

/// Masks a command to its 23 bits: write, a 6-bit address and 16 bits of data.
const CMD_MASK: u32 = (1 << 23) - 1;
/// Holds the position of the write bit in a command.
const WRITE_BIT: u32 = 22;
/// Holds the position of the address field in a command.
const ADDR_SHIFT: u32 = 16;
/// Holds the top bit of a response, which the fabric reads as `rsp_bit`.
const RSP_TOP: u16 = 0x8000;

/// Models `br_efpga_client`, the serial link from the fabric to arbiter client 2. While idle, each
/// shift takes one bit into the command and moves the response out by one bit. A rising `go` on an
/// idle client sends the command, and the client is busy until it has the response.
#[derive(Clone, Copy, Debug, Default)]
pub struct SerialClient {
    phase: Phase,
    /// Holds `go` as the last cycle saw it, so that a rising edge can be found.
    go: bool,
    cmd: u32,
    rsp: u16,
}

impl SerialClient {
    /// Returns whether the client is busy, which the fabric reads as `busy`.
    pub const fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// Returns the top bit of the response, which the fabric reads as `rsp_bit`.
    pub const fn rsp_bit(&self) -> bool {
        self.rsp & RSP_TOP != 0
    }

    /// Returns the request that the client presents in this cycle, if it is issuing one.
    pub const fn request(&self) -> Option<Request> {
        match self.phase {
            Phase::Issue => Some(Request {
                write: (self.cmd >> WRITE_BIT) & 1 == 1,
                addr: ((self.cmd >> ADDR_SHIFT) & 0x3F) as u8,
                wdata: self.cmd as u16,
            }),
            _ => None,
        }
    }

    /// Advances the client by one clock. `bit_in`, `shift` and `go` are the fabric's outputs.
    /// `granted` says whether arbiter client 2 was granted in this cycle, and its
    /// response, if any.
    pub fn clock(
        &mut self,
        bit_in: bool,
        shift: bool,
        go: bool,
        granted: bool,
        response: Option<u16>,
    ) {
        let go_edge = go && !self.go;
        self.go = go;
        match self.phase {
            Phase::Idle => {
                if shift {
                    self.cmd = ((self.cmd << 1) | u32::from(bit_in)) & CMD_MASK;
                    self.rsp <<= 1;
                }
                if go_edge {
                    self.phase = Phase::Issue;
                }
            }
            Phase::Issue => {
                if granted {
                    self.phase = Phase::Wait;
                }
            }
            Phase::Wait => {
                if let Some(word) = response {
                    self.rsp = word;
                    self.phase = Phase::Idle;
                }
            }
        }
    }
}
