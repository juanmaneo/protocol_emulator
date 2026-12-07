// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// br_cache as arbiter client 0, against the real br_sram_arbiter and br_sram. Arbiter client 1 is
// driven directly by the bench, standing in for another client whose writes the cache snoops.
// Inputs change 1 time unit after a rising edge and outputs are sampled at that point.
module tb_br_cache;
  localparam int LINES = 4;

  logic clk;
  logic rst_n = 1'b0;

  logic req_valid = 1'b0;
  logic req_write = 1'b0;
  logic [5:0] req_addr = '0;
  logic [15:0] req_wdata = '0;
  logic req_ready;
  logic rsp_valid;
  logic [15:0] rsp_data;

  logic c1_valid = 1'b0;
  logic c1_write = 1'b0;
  logic [5:0] c1_addr = '0;
  logic [15:0] c1_wdata = '0;

  logic cache_arb_valid;
  logic cache_arb_write;
  logic [5:0] cache_arb_addr;
  logic [15:0] cache_arb_wdata;

  logic [3:0] arb_req_valid;
  logic [3:0] arb_req_write;
  logic [3:0][5:0] arb_req_addr;
  logic [3:0][15:0] arb_req_wdata;
  logic [3:0] arb_req_ready;
  logic [3:0] arb_rsp_valid;
  logic [15:0] arb_rsp_data;
  logic snoop_valid;
  logic [5:0] snoop_addr;
  logic [1:0] snoop_client;
  logic sram_ce;
  logic sram_we;
  logic [5:0] sram_addr;
  logic [15:0] sram_wdata;
  logic [15:0] sram_rdata;

  int errors = 0;
  int cache_grants;

  initial begin
    clk = 1'b0;
    forever #5 clk = ~clk;
  end

  assign arb_req_valid = {2'b00, c1_valid, cache_arb_valid};
  assign arb_req_write = {2'b00, c1_write, cache_arb_write};
  assign arb_req_addr = {6'd0, 6'd0, c1_addr, cache_arb_addr};
  assign arb_req_wdata = {16'd0, 16'd0, c1_wdata, cache_arb_wdata};

  br_cache #(
      .LINES(LINES),
      .CLIENT_ID(2'd0)
  ) dut (
      .clk,
      .rst_n,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .arb_req_valid(cache_arb_valid),
      .arb_req_write(cache_arb_write),
      .arb_req_addr(cache_arb_addr),
      .arb_req_wdata(cache_arb_wdata),
      .arb_req_ready(arb_req_ready[0]),
      .arb_rsp_valid(arb_rsp_valid[0]),
      .arb_rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client
  );

  br_sram_arbiter arbiter (
      .clk,
      .rst_n,
      .req_valid(arb_req_valid),
      .req_write(arb_req_write),
      .req_addr(arb_req_addr),
      .req_wdata(arb_req_wdata),
      .req_ready(arb_req_ready),
      .rsp_valid(arb_rsp_valid),
      .rsp_data(arb_rsp_data),
      .snoop_valid,
      .snoop_addr,
      .snoop_client,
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

  // Counts the SRAM accesses the cache makes, so the checks can tell hits from misses.
  always @(posedge clk) begin
    if (!rst_n) cache_grants <= 0;
    else if (cache_arb_valid && arb_req_ready[0]) cache_grants <= cache_grants + 1;
  end

  task automatic step;
    @(posedge clk);
    #1;
    if (arb_req_ready[3:2] != 2'b00 || arb_rsp_valid[3:2] != 2'b00) begin
      $display("FAIL idle arbiter clients saw activity");
      errors++;
    end
  endtask

  task automatic cache_access(
      input string what,
      input logic write_request,
      input logic [5:0] address,
      input logic [15:0] data,
      input logic check_data,
      input logic [15:0] want_data,
      input int want_latency,
      input int want_grants
  );
    int latency;
    int grants_before;

    grants_before = cache_grants;
    req_valid = 1'b1;
    req_write = write_request;
    req_addr = address;
    req_wdata = data;
    #1;
    if (!req_ready) begin
      $display("FAIL %s: cache not ready", what);
      errors++;
    end
    step();
    req_valid = 1'b0;
    req_write = 1'b0;

    latency = 1;
    while (!rsp_valid && latency < 10) begin
      if (req_ready) begin
        $display("FAIL %s: ready while a request is outstanding", what);
        errors++;
      end
      step();
      latency++;
    end

    if (!rsp_valid) begin
      $display("FAIL %s: response timeout", what);
      errors++;
    end else begin
      if (check_data && rsp_data !== want_data) begin
        $display("FAIL %s: data got %h want %h", what, rsp_data, want_data);
        errors++;
      end
      if (latency != want_latency) begin
        $display("FAIL %s: latency got %0d want %0d", what, latency, want_latency);
        errors++;
      end
    end
    step();
    if (rsp_valid) begin
      $display("FAIL %s: response held longer than one cycle", what);
      errors++;
    end
    if (cache_grants - grants_before != want_grants) begin
      $display("FAIL %s: SRAM accesses got %0d want %0d", what,
               cache_grants - grants_before, want_grants);
      errors++;
    end
  endtask

  task automatic other_access(
      input string what,
      input logic write_request,
      input logic [5:0] address,
      input logic [15:0] data,
      input logic check_data,
      input logic [15:0] want_data
  );
    c1_valid = 1'b1;
    c1_write = write_request;
    c1_addr = address;
    c1_wdata = data;
    #1;
    if (!arb_req_ready[1]) begin
      $display("FAIL %s: other client not granted", what);
      errors++;
    end
    if (write_request && !(snoop_valid && snoop_addr == address && snoop_client == 2'd1)) begin
      $display("FAIL %s: missing snoop broadcast", what);
      errors++;
    end
    step();
    c1_valid = 1'b0;
    c1_write = 1'b0;
    if (!arb_rsp_valid[1]) begin
      $display("FAIL %s: missing response", what);
      errors++;
    end else if (check_data && arb_rsp_data !== want_data) begin
      $display("FAIL %s: data got %h want %h", what, arb_rsp_data, want_data);
      errors++;
    end
    step();
  endtask

  initial begin
    step();
    step();
    if (req_ready || rsp_valid || cache_arb_valid) begin
      $display("FAIL reset: cache outputs active");
      errors++;
    end
    rst_n = 1'b1;
    #1;

    // Seed SRAM from the other client. Addresses 5, 9, and 13 share line 1 when LINES is 4.
    other_access("seed 5", 1'b1, 6'd5, 16'hA55A, 1'b0, '0);
    other_access("seed 9", 1'b1, 6'd9, 16'hCAFE, 1'b0, '0);

    cache_access("read miss 5", 1'b0, 6'd5, '0, 1'b1, 16'hA55A, 2, 1);
    cache_access("read hit 5", 1'b0, 6'd5, '0, 1'b1, 16'hA55A, 1, 0);

    // A write hit goes through to SRAM, updates the line, and ignores its own snoop.
    cache_access("write hit 5", 1'b1, 6'd5, 16'h1234, 1'b1, 16'hA55A, 2, 1);
    cache_access("read hit after write 5", 1'b0, 6'd5, '0, 1'b1, 16'h1234, 1, 0);
    other_access("write-through 5", 1'b0, 6'd5, '0, 1'b1, 16'h1234);

    // A write from another client to the cached word invalidates it.
    other_access("foreign write 5", 1'b1, 6'd5, 16'hBEEF, 1'b0, '0);
    cache_access("read after snoop 5", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 2, 1);

    // A foreign write to another address on the same line leaves the line alone.
    other_access("foreign write 9", 1'b1, 6'd9, 16'h0909, 1'b0, '0);
    cache_access("read hit despite snoop 9", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 1, 0);

    // A write miss does not allocate or evict.
    cache_access("write miss 13", 1'b1, 6'd13, 16'h1313, 1'b0, '0, 2, 1);
    cache_access("hit after write miss", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 1, 0);
    cache_access("read miss 13", 1'b0, 6'd13, '0, 1'b1, 16'h1313, 2, 1);
    cache_access("read hit 13", 1'b0, 6'd13, '0, 1'b1, 16'h1313, 1, 0);

    // Conflict eviction.
    cache_access("read miss 9", 1'b0, 6'd9, '0, 1'b1, 16'h0909, 2, 1);
    cache_access("read miss evicted 5", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 2, 1);

    // Refill race: another client's write commits on the same edge that the cache takes its
    // refill. The client gets the old word, and the line must not be filled with it.
    other_access("seed 12", 1'b1, 6'd12, 16'h0012, 1'b0, '0);
    req_valid = 1'b1;
    req_addr = 6'd12;
    step();
    req_valid = 1'b0;
    step();
    // The cache's refill response is visible this cycle; drive the foreign write now.
    c1_valid = 1'b1;
    c1_write = 1'b1;
    c1_addr = 6'd12;
    c1_wdata = 16'h1212;
    #1;
    if (!(rsp_valid && rsp_data === 16'h0012 && arb_req_ready[1] && snoop_valid)) begin
      $display("FAIL refill race setup: rsp=%b data=%h grant=%b snoop=%b",
               rsp_valid, rsp_data, arb_req_ready[1], snoop_valid);
      errors++;
    end
    step();
    c1_valid = 1'b0;
    c1_write = 1'b0;
    step();
    cache_access("read after refill race 12", 1'b0, 6'd12, '0, 1'b1, 16'h1212, 2, 1);
    cache_access("read hit 12", 1'b0, 6'd12, '0, 1'b1, 16'h1212, 1, 0);

    // Synchronous reset invalidates every line.
    rst_n = 1'b0;
    step();
    rst_n = 1'b1;
    #1;
    cache_access("read miss after reset", 1'b0, 6'd12, '0, 1'b1, 16'h1212, 2, 1);

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
