// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

module tb_br_sram_arbiter;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [3:0] req_valid = '0;
  logic [3:0] req_write = '0;
  logic [3:0][5:0] req_addr = '0;
  logic [3:0][15:0] req_wdata = '0;
  logic [3:0] req_ready;
  logic [3:0] rsp_valid;
  logic [15:0] rsp_data;
  logic sram_ce;
  logic sram_we;
  logic [5:0] sram_addr;
  logic [15:0] sram_wdata;
  logic [15:0] sram_rdata;
  int errors = 0;

  always #5 clk = ~clk;

  br_sram_arbiter dut (
      .clk,
      .rst_n,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .sram_ce,
      .sram_we,
      .sram_addr,
      .sram_wdata,
      .sram_rdata
  );

  br_sram memory (
      .clk,
      .ce(sram_ce),
      .we(sram_we),
      .addr(sram_addr),
      .wdata(sram_wdata),
      .rdata(sram_rdata)
  );

  task automatic check_grant(
      input string what,
      input logic [3:0] want_ready,
      input logic want_ce,
      input logic want_we,
      input logic [5:0] want_addr,
      input logic [15:0] want_wdata
  );
    if (req_ready !== want_ready) begin
      $display("FAIL %s grant: got %b want %b", what, req_ready, want_ready);
      errors++;
    end
    if (sram_ce !== want_ce || sram_we !== want_we ||
        sram_addr !== want_addr || sram_wdata !== want_wdata) begin
      $display("FAIL %s SRAM request: ce=%b we=%b addr=%0d data=%h", what,
               sram_ce, sram_we, sram_addr, sram_wdata);
      errors++;
    end
  endtask

  task automatic check_response(
      input string what,
      input logic [3:0] want_valid,
      input logic check_data,
      input logic [15:0] want_data
  );
    if (rsp_valid !== want_valid) begin
      $display("FAIL %s response tag: got %b want %b", what, rsp_valid, want_valid);
      errors++;
    end
    if (check_data && rsp_data !== want_data) begin
      $display("FAIL %s response data: got %h want %h", what, rsp_data, want_data);
      errors++;
    end
  endtask

  task automatic tick_response(
      input string what,
      input logic [3:0] want_valid,
      input logic check_data,
      input logic [15:0] want_data
  );
    @(posedge clk);
    #1;
    check_response(what, want_valid, check_data, want_data);
  endtask

  initial begin
    repeat (2) @(posedge clk);
    #1;
    check_grant("reset", '0, 1'b0, 1'b0, '0, '0);
    check_response("reset", '0, 1'b0, '0);
    rst_n = 1'b1;

    #1;
    check_grant("idle", '0, 1'b0, 1'b0, '0, '0);
    tick_response("idle", '0, 1'b0, '0);

    req_addr[0] = 6'd10;
    req_addr[1] = 6'd11;
    req_addr[2] = 6'd12;
    req_addr[3] = 6'd13;
    req_wdata[0] = 16'hA001;
    req_wdata[1] = 16'hB102;
    req_wdata[2] = 16'hC203;
    req_wdata[3] = 16'hD304;
    req_write = 4'b1111;
    req_valid = 4'b1111;

    for (int client = 0; client < 4; client++) begin
      #1;
      check_grant($sformatf("contended write %0d", client), 4'b0001 << client,
                  1'b1, 1'b1, req_addr[client], req_wdata[client]);
      tick_response($sformatf("write response %0d", client), 4'b0001 << client,
                    1'b0, '0);
    end

    req_valid = '0;
    req_write = '0;
    #1;
    check_grant("idle after writes", '0, 1'b0, 1'b0, '0, '0);
    tick_response("idle after writes", '0, 1'b0, '0);

    req_valid = 4'b1111;
    for (int client = 0; client < 4; client++) begin
      #1;
      check_grant($sformatf("contended read %0d", client), 4'b0001 << client,
                  1'b1, 1'b0, req_addr[client], '0);
      tick_response($sformatf("read response %0d", client), 4'b0001 << client,
                    1'b1, req_wdata[client]);
    end

    req_valid = '0;
    #1;
    check_grant("final idle", '0, 1'b0, 1'b0, '0, '0);
    tick_response("final idle", '0, 1'b0, '0);

    req_valid = 4'b0001;
    #1;
    check_grant("single request before reset", 4'b0001, 1'b1, 1'b0,
                req_addr[0], '0);
    tick_response("response before reset", 4'b0001, 1'b1, req_wdata[0]);

    req_valid = 4'b1111;
    rst_n = 1'b0;
    #1;
    check_grant("reset with requests", '0, 1'b0, 1'b0, '0, '0);
    tick_response("reset clears response", '0, 1'b0, '0);
    req_valid = '0;
    rst_n = 1'b1;

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
