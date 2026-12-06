// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// Self-checking test for rtl/etpu.sv. It replays the operations written by
// `etpu <ops-file> --hex <dir>` and compares {out_valid, out_data} after every clock with the
// expected words from the Rust model. It prints PASS or FAIL, and exits through $fatal on error.
//
// Plusargs: +OPS=<dir>/ops.hex  one 5-digit word per line: opcode in bits [17:16], data in [15:0]
//           +EXPECTED=<dir>/expected.hex  one 9-digit word per line: valid in bit 32, data below
module tb_etpu;
  localparam int MAX_OPS = 4096;
  // READ with nonzero data is not a valid operation, so this word marks the unused entries.
  localparam logic [17:0] END_OF_OPS = 18'h3FFFF;

  logic        clk = 1'b0;
  logic        rst_n = 1'b0;
  logic [1:0]  op = 2'd0;
  logic [15:0] op_data = '0;
  logic        out_valid;
  logic [31:0] out_data;

  etpu dut (
      .clk      (clk),
      .rst_n    (rst_n),
      .op       (op),
      .op_data  (op_data),
      .out_valid(out_valid),
      .out_data (out_data)
  );

  always #5 clk = ~clk;

  logic [17:0] ops      [MAX_OPS];
  logic [32:0] expected [MAX_OPS];

  initial begin : run
    reg [8*256-1:0] ops_path;
    reg [8*256-1:0] expected_path;
    integer         count;
    integer         i;
    integer         errors;

    if (!$value$plusargs("OPS=%s", ops_path) || !$value$plusargs("EXPECTED=%s", expected_path)) begin
      $display("FAIL: missing +OPS= or +EXPECTED=");
      $fatal(1);
    end

    for (i = 0; i < MAX_OPS; i++) begin
      ops[i] = END_OF_OPS;
      expected[i] = '0;
    end
    $readmemh(ops_path, ops);
    $readmemh(expected_path, expected);

    count = 0;
    while (count < MAX_OPS && ops[count] != END_OF_OPS) count++;

    rst_n = 1'b0;
    repeat (2) @(posedge clk);
    #1 rst_n = 1'b1;

    errors = 0;
    for (i = 0; i < count; i++) begin
      #1;
      op = ops[i][17:16];
      op_data = ops[i][15:0];
      @(posedge clk);
      #1;
      if ({out_valid, out_data} !== expected[i][32:0]) begin
        $display("FAIL cycle %0d: got valid=%b data=%08h want %h", i, out_valid, out_data,
                 expected[i]);
        errors++;
      end
    end

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
