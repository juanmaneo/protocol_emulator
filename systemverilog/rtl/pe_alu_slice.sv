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
    output logic       group_p,
    output logic [1:0] zero_by_cin,
    output logic       zero_sel_out
);

  logic [3:0] s_inv;
  logic [3:0] g;
  logic [3:0] p;
  logic [3:0] c;
  logic [3:0] f_arith;
  logic [3:0] f_logic;
  logic [3:0] c_zero;
  logic       arithmetic_zero0;
  logic       arithmetic_zero1;
  logic       logic_zero;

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

  // Keep both zero candidates independent of cin across the ALU boundary; the nibble
  // selects only after its inter-slice carry arrives. This is a binary arithmetic identity,
  // not preservation of the old result reduction's arbitrary X/Z propagation.
  assign c_zero[0] = 1'b0;
  assign c_zero[1] = g[0];
  assign c_zero[2] = g[1] | (p[1] & g[0]);
  assign c_zero[3] = g[2] | (p[2] & g[1]) | (p[2] & p[1] & g[0]);
  assign arithmetic_zero0 = ((p ^ c_zero) == 4'b0000);
  // R + S_eff + 1 wraps to zero exactly when S_eff is the complement of R.
  assign arithmetic_zero1 = &p;
  assign logic_zero = (f_logic == 4'b0000);
  // Bit 0 assumes cin=0, bit 1 assumes cin=1; logic operations ignore carry.
  assign zero_by_cin = fn[2] ? {2{logic_zero}} : {arithmetic_zero1, arithmetic_zero0};

  // The carry out of a slice whose sum is all zero: each sum bit p ^ c is 0 only when c = p,
  // so the carry out is g | (p & p) = r | s_inv of bit 3. The slice above selects its zero
  // candidate with this instead of the real carry. When this slice's sum is not zero, the
  // whole result is not zero either, so the candidate selected above does not matter. The
  // zero flag therefore never waits for the carry prefix tree.
  assign zero_sel_out = r[3] | s_inv[3];

  // fn 0..3 are the adder operations; fn 4..7 are logic operations.
  assign f = fn[2] ? f_logic : f_arith;
endmodule
