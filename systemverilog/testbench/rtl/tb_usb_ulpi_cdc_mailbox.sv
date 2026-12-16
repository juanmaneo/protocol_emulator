// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_usb_ulpi_cdc_mailbox #(
    parameter int WIDTH = 9,
    parameter int SRC_HALF = 5,
    parameter int DST_HALF = 7
);
  logic src_clk = 1'b0;
  logic dst_clk = 1'b0;
  logic dst_running = 1'b1;
  initial forever #(SRC_HALF) src_clk = !src_clk;
  initial begin
    #2;
    forever begin
      #(DST_HALF);
      if (dst_running) dst_clk = !dst_clk;
    end
  end
  logic rst_n = 1'b0;
  logic src_valid = 1'b0;
  logic src_ready;
  logic [WIDTH-1:0] src_data = '0;
  logic dst_valid;
  logic dst_ready = 1'b0;
  logic [WIDTH-1:0] dst_data;
  logic stalled = 1'b0;
  logic [WIDTH-1:0] held = '0;
  int sent = 0;
  int received = 0;
  int dst_cycles = 0;
  int total_received = 0;
  int src_edges = 0;
  int dst_edges = 0;
`ifdef ULPI_NETLIST
  usb_ulpi_cdc_mailbox dut (
`else
  usb_ulpi_cdc_mailbox #(.WIDTH(WIDTH)) dut (
`endif
      .src_clk, .dst_clk, .rst_n, .src_valid, .src_ready, .src_data,
      .dst_valid, .dst_ready, .dst_data
  );
  function automatic logic [WIDTH-1:0] pattern(input int index_value);
    return WIDTH'((index_value * 37) ^ (index_value >> 2) ^ 32'hb5);
  endfunction
  initial forever begin
    @(posedge src_clk);
    src_edges = src_edges + 1;
    $display("TRACE source %0d %b %b", src_edges, rst_n, src_ready);
    if (!rst_n) begin
      sent = 0;
      if (src_ready !== 1'b0) $fatal(1, "FAIL: reset must block source");
    end else if (src_valid && src_ready) sent = sent + 1;
  end
  initial forever begin
    @(posedge dst_clk);
    dst_edges = dst_edges + 1;
    $display("TRACE dest %0d %b %b %x", dst_edges, rst_n, dst_valid, dst_data);
    if (!rst_n) begin
      received = 0;
      stalled = 1'b0;
      if (dst_valid !== 1'b0) $fatal(1, "FAIL: reset must block destination");
    end else begin
      if (stalled && (dst_valid !== 1'b1 || dst_data !== held))
        $fatal(1, "FAIL: CDC word changed during backpressure");
      stalled = dst_valid && !dst_ready;
      held = dst_data;
      if (dst_valid && dst_ready) begin
        if (dst_data !== pattern(received))
          $fatal(1, "FAIL: independent CDC sequence scoreboard expected index %0d", received);
        received = received + 1;
        total_received = total_received + 1;
        if (received > sent) $fatal(1, "FAIL: CDC duplicated an unaccepted word");
      end
    end
  end
  initial forever begin
    @(negedge dst_clk);
    dst_cycles = dst_cycles + 1;
    dst_ready = rst_n && ((dst_cycles % 11) >= 5);
  end
  task automatic reset_both;
    @(negedge src_clk);
    rst_n = 1'b0;
    src_valid = 1'b0;
    repeat (5) @(negedge src_clk);
    repeat (5) @(negedge dst_clk);
    rst_n = 1'b1;
  endtask
  task automatic send_words(input int count);
    for (int index_value = 0; index_value < count; index_value = index_value + 1) begin
      @(negedge src_clk);
      src_data = pattern(index_value);
      src_valid = 1'b1;
      @(posedge src_clk);
      while (!src_ready) @(posedge src_clk);
    end
    @(negedge src_clk);
    src_valid = 1'b0;
    wait (received == count);
    repeat (8) @(negedge src_clk);
    if (sent != count || received != count) $fatal(1, "FAIL: CDC count mismatch");
  endtask
  initial begin
    #200000;
    $fatal(1, "FAIL: CDC bench deadline");
  end
  initial begin
    reset_both();
    send_words(48);
    // Freeze the destination with one word in flight. No second acceptance is
    // possible until it restarts, and reset then discards the pending word.
    @(negedge dst_clk);
    dst_running = 1'b0;
    @(negedge src_clk);
    src_valid = 1'b1;
    src_data = pattern(48);
    @(posedge src_clk);
    while (!src_ready) @(posedge src_clk);
    @(negedge src_clk);
    src_data = pattern(49);
    repeat (12) begin
      @(negedge src_clk);
      if (src_ready !== 1'b0) $fatal(1, "FAIL: stopped destination did not backpressure");
    end
    src_valid = 1'b0;
    rst_n = 1'b0;
    dst_running = 1'b1;
    reset_both();
    send_words(48);
    $display("COUNTS CDC width=%0d src=%0d dst=%0d delivered=%0d", WIDTH, SRC_HALF, DST_HALF, total_received);
    $display("PASS");
    $finish;
  end
endmodule
