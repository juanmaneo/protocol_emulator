// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps
module variable_input_leaf(
  input var logic clk,
  input var logic [7:0] a,
  output var logic [7:0] direct_q,
  output var logic [7:0] sampled,
  output var logic [7:0] previous
);
  assign direct_q = a;
  always @(posedge clk) begin
    sampled <= a;
    previous <= sampled;
  end
endmodule

module variable_input_unused(input var logic [7:0] a);
endmodule

module variable_input_signed(input var logic signed [3:0] a,
                             output var logic signed [7:0] q);
  assign q = a;
endmodule

module variable_input_two_state(input var bit [7:0] a,
                                output var logic [7:0] q);
  assign q = a;
endmodule

module test;
  logic clk = 0;
  logic [7:0] stimulus;
  wire [7:0] a = stimulus;
  wire [7:0] direct_q, sampled, previous, signed_q, two_state_q;
  logic [7:0] expected_old = 'x;
  logic [7:0] patterns [0:7];
  bit [7:0] expected_two_state;
  integer checks = 0;
  variable_input_leaf leaf(clk, a, direct_q, sampled, previous);
  variable_input_unused unused(a);
  variable_input_signed signed_leaf(a[3:0], signed_q);
  variable_input_two_state two_state_leaf(a, two_state_q);
  initial begin
    patterns[0] = 8'h00;
    patterns[1] = 8'hff;
    patterns[2] = 8'h80;
    patterns[3] = 8'h07;
    patterns[4] = 8'b10xz01zx;
    patterns[5] = 'x;
    patterns[6] = 'z;
    patterns[7] = 8'h55;
    for (integer i = 0; i < 8; i = i + 1) begin
      stimulus = patterns[i];
      expected_two_state = stimulus;
      #1;
      if (direct_q !== stimulus) $fatal(1, "variable input lost four-state value at %0d", i);
      if (signed_q !== {{4{stimulus[3]}}, stimulus[3:0]}) $fatal(1, "signed variable input extension at %0d", i);
      if (two_state_q !== expected_two_state) $fatal(1, "two-state port conversion at %0d", i);
      clk = 1;
      #1;
      if (sampled !== stimulus) $fatal(1, "sampled variable input at %0d", i);
      if (previous !== expected_old) $fatal(1, "nonblocking old-state input read at %0d", i);
      expected_old = stimulus;
      clk = 0;
      #1;
      checks = checks + 5;
    end
    $display("PASS variable inputs: %0d four-state/signed/two-state/old-state checks", checks);
    $finish;
  end
endmodule
