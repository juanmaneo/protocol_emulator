// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Compare both diagnostic entrypoints against the unchanged eTPU public interface.
module tb_br_etpu_compat;
  logic clk;
  always #5 clk = ~clk;
  logic rst_n = 1'b0;
  logic start = 1'b0;
  logic sel = 1'b0;
  logic [5:0] base_addr = 6'd0;
  logic [5:0] stream_addr = 6'd16;
  logic [5:0] stream_count = 6'd2;
  logic [5:0] result_addr = 6'd32;
  logic a_req_ready = 1'b0;
  logic a_rsp_valid;
  logic [15:0] a_rsp_data;
  logic b_req_ready = 1'b0;
  logic b_rsp_valid;
  logic [15:0] b_rsp_data;
  wire [2:0] busy, done, a_req_valid, a_req_write, b_req_valid, b_req_write;
  wire [5:0] a_req_addr [2:0];
  wire [15:0] a_req_wdata [2:0];
  wire [5:0] b_req_addr [2:0];
  wire [15:0] b_req_wdata [2:0];
  wire [49:0] observed [2:0];
  int completions;
  int a_reads;
  int b_reads;
  int a_writes;
  int b_writes;

`define ETPU_PORTS(N) \
      .clk, .rst_n, .start, .sel, .base_addr, .stream_addr, .stream_count, .result_addr, \
      .busy(busy[N]), .done(done[N]), \
      .a_req_valid(a_req_valid[N]), .a_req_write(a_req_write[N]), \
      .a_req_addr(a_req_addr[N]), .a_req_wdata(a_req_wdata[N]), \
      .a_req_ready, .a_rsp_valid, .a_rsp_data, \
      .b_req_valid(b_req_valid[N]), .b_req_write(b_req_write[N]), \
      .b_req_addr(b_req_addr[N]), .b_req_wdata(b_req_wdata[N]), \
      .b_req_ready, .b_rsp_valid, .b_rsp_data
  etpu_dual reference_etpu (`ETPU_PORTS(0));
  br_etpu_corner corner (`ETPU_PORTS(1));
  br_etpu1 compatibility (`ETPU_PORTS(2));
`undef ETPU_PORTS

  for (genvar n = 0; n < 3; n++) begin : g_observe
    assign observed[n] = {busy[n], done[n], a_req_valid[n], a_req_write[n],
                          a_req_addr[n], a_req_wdata[n], b_req_valid[n],
                          b_req_write[n], b_req_addr[n], b_req_wdata[n]};
  end

  always @(posedge clk) begin
    a_rsp_valid <= rst_n && a_req_valid[0] && a_req_ready;
    b_rsp_valid <= rst_n && b_req_valid[0] && b_req_ready;
    a_rsp_data <= {10'b0, a_req_addr[0]} ^ 16'h1234;
    b_rsp_data <= {10'b0, b_req_addr[0]} ^ 16'h5678;
    if (rst_n) begin
      if (done[0]) completions <= completions + 1;
      if (a_req_valid[0] && a_req_ready) begin
        if (a_req_write[0]) a_writes <= a_writes + 1;
        else a_reads <= a_reads + 1;
      end
      if (b_req_valid[0] && b_req_ready) begin
        if (b_req_write[0]) b_writes <= b_writes + 1;
        else b_reads <= b_reads + 1;
      end
    end
  end

  initial begin
    clk = 1'b0;
    a_rsp_valid = 1'b0;
    b_rsp_valid = 1'b0;
    a_rsp_data = '0;
    b_rsp_data = '0;
    completions = 0;
    a_reads = 0;
    b_reads = 0;
    a_writes = 0;
    b_writes = 0;
    for (int cycle = 0; cycle < 900; cycle++) begin
      @(negedge clk);
      if (observed[1] !== observed[0] || observed[2] !== observed[0])
        $fatal(1, "FAIL: diagnostic public ports differ at cycle %0d", cycle);
      $display("TRACE %0d %b %b %b", cycle, observed[0], observed[1], observed[2]);
      rst_n = cycle >= 3 && cycle != 415 && cycle != 416;
      start = cycle % 100 == 10;
      sel = (cycle / 100) % 2 != 0;
      stream_count = 6'((cycle / 100) % 4);
      a_req_ready = cycle % 7 != 0;
      b_req_ready = cycle % 5 != 0;
    end
    if (completions < 8 || a_reads == 0 || b_reads == 0 || a_writes == 0 || b_writes == 0)
      $fatal(1, "FAIL: missing completion or selected-port read/write coverage");
    $display("COUNTS completions=%0d a_reads=%0d b_reads=%0d a_writes=%0d b_writes=%0d",
             completions, a_reads, b_reads, a_writes, b_writes);
    $display("PASS");
    $finish;
  end
endmodule
