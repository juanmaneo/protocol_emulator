// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// br_cache as arbiter client 0, against the real br_sram_arbiter and br_sram. Arbiter client 1 is
// driven directly by the bench, standing in for another client whose writes the cache snoops.
// Cycle numbers in race() are relative to the cycle the cache accepts its request (cycle 0), so a
// foreign write can be placed in any cycle that can race the cache's read or hit.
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

  // A request accepted in this cycle. want_latency counts cycles from the accept cycle, which is
  // 1 for the cycle after it. want_grants is the number of SRAM accesses the request makes: a hit
  // makes none, and only a hit leaves the cache ready while it is outstanding.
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
      if (req_ready && want_grants != 0) begin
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

  // Client 1 writes or reads one word. Its response is registered, so it comes two cycles after
  // the grant.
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
    step();
    if (!arb_rsp_valid[1]) begin
      $display("FAIL %s: missing response", what);
      errors++;
    end else if (check_data && arb_rsp_data !== want_data) begin
      $display("FAIL %s: data got %h want %h", what, arb_rsp_data, want_data);
      errors++;
    end
    step();
  endtask

  // Accepts a read of `address` in cycle 0 and presents a foreign write of `foreign_data` to
  // `foreign_addr` in cycle foreign_at, so the arbiter grants client 1 in that cycle. Without other
  // contention the cache's miss is granted in cycle 1, so foreign_at = 2 is one cycle after the
  // grant and 3 is two cycles after it. The cache's response must come in cycle want_latency with
  // want_data. The loop runs in cycles -1 to 4, which covers a foreign write one cycle before the
  // accept as well as one three cycles after the grant.
  task automatic race(
      input string what,
      input logic [5:0] address,
      input int foreign_at,
      input logic [5:0] foreign_addr,
      input logic [15:0] foreign_data,
      input int want_latency,
      input logic [15:0] want_data
  );
    for (int t = -1; t <= 4; t++) begin
      req_valid = (t == 0);
      req_write = 1'b0;
      req_addr = address;
      c1_valid = (t == foreign_at);
      c1_write = (t == foreign_at);
      c1_addr = foreign_addr;
      c1_wdata = foreign_data;
      #1;
      if (t == 0 && !req_ready) begin
        $display("FAIL %s: cache not ready", what);
        errors++;
      end
      if (t == foreign_at && !arb_req_ready[1]) begin
        $display("FAIL %s: foreign write not granted", what);
        errors++;
      end
      if (rsp_valid !== (t == want_latency)) begin
        $display("FAIL %s: response in cycle %0d is %b", what, t, rsp_valid);
        errors++;
      end else if (t == want_latency && rsp_data !== want_data) begin
        $display("FAIL %s: data got %h want %h", what, rsp_data, want_data);
        errors++;
      end
      step();
    end
    req_valid = 1'b0;
    c1_valid = 1'b0;
    c1_write = 1'b0;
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

    cache_access("read miss 5", 1'b0, 6'd5, '0, 1'b1, 16'hA55A, 3, 1);
    cache_access("read hit 5", 1'b0, 6'd5, '0, 1'b1, 16'hA55A, 2, 0);

    // A write hit goes through to SRAM, updates the line, and ignores its own snoop. The write
    // response is the word written, since the SRAM is write-through.
    cache_access("write hit 5", 1'b1, 6'd5, 16'h1234, 1'b1, 16'h1234, 3, 1);
    cache_access("read hit after write 5", 1'b0, 6'd5, '0, 1'b1, 16'h1234, 2, 0);
    other_access("write-through 5", 1'b0, 6'd5, '0, 1'b1, 16'h1234);

    // A write from another client to the cached word invalidates it.
    other_access("foreign write 5", 1'b1, 6'd5, 16'hBEEF, 1'b0, '0);
    cache_access("read after snoop 5", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 3, 1);

    // A foreign write to another address on the same line leaves the line alone.
    other_access("foreign write 9", 1'b1, 6'd9, 16'h0909, 1'b0, '0);
    cache_access("read hit despite snoop 9", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 2, 0);

    // A write miss does not allocate or evict.
    cache_access("write miss 13", 1'b1, 6'd13, 16'h1313, 1'b1, 16'h1313, 3, 1);
    cache_access("hit after write miss", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 2, 0);
    cache_access("read miss 13", 1'b0, 6'd13, '0, 1'b1, 16'h1313, 3, 1);
    cache_access("read hit 13", 1'b0, 6'd13, '0, 1'b1, 16'h1313, 2, 0);

    // Conflict eviction.
    cache_access("read miss 9", 1'b0, 6'd9, '0, 1'b1, 16'h0909, 3, 1);
    cache_access("read miss evicted 5", 1'b0, 6'd5, '0, 1'b1, 16'hBEEF, 3, 1);

    // Coherence races on line 0 (addresses 12 and 16). Each race starts with the line invalid, or
    // valid for the hit cases, and the foreign write's cycle is given relative to the accept.
    other_access("seed 12", 1'b1, 6'd12, 16'h0012, 1'b0, '0);
    cache_access("read miss 12", 1'b0, 6'd12, '0, 1'b1, 16'h0012, 3, 1);
    cache_access("read hit 12", 1'b0, 6'd12, '0, 1'b1, 16'h0012, 2, 0);

    // Write one cycle before the accept: the snoop invalidates the line, so the read misses and
    // returns the new word, and the fill keeps it.
    race("write before accept", 6'd12, -1, 6'd12, 16'h1111, 3, 16'h1111);
    cache_access("hit after write before accept", 1'b0, 6'd12, '0, 1'b1, 16'h1111, 2, 0);

    // Write in the accept cycle (grant - 1): the miss is granted next cycle and sees the new word.
    other_access("invalidate 12", 1'b1, 6'd12, 16'h2222, 1'b0, '0);
    race("write in accept cycle", 6'd12, 0, 6'd12, 16'h3333, 3, 16'h3333);
    cache_access("hit after write in accept", 1'b0, 6'd12, '0, 1'b1, 16'h3333, 2, 0);

    // Write one cycle after the grant (g+1): it commits on the edge that captures the read data.
    // The response is the old word, and the fill must be dropped.
    other_access("invalidate 12", 1'b1, 6'd12, 16'h4444, 1'b0, '0);
    race("write at grant+1", 6'd12, 2, 6'd12, 16'h5555, 3, 16'h4444);
    cache_access("read after write at grant+1", 1'b0, 6'd12, '0, 1'b1, 16'h5555, 3, 1);
    cache_access("hit after that read", 1'b0, 6'd12, '0, 1'b1, 16'h5555, 2, 0);

    // Write two cycles after the grant (g+2): it commits on the edge that would store the fill.
    // The fill is blocked by the snoop in the response cycle.
    other_access("invalidate 12", 1'b1, 6'd12, 16'h6666, 1'b0, '0);
    race("write at grant+2", 6'd12, 3, 6'd12, 16'h7777, 3, 16'h6666);
    cache_access("read after write at grant+2", 1'b0, 6'd12, '0, 1'b1, 16'h7777, 3, 1);
    cache_access("hit after that read", 1'b0, 6'd12, '0, 1'b1, 16'h7777, 2, 0);

    // Write three cycles after the grant (g+3): the fill lands first, and the snoop removes it.
    other_access("invalidate 12", 1'b1, 6'd12, 16'h8888, 1'b0, '0);
    race("write at grant+3", 6'd12, 4, 6'd12, 16'h9999, 3, 16'h8888);
    cache_access("read after write at grant+3", 1'b0, 6'd12, '0, 1'b1, 16'h9999, 3, 1);
    cache_access("hit after that read", 1'b0, 6'd12, '0, 1'b1, 16'h9999, 2, 0);

    // A write to a different address at grant+1 does not block the fill of address 12.
    other_access("invalidate 12", 1'b1, 6'd12, 16'hCCCC, 1'b0, '0);
    race("other address at grant+1", 6'd12, 2, 6'd16, 16'h0A0A, 3, 16'hCCCC);
    cache_access("hit after other-address write", 1'b0, 6'd12, '0, 1'b1, 16'hCCCC, 2, 0);
    cache_access("read miss 16", 1'b0, 6'd16, '0, 1'b1, 16'h0A0A, 3, 1);

    // Hits. A foreign write in the accept cycle (c) or the next one (c+1) invalidates the line,
    // but the hit returns the word the line held when it was accepted.
    other_access("invalidate 12", 1'b1, 6'd12, 16'hDDDD, 1'b0, '0);
    cache_access("read miss 12 again", 1'b0, 6'd12, '0, 1'b1, 16'hDDDD, 3, 1);
    race("write in hit accept cycle", 6'd12, 0, 6'd12, 16'hAAAA, 2, 16'hDDDD);
    cache_access("read after hit-accept write", 1'b0, 6'd12, '0, 1'b1, 16'hAAAA, 3, 1);
    cache_access("hit after that read", 1'b0, 6'd12, '0, 1'b1, 16'hAAAA, 2, 0);
    race("write in hit accept+1", 6'd12, 1, 6'd12, 16'hBBBB, 2, 16'hAAAA);
    cache_access("read after hit+1 write", 1'b0, 6'd12, '0, 1'b1, 16'hBBBB, 3, 1);

    // Hits accepted in consecutive cycles respond in consecutive cycles. Line 0 holds 12 and line
    // 1 holds 5.
    req_valid = 1'b1;
    req_addr = 6'd12;
    #1;
    if (!req_ready) begin
      $display("FAIL back-to-back: first hit not ready");
      errors++;
    end
    step();
    req_addr = 6'd5;
    #1;
    if (!req_ready) begin
      $display("FAIL back-to-back: second hit not ready");
      errors++;
    end
    step();
    req_valid = 1'b0;
    if (!rsp_valid || rsp_data !== 16'hBBBB) begin
      $display("FAIL back-to-back: first response %b %h", rsp_valid, rsp_data);
      errors++;
    end
    step();
    if (!rsp_valid || rsp_data !== 16'hBEEF) begin
      $display("FAIL back-to-back: second response %b %h", rsp_valid, rsp_data);
      errors++;
    end
    step();
    if (rsp_valid) begin
      $display("FAIL back-to-back: extra response");
      errors++;
    end

    // A hit accepted in cycle c and a miss accepted in cycle c+1 respond in cycles c+2 and c+4.
    req_valid = 1'b1;
    req_addr = 6'd12;
    #1;
    step();
    req_addr = 6'd13;
    #1;
    step();
    req_valid = 1'b0;
    if (!rsp_valid || rsp_data !== 16'hBBBB) begin
      $display("FAIL hit then miss: hit response %b %h", rsp_valid, rsp_data);
      errors++;
    end
    step();
    if (rsp_valid) begin
      $display("FAIL hit then miss: response one cycle early");
      errors++;
    end
    step();
    if (!rsp_valid || rsp_data !== 16'h1313) begin
      $display("FAIL hit then miss: miss response %b %h", rsp_valid, rsp_data);
      errors++;
    end
    step();
    cache_access("read hit 13 after miss", 1'b0, 6'd13, '0, 1'b1, 16'h1313, 2, 0);

    // Synchronous reset invalidates every line.
    rst_n = 1'b0;
    step();
    rst_n = 1'b1;
    #1;
    cache_access("read miss after reset", 1'b0, 6'd12, '0, 1'b1, 16'hBBBB, 3, 1);

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
