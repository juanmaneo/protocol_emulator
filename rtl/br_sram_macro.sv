// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// Maps the br_sram interface onto the IHP CMOS5L macro RM_IHPSG13_1P_64x16_c2. The macro has
// separate enables, and its A_DLY pin must be tied high. Read and write are both enabled on every
// access, so a write also returns the new word, the same as br_sram.
module br_sram_macro (
    input  logic        clk,
    input  logic        ce,
    input  logic        we,
    input  logic [5:0]  addr,
    input  logic [15:0] wdata,
    output logic [15:0] rdata
);
  RM_IHPSG13_1P_64x16_c2 u_macro (
      .A_CLK (clk),
      .A_MEN (ce),
      .A_WEN (we),
      .A_REN (ce),
      .A_ADDR(addr),
      .A_DIN (wdata),
      .A_DLY (1'b1),
      .A_DOUT(rdata)
  );
endmodule
