// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Top level of the SRAM macro unit tests (test_sram_macro.py). It passes the macro's ports through
// and ties A_DLY high, as systemverilog/rtl/br_sram_macro.sv does, so the tests drive only the enables and data.
`timescale 1ns / 1ps

module tb_sram_macro (
    input  logic        clk,
    input  logic        men,
    input  logic        wen,
    input  logic        ren,
    input  logic [5:0]  addr,
    input  logic [15:0] din,
    output logic [15:0] dout
);
  RM_IHPSG13_1P_64x16_c2 u_macro (
      .A_CLK (clk),
      .A_MEN (men),
      .A_WEN (wen),
      .A_REN (ren),
      .A_ADDR(addr),
      .A_DIN (din),
      .A_DLY (1'b1),
      .A_DOUT(dout)
  );
endmodule
