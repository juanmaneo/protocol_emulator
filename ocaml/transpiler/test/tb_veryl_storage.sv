// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_veryl_storage;
  logic clk = 1'b0;
  always #5 clk = ~clk;
  logic write_enable = 1'b0;
  logic [1:0] address = 2'b00;
  logic [7:0] data = 8'h00;
  wire [7:0] native_up, native_down, native_up_old, native_down_old;
  wire [7:0] generated_up, generated_down, generated_up_old, generated_down_old;
  logic [7:0] expected [0:3];
  logic [7:0] expected_old;
  integer checks = 0;
  integer remaining;

  reference_storage native_dut (
      .clk, .write_enable, .address, .data,
      .ascending(native_up), .descending(native_down),
      .ascending_old(native_up_old), .descending_old(native_down_old)
  );
  veryl_storage generated_dut (
      .clk, .write_enable, .address, .data,
      .ascending(generated_up), .descending(generated_down),
      .ascending_old(generated_up_old), .descending_old(generated_down_old)
  );

  task automatic check_values();
    if ({native_up, native_down, native_up_old, native_down_old} !==
        {expected[address], expected[address], expected_old, expected_old})
      $fatal(1, "FAIL: native numeric unpacked indexing or old-state read");
    if ({generated_up, generated_down, generated_up_old, generated_down_old} !==
        {expected[address], expected[address], expected_old, expected_old})
      $fatal(1, "FAIL: generated numeric unpacked indexing or old-state read");
    checks++;
  endtask

  initial begin
    #1;
    check_values();
    for (int cycle = 0; cycle < 1024; cycle++) begin
      @(negedge clk);
      address = 2'(cycle);
      write_enable = cycle % 7 != 6;
      remaining = cycle / 4;
      for (int bit_index = 0; bit_index < 8; bit_index++) begin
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
      if (write_enable) begin
        expected_old = expected[address];
        expected[address] = data;
      end
      #1;
      check_values();
    end
    $display("PASS: %0d ascending/descending storage checks, including X/Z and NBA old-state reads", checks);
    $display("PASS");
    $finish;
  end
endmodule
