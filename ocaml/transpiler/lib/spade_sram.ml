(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Explicit functional binding, not a parser exception for timing/checking code.
   The source model and PDK remain independent simulation references. *)
let name = "RM_IHPSG13_1P_64x16_c2"
let requirements = [name, "A_DLY", 1]

let source = {|module RM_IHPSG13_1P_64x16_c2 (
  input logic A_CLK, A_MEN, A_WEN, A_REN,
  input logic [5:0] A_ADDR,
  input logic [15:0] A_DIN,
  input logic A_DLY,
  output logic [15:0] A_DOUT
);
  logic [15:0] mem[64];
  logic [15:0] dr;
  assign A_DOUT = dr;
  always_ff @(posedge A_CLK) begin
    if (A_MEN && A_WEN) begin
      mem[A_ADDR] <= A_DIN;
      if (A_REN) dr <= A_DIN;
    end else if (A_MEN && A_REN) dr <= mem[A_ADDR];
  end
endmodule
|}
