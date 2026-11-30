// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// One 4-bit slice of the datapath ALU. Slices are chained through `cin` and `cout`, so
// the carry ripples from slice 0 upwards. Logic operations pass `cin` through to `cout`;
// only the top slice's carry is used, and only by arithmetic operations.
module pe_alu_slice (
    input  logic [2:0] fn,
    input  logic [3:0] r,
    input  logic [3:0] s,
    input  logic       cin,
    output logic [3:0] f,
    output logic       cout
);

  logic [3:0] s_inv;
  logic [4:0] sum;
  logic [3:0] f_logic;

  // Subtraction is R + ~S + carry_in.
  assign s_inv   = (fn == pe_pkg::ALU_SUB || fn == pe_pkg::ALU_SBC) ? ~s : s;
  assign sum     = {1'b0, r} + {1'b0, s_inv} + {4'b0, cin};
  assign f_logic = (fn == pe_pkg::ALU_AND) ? (r & s)
                 : (fn == pe_pkg::ALU_OR)  ? (r | s)
                 : (fn == pe_pkg::ALU_XOR) ? (r ^ s)
                 :                   (r & ~s);

  // fn 0..3 are the adder operations; fn 4..7 are logic operations.
  assign f    = fn[2] ? f_logic : sum[3:0];
  assign cout = fn[2] ? cin : sum[4];
endmodule
