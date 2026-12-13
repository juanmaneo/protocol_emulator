// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One 4-bit slice of the datapath ALU. The caller combines each slice's group generate/propagate
// terms to compute inter-slice carries. Logic operations pass the carry through unchanged.
//
// The carry is written from generate and propagate terms of the operands, not as `r + s + cin`.
module pe_alu_slice (
    input  logic [2:0] fn,
    input  logic [3:0] r,
    input  logic [3:0] s,
    input  logic       cin,
    output logic [3:0] f,
    output logic       group_g,
    output logic       group_p
);

  logic [3:0] s_inv;
  logic [3:0] g;
  logic [3:0] p;
  logic [3:0] c;
  logic [3:0] f_arith;
  logic [3:0] f_logic;

  // Subtraction is R + ~S + carry_in: fn 2 (SUB) and 3 (SBC).
  assign s_inv   = s ^ {4{fn[1] & ~fn[2]}};
  assign g       = r & s_inv;
  assign p       = r ^ s_inv;

  // c[i] is the carry into bit i; cin is the last term of each.
  assign c[0]    = cin;
  assign c[1]    = g[0] | (p[0] & cin);
  assign c[2]    = g[1] | (p[1] & g[0]) | (p[1] & p[0] & cin);
  assign c[3]    = g[2] | (p[2] & g[1]) | (p[2] & p[1] & g[0]) | (p[2] & p[1] & p[0] & cin);
  assign f_arith = p ^ c;

  // A logic operation (fn 4..7) passes the carry through: it generates nothing and propagates.
  assign group_g = !fn[2] && (g[3] | (p[3] & g[2]) | (p[3] & p[2] & g[1]) | (p[3] & p[2] & p[1] & g[0]));
  assign group_p = fn[2] || (&p);

  assign f_logic = (fn == pe_pkg::ALU_AND) ? (r & s)
                 : (fn == pe_pkg::ALU_OR)  ? (r | s)
                 : (fn == pe_pkg::ALU_XOR) ? (r ^ s)
                 :                   (r & ~s);

  // fn 0..3 are the adder operations; fn 4..7 are logic operations.
  assign f = fn[2] ? f_logic : f_arith;
endmodule
