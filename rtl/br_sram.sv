// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// Single-port bridge SRAM model, 64 words of 16 bits, with a one-cycle read. It is modelled on
// the IHP CMOS5L macro RM_IHPSG13_1P_64x16_c2 (see docs/verification.md). The macro is not
// instantiated here. The macro has separate A_MEN, A_REN and A_WEN pins and a mandatory A_DLY pin
// that must be tied to 1, so a hardened bridge must map this model onto those pins.
module br_sram #(
    parameter int WORDS = 64,
    parameter int WIDTH = 16
) (
    input  logic                       clk,
    input  logic                       ce,
    input  logic                       we,
    input  logic [$clog2(WORDS)-1:0]   addr,
    input  logic [WIDTH-1:0]           wdata,
    output logic [WIDTH-1:0]           rdata
);
  logic [WIDTH-1:0] mem [WORDS];

  always_ff @(posedge clk) begin
    if (ce) begin
      if (we) mem[addr] <= wdata;
      rdata <= mem[addr];
    end
  end
endmodule
