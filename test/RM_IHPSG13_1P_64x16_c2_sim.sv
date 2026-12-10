// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns / 1ps
// Simulation stand-in for the IHP CMOS5L macro RM_IHPSG13_1P_64x16_c2, used by the cocotb RTL run
// because CI does not install the PDK. Its behaviour is the PDK functional model (SRAM_1P_behavioral
// in RM_IHPSG13_1P_core_behavioral.v) without the timing specify block:
//   MEN and WEN: the word is written. With REN too, DOUT takes DIN in the same cycle (write-through).
//   MEN and REN, not WEN: DOUT takes the word.
//   Otherwise nothing changes, and DOUT holds. A word that was never written reads as X.
// A_DLY does not gate anything. The PDK requires it tied high and stops the simulation otherwise, and
// so does this model. test_sram_macro.py checks this file and the PDK model with the same vectors.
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
  logic [15:0] dr;

  assign A_DOUT = dr;

  initial begin
    #0;
    if (A_DLY !== 1'b1) begin
      $display("%m ERROR: A_DLY must be tied to 1'b1 (saw %b) at time %0t.", A_DLY, $time);
      $stop;
    end
  end

  always @(A_DLY) begin
    if (A_DLY !== 1'b1) begin
      $display("%m ERROR: A_DLY must remain 1'b1 (observed %b) at time %0t.", A_DLY, $time);
      $stop;
    end
  end

  always_ff @(posedge A_CLK) begin
    if (A_MEN && A_WEN) begin
      mem[A_ADDR] <= A_DIN;
      if (A_REN) dr <= A_DIN;
    end else if (A_MEN && A_REN) begin
      dr <= mem[A_ADDR];
    end
  end
endmodule
