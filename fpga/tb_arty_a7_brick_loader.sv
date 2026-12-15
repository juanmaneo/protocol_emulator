// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Independent byte-interface checks: a partial replacement must never become executable.
module tb_arty_a7_brick_loader;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic load = 1'b0;
  logic byte_valid = 1'b0;
  logic [7:0] byte_data = '0;
  wire imem_we;
  wire [5:0] imem_addr;
  wire [15:0] imem_data;
  wire [3:0] cfg_shift;
  wire cfg_bit;
  wire [3:0] cfg_update;
  wire [3:0] out_sel;
  wire program_loaded;
  int writes = 0;
  logic [15:0] image [64];
  string scenario;

  arty_a7_brick_loader dut (
      .clk,
      .rst_n,
      .load,
      .byte_valid,
      .byte_data,
      .imem_we,
      .imem_addr,
      .imem_data,
      .cfg_shift,
      .cfg_bit,
      .cfg_update,
      .out_sel,
      .program_loaded
  );

  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (imem_we) begin
      image[imem_addr] = imem_data;
      writes = writes + 1;
    end
  end

  task automatic tick;
    @(posedge clk);
    #1;
  endtask

  task automatic send_byte(input logic [7:0] value);
    @(negedge clk);
    byte_valid = 1'b1;
    byte_data = value;
    tick();
    @(negedge clk);
    byte_valid = 1'b0;
    tick();
  endtask

  task automatic begin_image;
    send_byte(8'h00);
  endtask

  task automatic send_payload(input int count);
    for (int index = 0; index < count; index++) begin
      send_byte(index[0] ? 8'(index / 2) : 8'hA5);
    end
  endtask

  task automatic check_loaded(input logic expected);
    if (program_loaded !== expected) begin
      $fatal(1, "FAIL: %s must have program_loaded=%b, got %b", scenario,
             expected, program_loaded);
    end
  endtask

  task automatic complete_image;
    int before_writes;
    before_writes = writes;
    begin_image();
    send_payload(127);
    check_loaded(1'b0);
    send_byte(8'd63);
    check_loaded(1'b1);
    if (writes != before_writes + 64) begin
      $fatal(1, "FAIL: a complete image must write exactly 64 words");
    end
    for (int index = 0; index < 64; index++) begin
      if (image[index] !== (16'hA500 | 16'(index))) begin
        $fatal(1, "FAIL: word %0d must retain high-byte-first data, got %h",
               index, image[index]);
      end
    end
  endtask

  initial begin
    #100_000;
    $fatal(1, "FAIL: loader regression timed out");
  end

  initial begin
    if (!$value$plusargs("CASE=%s", scenario)) scenario = "reload";
    tick();
    check_loaded(1'b0);
    @(negedge clk);
    rst_n = 1'b1;
    load = 1'b1;
    tick();

    if (scenario == "reload") begin
      complete_image();
      // Reset, view commands and entering load mode alone must preserve an intact image.
      @(negedge clk);
      rst_n = 1'b0;
      tick();
      check_loaded(1'b1);
      @(negedge clk);
      rst_n = 1'b1;
      send_byte(8'h26);
      check_loaded(1'b1);
      if (out_sel !== 4'd6) $fatal(1, "FAIL: view command must still select view 6");
      begin_image();
      check_loaded(1'b0);
      send_payload(3);
      @(negedge clk);
      load = 1'b0;
      tick();
      check_loaded(1'b0);
      @(negedge clk);
      rst_n = 1'b0;
      tick();
      check_loaded(1'b0);
      @(negedge clk);
      rst_n = 1'b1;
      load = 1'b1;
      tick();
    end else if (scenario == "drop" || scenario == "reset") begin
      begin_image();
      send_payload(127);
      @(negedge clk);
      byte_valid = 1'b1;
      byte_data = 8'd63;
      if (scenario == "drop") load = 1'b0;
      else rst_n = 1'b0;
      #1;
      if (imem_we !== 1'b0) begin
        $fatal(1, "FAIL: a final byte coinciding with %s must not write IMEM", scenario);
      end
      tick();
      check_loaded(1'b0);
      if (writes != 63) $fatal(1, "FAIL: an aborted image must contain only 63 written words");
      @(negedge clk);
      byte_valid = 1'b0;
      load = 1'b0;
      rst_n = 1'b0;
      tick();
      @(negedge clk);
      load = 1'b1;
      rst_n = 1'b1;
      tick();
    end else begin
      $fatal(1, "FAIL: unknown CASE=%s", scenario);
    end

    complete_image();
    @(negedge clk);
    load = 1'b0;
    tick();
    check_loaded(1'b1);
    if ({cfg_shift, cfg_update, cfg_bit} !== 9'b0) begin
      $fatal(1, "FAIL: IMEM loading must not generate fabric configuration traffic");
    end
    $display("PASS");
    $finish;
  end
endmodule
