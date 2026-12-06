// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// Stand-in for the IHP CMOS5L macro RM_IHPSG13_1P_64x16_c2, for lint and synthesis checks only.
// The real module comes from the PDK and is not project RTL. The body only has to use every port
// and drive the output, so the lint does not warn about the stand-in itself.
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
  logic [15:0] reg_q;

  always_ff @(posedge A_CLK) begin
    if (A_MEN && A_DLY) reg_q <= A_WEN ? A_DIN ^ {10'b0, A_ADDR} : {10'b0, A_ADDR} + {15'b0, A_REN};
  end

  assign A_DOUT = reg_q;
endmodule
