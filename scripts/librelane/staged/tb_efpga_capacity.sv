// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps
// Capacity/latency witness for the actual four-LUT fabric, not a ULPI controller.
module tb_efpga_capacity;
  logic clk;
  logic rst_n = 0;
  logic [7:0] ext_in = 0;
  wire [7:0] ext_out;
  logic [1:0] int_in = 0;
  wire [2:0] int_out;
  logic cfg_shift = 0, cfg_in = 0, cfg_update = 0;
  logic [175:0] image;
  br_efpga dut (.*);
  initial begin
    clk = 0;
    forever #8.333 clk = ~clk;
  end

  task automatic configure(input logic [175:0] bits);
    for (int i = 175; i >= 0; i--) begin
      @(negedge clk);
      cfg_shift = 1;
      cfg_in = bits[i];
    end
    @(negedge clk);
    cfg_shift = 0;
    cfg_update = 1;
    @(negedge clk);
    cfg_update = 0;
  endtask

  initial begin
    if ($bits(dut.lut_reg) != 4 || $bits(dut.cfg) != 176 || $bits(dut.cfg_chain) != 176)
      $fatal(1, "fabric capacity changed");
    repeat (2) @(negedge clk);
    rst_n = 1;
    // Eight direct routes exist, but none is a payload capture register.
    image = 0;
    for (int j = 0; j < 8; j++) image[132+j*4 +: 4] = 4'(j+1);
    configure(image);
    for (int value = 0; value < 256; value++) begin
      ext_in = 8'(value);
      #1;
      if (ext_out !== ext_in) $fatal(1, "direct byte route %0d", value);
      if (int_out !== 0) $fatal(1, "inactive internal routes not zero");
    end
    $display("EFPGA_DIRECT_PASS all 256 bytes, combinational only");

    // Each LUT captures one of four bits. Outputs 4..7 can only duplicate them.
    image = 0;
    for (int i = 0; i < 4; i++) begin
      image[i*33 +: 16] = 16'haaaa;
      image[i*33+16 +: 4] = 4'(i+1);
      image[i*33+32] = 1;
    end
    for (int j = 0; j < 8; j++) image[132+j*4 +: 4] = 4'(9+j%4);
    configure(image);
    for (int value = 0; value < 16; value++) begin
      @(negedge clk);
      ext_in = 8'(value);
      @(posedge clk);
      #1;
      if (ext_out !== {2{ext_in[3:0]}}) $fatal(1, "four-bit capture %0d", value);
      @(negedge clk);
      ext_in[7:4] = ~ext_in[7:4];
      #1;
      if (ext_out !== {2{ext_in[3:0]}}) $fatal(1, "upper input unexpectedly captured");
    end
    $display("EFPGA_REGISTER_PASS four independent bits, not an eight-bit ULPI RX latch");

    // Even when LUT0's output bypasses its register, LUT1 sees its registered
    // value. A LUT-to-LUT level is a clock of latency, not a combinational gate.
    image = 0;
    image[0 +: 16] = 16'haaaa;
    image[16 +: 4] = 1;
    image[33 +: 16] = 16'haaaa;
    image[49 +: 4] = 9;
    image[132 +: 4] = 9;
    image[136 +: 4] = 10;
    ext_in = 0;
    configure(image);
    repeat (2) @(negedge clk);
    ext_in[0] = 1;
    #1;
    if (ext_out[1:0] !== 2'b01) $fatal(1, "LUT feedback bypassed register");
    @(posedge clk);
    #1;
    if (ext_out[1:0] !== 2'b11) $fatal(1, "LUT feedback not clocked");
    $display("EFPGA_CAPACITY_PASS CFG_BITS=176 LUT4=4 payload_flops=4 LUT_hop=1_cycle");
    $finish;
  end
  initial begin
    #100000;
    $fatal(1, "capacity test timeout");
  end
endmodule
