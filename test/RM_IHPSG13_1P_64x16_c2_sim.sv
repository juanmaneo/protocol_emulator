// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Simulation stand-in for the IHP CMOS5L macro RM_IHPSG13_1P_64x16_c2, used by the cocotb RTL run
// because CI does not install the PDK. It follows the behaviour that rtl/br_sram_macro.sv relies on:
// write-through (A_DOUT holds the written word) and a registered read. Unwritten words are X, as in
// rtl/br_sram.sv. Physical checks use the PDK model, not this file.
module RM_IHPSG13_1P_64x16_c2 (
    input  logic        A_CLK,
    input  logic        A_MEN,
    input  logic        A_WEN,
    input  logic        A_REN,
    input  logic [5:0]  A_ADDR,
    input  logic [15:0] A_DIN,
    input  logic        A_DLY,
    output logic [15:0] A_DOUT
);
  logic [15:0] mem[64];

  always_ff @(posedge A_CLK) begin
    if (A_MEN && A_DLY) begin
      if (A_WEN) mem[A_ADDR] <= A_DIN;
      A_DOUT <= A_WEN ? A_DIN : mem[A_ADDR];
    end
  end
endmodule
