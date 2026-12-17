// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps
module cocotb_dut(input wire [7:0] a, output wire [7:0] q);
    cocotb_input_variable leaf(.a(a), .q(q));
endmodule

module cocotb_input_variable(
    input var logic [7:0] a,
    output var logic [7:0] q
);
    assign q = a;
endmodule
