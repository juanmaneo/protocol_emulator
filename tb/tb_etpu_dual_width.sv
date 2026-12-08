// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Checks ACC_W propagation through etpu_dual with values whose result differs at 16 and 32 bits.
module tb_etpu_dual_width;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic start = 1'b0;
  logic busy;
  logic done;
  logic a_req_valid;
  logic a_req_write;
  logic [5:0] a_req_addr;
  logic [15:0] a_req_wdata;
  logic a_rsp_valid = 1'b0;
  logic [15:0] a_rsp_data = '0;
  logic b_req_valid;
  logic b_req_write;
  logic [5:0] b_req_addr;
  logic [15:0] b_req_wdata;
  logic b_rsp_valid = 1'b0;
  logic [15:0] b_rsp_data = '0;
  logic [15:0] mem [64];
  int cycles;

  always #5 clk = ~clk;

  etpu_dual #(
      .ACC_W(16)
  ) dut (
      .clk,
      .rst_n,
      .start,
      .sel(1'b0),
      .base_addr(6'd0),
      .stream_addr(6'd2),
      .stream_count(6'd1),
      .result_addr(6'd10),
      .busy,
      .done,
      .a_req_valid,
      .a_req_write,
      .a_req_addr,
      .a_req_wdata,
      .a_req_ready(1'b1),
      .a_rsp_valid,
      .a_rsp_data,
      .b_req_valid,
      .b_req_write,
      .b_req_addr,
      .b_req_wdata,
      .b_req_ready(1'b1),
      .b_rsp_valid,
      .b_rsp_data
  );

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      a_rsp_valid <= 1'b0;
      a_rsp_data <= '0;
      b_rsp_valid <= 1'b0;
      b_rsp_data <= '0;
    end else begin
      a_rsp_valid <= a_req_valid;
      b_rsp_valid <= b_req_valid;
      if (a_req_valid) begin
        if (a_req_write) mem[a_req_addr] <= a_req_wdata;
        a_rsp_data <= a_req_write ? a_req_wdata : mem[a_req_addr];
      end
      if (b_req_valid) begin
        if (b_req_write) mem[b_req_addr] <= b_req_wdata;
        b_rsp_data <= b_req_write ? b_req_wdata : mem[b_req_addr];
      end
    end
  end

  initial begin
    for (int i = 0; i < 64; i++) mem[i] = '0;
    mem[0] = 16'h8080;
    mem[1] = 16'h8080;
    mem[2] = 16'h8080;
    repeat (2) @(posedge clk);
    #1 rst_n = 1'b1;
    @(posedge clk);
    #1 start = 1'b1;
    @(posedge clk);
    #1 start = 1'b0;

    cycles = 0;
    while (busy && cycles < 100) begin
      @(posedge clk);
      #1;
      cycles++;
    end
    if (busy || !done) $fatal(1, "eTPU dual timed out or missed done");
    if (mem[10] !== 16'h0000 || mem[11] !== 16'h0000 ||
        mem[12] !== 16'h0000 || mem[13] !== 16'h0000)
      $fatal(1, "ACC_W=16 result mismatch: %h %h %h %h",
             mem[10], mem[11], mem[12], mem[13]);
    $display("PASS");
    $finish;
  end
endmodule
