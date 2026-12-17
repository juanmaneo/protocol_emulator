// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps
module net_input_driver(input wire a, output wire q);
  assign a = 1'b1;
  assign q = a;
endmodule
module test;
  tri a;
  wire q;
  pulldown(a);
  net_input_driver leaf(a, q);
  initial begin
    #1;
    if (a !== 1'b1 || q !== 1'b1) $fatal(1, "net input's internal driver must propagate outward");
    $display("PASS: genuine net input coercion retained");
    $finish;
  end
endmodule
