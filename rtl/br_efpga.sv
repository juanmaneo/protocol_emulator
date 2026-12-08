// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Bridge eFPGA fabric: N_LUT LUT4 cells, each with an optional output flop, driving N_OUT
// external outputs and N_INT_OUT internal outputs through one switch matrix. Bus line 0 is a
// constant zero, lines 1..N_EXT are the external inputs, the next N_LUT lines are the registered
// LUT outputs, and the last N_INT_IN lines are the internal inputs; the bus is zero-extended to a
// power of two. A select value picks one bus line, so a 4-input LUT and every output each need
// SEL bits of routing. The all-zero configuration therefore drives zero everywhere.
//
// The internal inputs and outputs connect the fabric to logic beside it in the same block rather
// than to pins; br_bridge uses them for its SRAM client (br_efpga_client). They are routed exactly
// like the external ones.
//
// LUT inputs read only the registered LUT value, never the combinational one. A LUT-to-LUT path
// therefore costs one clock cycle and the fabric has no combinational loop, whatever the
// configuration. Outputs take the combinational LUT value when the LUT's register bit is 0, so
// the path from a LUT to an external or internal output is combinational. An internal input
// reaches the LUTs and the outputs combinationally, so whatever drives int_in must not depend
// combinationally on int_out.
//
// Configuration vector, bit 0 least significant:
//   LUT i, at bits [i*LUT_CFG +: LUT_CFG]:
//     [15:0]              truth table, indexed by {in3, in2, in1, in0}
//     [16 + k*SEL +: SEL] select for LUT input k, k = 0..3
//     [16 + 4*SEL]        1 = output is the registered value, 0 = combinational
//   External output j, at bits [N_LUT*LUT_CFG + j*SEL +: SEL]: the bus line it drives.
//   Internal output m, at bits [N_LUT*LUT_CFG + (N_OUT+m)*SEL +: SEL]: the bus line it drives.
//   Bus line 0 is the constant zero; external input e is bus line e+1; LUT i is bus line
//   N_EXT+1+i; internal input n is bus line N_EXT+N_LUT+1+n.
//   With the defaults (N_EXT 8, N_LUT 4, N_OUT 8, N_INT_IN 2, N_INT_OUT 3): 15 bus lines, SEL = 4,
//   LUT_CFG = 33, CFG_BITS = 176.
//
// Loading is a serial scan chain. While cfg_shift is high, each rising edge moves cfg_in into
// the chain, so after CFG_BITS shifts the first bit sits at bit CFG_BITS-1. cfg_update, on the
// next rising edge, copies the chain into the active configuration. Reset clears the active
// configuration, so an unloaded fabric drives zero. The loop check is structural: no
// configuration can create a combinational cycle.
module br_efpga #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 4,
    parameter int N_OUT = 8,
    parameter int N_INT_IN = 2,
    parameter int N_INT_OUT = 3
) (
    input  logic                 clk,
    input  logic                 rst_n,
    input  logic [N_EXT-1:0]     ext_in,
    output logic [N_OUT-1:0]     ext_out,
    input  logic [N_INT_IN-1:0]  int_in,
    output logic [N_INT_OUT-1:0] int_out,
    input  logic                 cfg_shift,
    input  logic                 cfg_in,
    input  logic                 cfg_update
);
  localparam int BUS_LINES = N_EXT + N_LUT + N_INT_IN + 1;
  localparam int SEL = $clog2(BUS_LINES);
  localparam int BUS_SLOTS = 1 << SEL;
  localparam int LUT_CFG = 16 + 4 * SEL + 1;
  localparam int N_ROUTED = N_OUT + N_INT_OUT;
  localparam int CFG_BITS = N_LUT * LUT_CFG + N_ROUTED * SEL;

  logic [CFG_BITS-1:0] cfg_chain;
  logic [CFG_BITS-1:0] cfg;

  always_ff @(posedge clk) begin
    if (cfg_shift) cfg_chain <= {cfg_chain[CFG_BITS-2:0], cfg_in};
  end

  always_ff @(posedge clk) begin
    if (!rst_n) cfg <= '0;
    else if (cfg_update) cfg <= cfg_chain;
  end

  logic [N_LUT-1:0]     lut_comb;
  logic [N_LUT-1:0]     lut_reg;
  logic [N_LUT-1:0]     lut_out;
  logic [BUS_SLOTS-1:0] bus;
  logic [BUS_SLOTS-1:0] out_bus;
  logic [N_ROUTED-1:0]  routed;

  assign bus = BUS_SLOTS'({int_in, lut_reg, ext_in, 1'b0});
  assign out_bus = BUS_SLOTS'({int_in, lut_out, ext_in, 1'b0});

  for (genvar i = 0; i < N_LUT; i++) begin : g_lut
    localparam int BASE = i * LUT_CFG;
    logic [15:0] truth;
    logic [3:0]  in_val;

    assign truth = cfg[BASE +: 16];

    for (genvar k = 0; k < 4; k++) begin : g_in
      assign in_val[k] = bus[cfg[BASE + 16 + k * SEL +: SEL]];
    end

    assign lut_comb[i] = truth[in_val];

    always_ff @(posedge clk) begin
      if (!rst_n) lut_reg[i] <= 1'b0;
      else lut_reg[i] <= lut_comb[i];
    end

    assign lut_out[i] = cfg[BASE + 16 + 4 * SEL] ? lut_reg[i] : lut_comb[i];
  end

  for (genvar j = 0; j < N_ROUTED; j++) begin : g_out
    localparam int BASE = N_LUT * LUT_CFG + j * SEL;
    assign routed[j] = out_bus[cfg[BASE +: SEL]];
  end

  assign ext_out = routed[N_OUT-1:0];
  assign int_out = routed[N_ROUTED-1:N_OUT];
endmodule
