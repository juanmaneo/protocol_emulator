// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_veryl_etpu_prefix #(
    parameter int ACC_W = 17
);
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [1:0] op = '0;
  logic [15:0] op_data = '0;
  logic out_valid;
  logic [31:0] out_data;
  logic [1:0][15:0] weights;
  logic [1:0][ACC_W-1:0] accumulators;
  logic [15:0] activation;
  logic [ACC_W-1:0] expected_row;
  integer seed = 999;

  always #5 clk = ~clk;
  etpu #(.ACC_W(ACC_W)) dut (.clk, .rst_n, .op, .op_data, .out_valid, .out_data);

  // Match the specified carry-save compression, then use a serial bit carry rather than
  // reproducing the DUT's parallel-prefix levels. Plain '+' would pessimistically turn
  // the entire four-state result into X and would not check preservation of known bits.
  function automatic logic [ACC_W-1:0] accumulate(
      input logic [ACC_W-1:0] old_value,
      input logic [15:0] weight_row,
      input logic [15:0] activations);
    logic [ACC_W-1:0] product0;
    logic [ACC_W-1:0] product1;
    logic [ACC_W-1:0] sum;
    logic [ACC_W-1:0] saved_carry;
    logic carry;
    product0 = ACC_W'($signed(weight_row[7:0])) * ACC_W'($signed(activations[7:0]));
    product1 = ACC_W'($signed(weight_row[15:8])) * ACC_W'($signed(activations[15:8]));
    sum = old_value ^ product0 ^ product1;
    saved_carry = ((old_value & product0) | (old_value & product1) |
                   (product0 & product1)) << 1;
    carry = 1'b0;
    for (int i = 0; i < ACC_W; i++) begin
      accumulate[i] = sum[i] ^ saved_carry[i] ^ carry;
      carry = (sum[i] & saved_carry[i]) | ((sum[i] ^ saved_carry[i]) & carry);
    end
  endfunction

  task automatic tick(input logic [1:0] code, input logic [15:0] data);
    @(negedge clk);
    op = code;
    op_data = data;
    @(posedge clk);
    #1;
  endtask

  task automatic issue(input logic [1:0] code, input logic [15:0] data);
    tick(code, data);
    tick(2'd0, 16'd0);
    tick(2'd0, 16'd0);
  endtask

  initial begin
    for (int trial = 0; trial < 64; trial++) begin
      @(negedge clk);
      rst_n = 1'b0;
      op = '0;
      repeat (2) @(negedge clk);
      rst_n = 1'b1;
      weights[0] = 16'($random(seed));
      weights[1] = 16'($random(seed));
      accumulators = '0;
      issue(2'd1, weights[0]);
      issue(2'd1, weights[1]);
      for (int stream = 0; stream < 4; stream++) begin
        activation = 16'($random(seed));
        if (trial % 4 == 1 && stream == 2) activation[trial % 16] = 1'bx;
        if (trial % 4 == 2 && stream == 2) activation[trial % 16] = 1'bz;
        for (int row = 0; row < 2; row++)
          accumulators[row] = accumulate(accumulators[row], weights[row], activation);
        issue(2'd2, activation);
      end
      for (int row = 0; row < 2; row++) begin
        tick(2'd3, 16'd0);
        tick(2'd0, 16'd0);
        expected_row = accumulators[row];
        if (out_valid !== 1'b1 ||
            out_data !== (expected_row[ACC_W-1] ? 32'd0 : 32'(expected_row)))
          $fatal(1, "FAIL: eTPU ACC_W=%0d trial=%0d row=%0d value=%h acc=%h",
                 ACC_W, trial, row, out_data, accumulators[row]);
        tick(2'd0, 16'd0);
      end
    end
    $display("PASS: 128 production eTPU prefix reads ACC_W=%0d including X/Z", ACC_W);
    $display("PASS");
    $finish;
  end
endmodule
