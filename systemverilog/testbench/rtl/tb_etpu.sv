// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for systemverilog/rtl/etpu.sv. It replays the operations written by
// `etpu <ops-file> --hex <dir>` and compares {out_valid, out_data} after every clock with the
// expected words from the Rust model. It prints PASS or FAIL, and exits through $fatal on error.
// The RTL registers the operation port, so expected word i is the output after the clock that
// samples operation i, which shows operation i-1. A READ's result therefore appears on the next
// word, and a file should end with a NOP to check the last READ.
//
// ACC_W is the accumulator width, 32 by default. To test a narrower unit, run the model with
// `etpu <ops-file> --acc-width N --hex <dir>` and simulate with `-Ptb_etpu.ACC_W=N`.
//
// Plusargs: +OPS=<dir>/ops.hex  one 5-digit word per line: opcode in bits [17:16], data in [15:0]
//           +EXPECTED=<dir>/expected.hex  one 9-digit word per line: valid in bit 32, data below
// Both files are read to end of file (no $readmemh, which warns when a file is shorter than the
// array), and must hold the same number of words, at most MAX_OPS.
module tb_etpu #(
    parameter int ACC_W = 32
);
  localparam int MAX_OPS = 4096;

  logic        clk = 1'b0;
  logic        rst_n = 1'b0;
  logic [1:0]  op = 2'd0;
  logic [15:0] op_data = '0;
  logic        out_valid;
  logic [31:0] out_data;

  etpu #(
      .ACC_W(ACC_W)
  ) dut (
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

  // Reads hex words from PATH into ops (WHICH = 0) or expected (WHICH = 1) until end of file and
  // returns how many were read. Stops with FAIL if the file cannot be opened, holds a token that
  // is not a hex word, or has more than MAX_OPS words.
  function automatic integer load(input reg [8*256-1:0] path, input bit which);
    integer      fd;
    integer      n;
    logic [32:0] word;
    fd = $fopen(path, "r");
    if (fd == 0) begin
      $display("FAIL: cannot open %0s", path);
      $fatal(1);
    end
    n = 0;
    while ($fscanf(fd, "%h", word) == 1) begin
      if (n == MAX_OPS) begin
        $display("FAIL: %0s has more than %0d words", path, MAX_OPS);
        $fatal(1);
      end
      if (which) expected[n] = word;
      else ops[n] = word[17:0];
      n++;
    end
    if (!$feof(fd)) begin
      $display("FAIL: %0s: word %0d is not hex", path, n);
      $fatal(1);
    end
    $fclose(fd);
    return n;
  endfunction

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

    count = load(ops_path, 1'b0);
    if (load(expected_path, 1'b1) != count) begin
      $display("FAIL: %0s and %0s hold different numbers of words", ops_path, expected_path);
      $fatal(1);
    end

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
