// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Public Brick ports and real synchronous SRAM; no hierarchy access or test hooks.
module tb_br_sram_host_params #(
    parameter int N_EXT = 1,
    parameter int N_OUT = 1,
    parameter bit SRAM_HOST = 1'b0
);
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic imem_we = 1'b0;
  logic [5:0] imem_addr = '0;
  logic [15:0] imem_data = '0;
  logic [7:0] pins_out;
  logic trap;
  logic [3:0] cfg_in = '0;
  logic [3:0] host_control = '0;
  logic [3:0][N_EXT-1:0] ext_in;
  logic [3:0][N_OUT-1:0] ext_out;
  logic [1:0] host_status;

  assign ext_in = {{(2*N_EXT){1'b0}}, N_EXT'(host_control), {N_EXT{1'b0}}};
  assign host_status = 2'(ext_out[1]);
  always #(1000.0 / 192.0) clk = ~clk;

  br_brick #(
      .N_EXT(N_EXT),
      .N_OUT(N_OUT),
      .SRAM_HOST(SRAM_HOST)
  ) dut (
      .clk,
      .rst_n,
      .pins_in(8'd0),
      .pins_out,
      .pc(),
      .imem_we,
      .imem_addr,
      .imem_data,
      .trap,
      .trap_pc(),
      .trap_word(),
      .carry_lo_in(1'b0),
      .carry_hi_out(),
      .zero_lo_in(1'b1),
      .zero_hi_out(),
      .shl_lo_in_f(1'b0),
      .shl_lo_in_q(1'b0),
      .shl_hi_out_f(),
      .shl_hi_out_q(),
      .shr_hi_in_f(1'b0),
      .shr_hi_in_q(1'b0),
      .shr_lo_out_f(),
      .shr_lo_out_q(),
      .flag_c_hi_in(1'b0),
      .flag_z_hi_in(1'b0),
      .flag_c_lo_out(),
      .flag_z_lo_out(),
      .ext_in,
      .ext_out,
      .cfg_shift(4'd0),
      .cfg_in,
      .cfg_update(4'd0),
      .etpu_busy(),
      .etpu_done()
  );

  task automatic check(input bit ok, input string message);
    if (!ok) $fatal(1, "FAIL: %s (N_EXT=%0d N_OUT=%0d SRAM_HOST=%0d)",
                    message, N_EXT, N_OUT, SRAM_HOST);
  endtask

  task automatic tick;
    @(posedge clk);
    #1;
    check(trap === 1'b0, "CPU trapped in SRAM regression");
    check(ext_out[3:2] === '0, "unused output lanes are not zero");
    if (!SRAM_HOST) check(ext_out[1] === '0, "disabled host drove its output lane");
  endtask

  task automatic access_half(input bit write_access, input logic [5:0] address,
                             input logic [15:0] data, input logic [15:0] expected);
    logic [22:0] command_word;
    logic [15:0] response;
    command_word = {write_access, address, data};
    host_control = '0;
    tick();
    for (int bit_index = 22; bit_index >= 0; bit_index--) begin
      host_control = {1'b1, (bit_index == 0), 1'b1, command_word[bit_index]};
      tick();
    end
    check(host_status[0] === 1'b1, "host did not accept its final command bit");
    host_control = 4'b1000;
    for (int clocks = 0; clocks < 8 && host_status[0] !== 1'b0; clocks++) tick();
    check(host_status[0] === 1'b0, "host SRAM response timed out");
    response = '0;
    for (int bit_index = 15; bit_index >= 0; bit_index--) begin
      response[bit_index] = host_status[1];
      host_control = 4'b1010;
      tick();
    end
    check(response === expected, "host SRAM response/bit order differs from expected halfword");
    host_control = '0;
    tick();
  endtask

  initial begin
    tick();
    cfg_in[3] = 1'b1;
    imem_we = 1'b1;
    for (int address = 0; address < 64; address++) begin
      imem_addr = 6'(address);
      case (address)
        0: imem_data = 16'hc05a; // LDI r0, 5A
        1: imem_data = 16'hf810; // ST r0, word 16 (two physical SRAM cells)
        2: imem_data = 16'hf110; // LD r1, word 16
        3: imem_data = 16'h9200; // OUT r1
        4: imem_data = 16'h8004;
        default: imem_data = 16'he000;
      endcase
      tick();
    end
    imem_we = 1'b0;
    if (SRAM_HOST) begin
      access_half(1, 6'd63, 16'hcafe, 16'hcafe);
      access_half(0, 6'd63, 16'd0, 16'hcafe);
    end
    rst_n = 1'b1;
    repeat (150) tick();
    check(pins_out === 8'h5a, "CPU store/load through real SRAM did not produce 5A");
    if (SRAM_HOST) begin
      access_half(0, 6'd32, 16'd0, 16'h005a);
      access_half(0, 6'd33, 16'd0, 16'h0000);
      access_half(0, 6'd63, 16'd0, 16'hcafe);
    end
    $display("PASS");
    $finish;
  end

  initial begin
    #100000;
    $fatal(1, "FAIL: Brick parameter regression watchdog");
  end
endmodule
