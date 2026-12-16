// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_veryl_constant_controls #(
    parameter int W = 8
);
  localparam int RESULT_W = 7 * W + 5;
  logic clk = 1'b0;
  logic [W-1:0] data = '0;
  logic [W-1:0] old_data = 'x;
  wire [RESULT_W-1:0] native_result [0:1];
  wire [RESULT_W-1:0] generated_result [0:1];
  integer checks = 0;
  integer remaining;

  always #5 clk = ~clk;
  always @(posedge clk) old_data <= data;

  for (genvar mode = 0; mode < 2; mode++) begin : g_mode
    reference_constant_controls #(.W(W), .REGISTERED(mode)) native_dut (
        .clk, .data,
        .scalar(native_result[mode][7*W+4]),
        .zero_word(native_result[mode][7*W+3:6*W+4]),
        .ones_word(native_result[mode][6*W+3:5*W+4]),
        .unknown_word(native_result[mode][5*W+3:4*W+4]),
        .highz_word(native_result[mode][4*W+3:3*W+4]),
        .extended(native_result[mode][3*W+3:2*W]),
        .forwarded(native_result[mode][2*W-1:W]),
        .initialized(native_result[mode][W-1:0])
    );
    veryl_constant_controls #(.W(W), .REGISTERED(mode)) generated_dut (
        .clk, .data,
        .scalar(generated_result[mode][7*W+4]),
        .zero_word(generated_result[mode][7*W+3:6*W+4]),
        .ones_word(generated_result[mode][6*W+3:5*W+4]),
        .unknown_word(generated_result[mode][5*W+3:4*W+4]),
        .highz_word(generated_result[mode][4*W+3:3*W+4]),
        .extended(generated_result[mode][3*W+3:2*W]),
        .forwarded(generated_result[mode][2*W-1:W]),
        .initialized(generated_result[mode][W-1:0])
    );
  end

  task automatic check_values();
    logic [RESULT_W-1:0] expected;
    for (int mode = 0; mode < 2; mode++) begin
      if (mode == 0)
        expected = {1'b0, {W{1'b0}}, {W{1'b1}}, {W{1'bx}}, {W{1'bz}},
                    {(W+3){1'b1}}, 1'b0, {W{1'b1}}, {W{1'b1}}};
      else
        expected = {old_data[0], old_data, ~old_data, old_data, old_data,
                    {4{old_data[W-1]}}, old_data, old_data, {W{1'b1}}};
      if (native_result[mode] !== expected)
        $fatal(1, "FAIL: native constant controls W=%0d mode=%0d got=%h expected=%h",
               W, mode, native_result[mode], expected);
      if (generated_result[mode] !== expected)
        $fatal(1, "FAIL: generated constant controls W=%0d mode=%0d got=%h expected=%h",
               W, mode, generated_result[mode], expected);
      checks++;
    end
  endtask

  initial begin
    #1;
    check_values();
    for (int cycle = 0; cycle < 256; cycle++) begin
      @(negedge clk);
      remaining = cycle;
      for (int bit_index = 0; bit_index < W; bit_index++) begin
        case (remaining % 4)
          0: data[bit_index] = 1'b0;
          1: data[bit_index] = 1'b1;
          2: data[bit_index] = 1'bx;
          3: data[bit_index] = 1'bz;
        endcase
        remaining = remaining / 4;
      end
      #1;
      check_values();
      @(posedge clk);
      #1;
      check_values();
    end
    $display("PASS: %0d constant/registered checks W=%0d, including signed fill, X/Z and child inputs",
             checks, W);
    $display("PASS");
    $finish;
  end
endmodule
