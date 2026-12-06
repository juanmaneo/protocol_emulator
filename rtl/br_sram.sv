// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// Single-port bridge SRAM model, 64 words of 16 bits. Its interface and one-cycle read match
// the IHP SG13G2 macro RM_IHPSG13_1P_64x16_c2 (see docs/verification.md). The macro is not
// instantiated here: this behavioural model is for simulation and for the eFPGA bridge. A
// hardened design must replace it with the macro and tie the macro's A_DLY input high.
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
