// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for pe_cache_hier (eight L1s, four L2s, one L3 and the bridge adapter) on four
// real br_bridge instances (eFPGA unconfigured and idle), simulated with the PDK behavioural macro
// model (-DFUNCTIONAL). The bench drives the CPU port and, standing in for other agents, clients 1
// and 2 of every bridge. Inputs change 1 time unit after a rising edge and outputs are sampled at
// that point. Prints exactly PASS on success.
//
// Reference model: every write that reaches an SRAM (from any client, seen on the bridge snoops)
// bumps a version number of that 16-bit word and records the value in a short history. A CPU read
// passes if each half equals a value the word held between the acceptance edge and the response,
// which allows a read to be ordered before or after a concurrent foreign write (and a torn
// 32-bit read, see pe_cache_hier), but never a stale value. Directed tests without concurrent
// foreign traffic check the exact value and the latency of each path. Window tests put one foreign
// write on the word of a bridge read in the cycle after its grant (g+1) or two cycles after it
// (g+2). The CPU read must return the old word in LAT_COLD cycles, and the next read must miss at
// every level and at the bridge for the written half, then return the new word.
//
// Lockstep: every cycle the eight L1s must agree on state, readiness, responses, up requests, hit,
// valid bits and tags, and so must the four L2s. Two directed tests force one copy to disagree and
// check that the checker sees it and that the hierarchy stalls instead of diverging.
module tb_pe_cache_hier #(
    parameter int L1_LINES = 1,
    parameter int L2_LINES = 2,
    parameter int L3_LINES = 4
);
  localparam int HIST = 16;
  localparam int OP_LIMIT = 100;
  localparam int RANDOM_OPS = 4000;
  // Latencies, in cycles from the acceptance edge (1 = the cycle right after it). The L3 issues to
  // the bridge in cycle LAT_L3. SRAM_RSP is the grant-to-response delay of the arbiter (its macro
  // read is registered). A bridge cache hit responds two cycles after its accept: both hit halves
  // take LAT_L3 + 4. For a mixed hit/miss, the first miss takes SRAM_RSP + 1 cycles after bridge
  // accept; the second half is accepted in the low response cycle on a hit, or the next cycle after
  // a miss. Two misses or writes each take SRAM_RSP + 1 cycles from their accept.
  localparam int LAT_L1 = 1;
  localparam int LAT_L2 = 2;
  localparam int LAT_L3 = 3;
  localparam int SRAM_RSP = 2;
  localparam int LAT_BRIDGE_HIT = LAT_L3 + 4;
  localparam int LAT_HI_MISS = LAT_L3 + 3 + SRAM_RSP;
  localparam int LAT_LO_MISS = LAT_L3 + 4 + SRAM_RSP;
  localparam int LAT_COLD = LAT_L3 + 3 + 2 * SRAM_RSP;
  localparam int LAT_WRITE = LAT_COLD;

  logic clk = 1'b0;
  logic rst_n = 1'b0;

  logic        req_valid = 1'b0;
  logic        req_write = 1'b0;
  logic [6:0]  req_addr = '0;
  logic [31:0] req_wdata = '0;
  logic        req_ready;
  logic        rsp_valid;
  logic [31:0] rsp_data;

  logic [3:0]       br_req_valid;
  logic [3:0]       br_req_write;
  logic [3:0][5:0]  br_req_addr;
  logic [3:0][15:0] br_req_wdata;
  logic [3:0]       br_req_ready;
  logic [3:0]       br_rsp_valid;
  logic [3:0][15:0] br_rsp_data;
  logic [3:0]       snoop_valid;
  logic [3:0][5:0]  snoop_addr;
  logic [3:0][1:0]  snoop_client;
  logic [3:0][15:0] commit_data;

  // Window probes: client 0 read grants of each bridge and their word addresses, and the bridge
  // cache's line valid bits (two lines, indexed by the half).
  logic [3:0]       br_rd_grant;
  logic [3:0][5:0]  br_rd_addr;
  logic [3:0][1:0]  br_line_valid;

  // Foreign writers: index [b][0] is client 1 of bridge b, [b][1] client 2.
  logic                  fw_valid [4][2];
  logic [5:0]            fw_addr [4][2];
  logic [15:0]           fw_wdata [4][2];
  logic [2:0]            bridge_ready [4];
  logic [3:0]            bridge_rsp_valid [4];
  int                    fw_count [4][2];
  logic                  rand_foreign = 1'b0;

  // Reference memory: 16-bit word {bridge, word} of the four SRAMs; CPU word a is {a, half}.
  logic [15:0]  mem [256];
  int unsigned  ver [256];
  logic [15:0]  hist [256][HIST];

  int     errors = 0;
  int     ops_done = 0;
  int     rsp_cycles = 0;
  int     foreign_commits = 0;
  // Clock edges so far, and the cycle of the last foreign write committed on each bridge.
  int     cyc = 0;
  int     last_fw_cyc [4];
  int     l1_hits = 0;
  int     l2_hits = 0;
  int     l3_hits = 0;
  int     reads = 0;
  logic   expect_mismatch = 1'b0;
  int     mismatches_seen = 0;
  integer seed = 32'h5eed_cace;
  integer fw_seed = 32'h0f0e_1234;
  logic [4:0] hot [8] = '{5'd0, 5'd1, 5'd2, 5'd3, 5'd8, 5'd9, 5'd16, 5'd17};

  always #5 clk = ~clk;

  pe_cache_hier #(
      .L1_LINES(L1_LINES),
      .L2_LINES(L2_LINES),
      .L3_LINES(L3_LINES)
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
      .br_req_valid,
      .br_req_write,
      .br_req_addr,
      .br_req_wdata,
      .br_req_ready,
      .br_rsp_valid,
      .br_rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client
  );

  for (genvar b = 0; b < 4; b++) begin : g_br
    logic [7:0] ext_out;

    br_bridge u_bridge (
        .clk,
        .rst_n,
        .ext_in      (8'd0),
        .ext_out     (ext_out),
        .cfg_shift   (1'b0),
        .cfg_in      (1'b0),
        .cfg_update  (1'b0),
        .req_valid   ({fw_valid[b][1], fw_valid[b][0], br_req_valid[b]}),
        .req_write   ({2'b11, br_req_write[b]}),
        .req_addr    ({fw_addr[b][1], fw_addr[b][0], br_req_addr[b]}),
        .req_wdata   ({fw_wdata[b][1], fw_wdata[b][0], br_req_wdata[b]}),
        .req_ready   (bridge_ready[b]),
        .rsp_valid   (bridge_rsp_valid[b]),
        .rsp_data    (br_rsp_data[b]),
        .snoop_valid (snoop_valid[b]),
        .snoop_addr  (snoop_addr[b]),
        .snoop_client(snoop_client[b])
    );

    assign br_req_ready[b] = bridge_ready[b][0];
    assign br_rsp_valid[b] = bridge_rsp_valid[b][0];
    assign commit_data[b] = u_bridge.sram_wdata;
    assign br_rd_grant[b] = u_bridge.arb_req_valid[0] && u_bridge.arb_req_ready[0] &&
                            !u_bridge.arb_req_write[0];
    assign br_rd_addr[b] = u_bridge.arb_req_addr[0];
    assign br_line_valid[b] = u_bridge.g_cpu_cache.cpu_cache.line_valid_q;
  end

  // Lockstep probes.
  logic [7:0][1:0]            l1_state;
  logic [7:0]                 l1_ready;
  logic [7:0]                 l1_rspv;
  logic [7:0]                 l1_upv;
  logic [7:0]                 l1_hit;
  logic [7:0][6:0]            l1_upa;
  logic [7:0][L1_LINES-1:0]   l1_lv;
  logic [7:0][L1_LINES*7-1:0] l1_la;
  logic [3:0][1:0]            l2_state;
  logic [3:0]                 l2_ready;
  logic [3:0]                 l2_rspv;
  logic [3:0]                 l2_upv;
  logic [3:0]                 l2_hit;
  logic [3:0][6:0]            l2_upa;
  logic [3:0][L2_LINES-1:0]   l2_lv;
  logic [3:0][L2_LINES*7-1:0] l2_la;

  for (genvar s = 0; s < 8; s++) begin : g_probe_l1
    assign l1_state[s] = dut.g_l1[s].u_l1.state_q;
    assign l1_ready[s] = dut.g_l1[s].u_l1.req_ready;
    assign l1_rspv[s] = dut.g_l1[s].u_l1.rsp_valid;
    assign l1_upv[s] = dut.l1_up_valid[s];
    assign l1_hit[s] = dut.g_l1[s].u_l1.req_hit;
    assign l1_upa[s] = dut.g_l1[s].u_l1.up_req_addr;
    assign l1_lv[s] = dut.g_l1[s].u_l1.line_valid_q;
    assign l1_la[s] = dut.g_l1[s].u_l1.line_addr;
  end

  for (genvar k = 0; k < 4; k++) begin : g_probe_l2
    assign l2_state[k] = dut.g_l2[k].u_l2.state_q;
    assign l2_ready[k] = dut.g_l2[k].u_l2.req_ready;
    assign l2_rspv[k] = dut.g_l2[k].u_l2.rsp_valid;
    assign l2_upv[k] = dut.l2_up_valid[k];
    assign l2_hit[k] = dut.g_l2[k].u_l2.req_hit;
    assign l2_upa[k] = dut.g_l2[k].u_l2.up_req_addr;
    assign l2_lv[k] = dut.g_l2[k].u_l2.line_valid_q;
    assign l2_la[k] = dut.g_l2[k].u_l2.line_addr;
  end

  initial begin
    for (int i = 0; i < 256; i++) begin
      ver[i] = 0;
      mem[i] = 'x;
      for (int h = 0; h < HIST; h++) hist[i][h] = 'x;
    end
    for (int b = 0; b < 4; b++) begin
      for (int c = 0; c < 2; c++) begin
        fw_count[b][c] = 0;
        fw_valid[b][c] = 1'b0;
        fw_addr[b][c] = '0;
        fw_wdata[b][c] = '0;
      end
    end
  end

  function automatic logic fw_pending;
    logic any;
    any = 1'b0;
    for (int b = 0; b < 4; b++) begin
      for (int c = 0; c < 2; c++) any |= fw_valid[b][c];
    end
    return any;
  endfunction

  // Reference model: commits on the edge where the arbiter drives the write into the SRAM.
  always @(posedge clk) begin
    cyc <= cyc + 1;
    for (int b = 0; b < 4; b++) begin
      if (snoop_valid[b]) begin
        int i;
        i = b * 64 + int'(snoop_addr[b]);
        ver[i] = ver[i] + 1;
        mem[i] = commit_data[b];
        hist[i][ver[i] % HIST] = commit_data[b];
        if (snoop_client[b] != 2'd0) begin
          foreign_commits++;
          last_fw_cyc[b] <= cyc;
        end
      end
    end
  end

  // Every cycle: copies agree, the CPU response lasts one cycle per request, and level hit counts.
  always @(posedge clk) begin
    if (rst_n) begin
      logic bad;
      bad = 1'b0;
      for (int s = 1; s < 8; s++) begin
        if ({l1_state[s], l1_ready[s], l1_rspv[s], l1_upv[s], l1_hit[s], l1_upa[s], l1_lv[s],
             l1_la[s]} !== {l1_state[0], l1_ready[0], l1_rspv[0], l1_upv[0], l1_hit[0],
                            l1_upa[0], l1_lv[0], l1_la[0]}) begin
          bad = 1'b1;
          if (!expect_mismatch) $display("FAIL lockstep: L1 slice %0d disagrees with slice 0", s);
        end
      end
      for (int k = 1; k < 4; k++) begin
        if ({l2_state[k], l2_ready[k], l2_rspv[k], l2_upv[k], l2_hit[k], l2_upa[k], l2_lv[k],
             l2_la[k]} !== {l2_state[0], l2_ready[0], l2_rspv[0], l2_upv[0], l2_hit[0],
                            l2_upa[0], l2_lv[0], l2_la[0]}) begin
          bad = 1'b1;
          if (!expect_mismatch) $display("FAIL lockstep: L2 of CPU %0d disagrees with CPU 0", k);
        end
      end
      if (bad) begin
        if (expect_mismatch) mismatches_seen++;
        else errors++;
      end

      if (rsp_valid) rsp_cycles++;
      if (dut.g_l1[0].u_l1.req_fire && !dut.g_l1[0].u_l1.req_write) begin
        reads++;
        if (dut.g_l1[0].u_l1.req_hit) l1_hits++;
      end
      if (dut.g_l2[0].u_l2.req_fire && !dut.g_l2[0].u_l2.req_write && dut.g_l2[0].u_l2.req_hit)
        l2_hits++;
      if (dut.u_l3.req_fire && !dut.u_l3.req_write && dut.u_l3.req_hit) l3_hits++;
    end
  end

  // Foreign writers: an accepted request drops on the accepting edge (nonblocking, like the DUT).
  always @(posedge clk) begin
    for (int b = 0; b < 4; b++) begin
      for (int c = 0; c < 2; c++) begin
        if (fw_valid[b][c] && bridge_ready[b][c+1]) begin
          fw_valid[b][c] <= 1'b0;
          fw_count[b][c] <= fw_count[b][c] + 1;
        end
      end
    end
  end

  // Random foreign traffic, mostly on the words the CPU uses.
  always @(posedge clk) begin
    #1;
    if (rand_foreign) begin
      for (int b = 0; b < 4; b++) begin
        for (int c = 0; c < 2; c++) begin
          if (!fw_valid[b][c] && (($random(fw_seed) & 63) == 0)) begin
            if (($random(fw_seed) & 7) == 0) fw_addr[b][c] = 6'($random(fw_seed));
            else fw_addr[b][c] = {hot[$random(fw_seed) & 7], 1'($random(fw_seed))};
            fw_wdata[b][c] = 16'($random(fw_seed));
            fw_valid[b][c] = 1'b1;
          end
        end
      end
    end
  end

  initial begin
    repeat (400000) @(posedge clk);
    $display("FAIL: global timeout");
    $fatal(1);
  end

  task automatic step;
    @(posedge clk);
    #1;
  endtask

  task automatic fail(input string msg);
    $display("FAIL %s", msg);
    errors++;
  endtask

  // One CPU access. A read is checked against the versions each half held from the cycle before
  // acceptance to the response.
  task automatic cpu_op(
      input string what,
      input logic write,
      input logic [6:0] addr,
      input logic [31:0] wdata,
      output logic [31:0] rdata,
      output int latency
  );
    int unsigned v0 [2];
    int waited;

    req_valid = 1'b1;
    req_write = write;
    req_addr = addr;
    req_wdata = wdata;
    waited = 0;
    while (!req_ready && waited < OP_LIMIT) begin
      step();
      waited++;
    end
    if (!req_ready) fail($sformatf("%s: never ready", what));
    for (int h = 0; h < 2; h++) v0[h] = ver[{addr, 1'(h)}];
    step();
    req_valid = 1'b0;
    req_write = 1'b0;

    latency = 1;
    while (!rsp_valid && latency < OP_LIMIT) begin
      step();
      latency++;
    end
    rdata = rsp_data;
    if (!rsp_valid) begin
      fail($sformatf("%s: response timeout", what));
      return;
    end
    ops_done++;
    if (!write) begin
      for (int h = 0; h < 2; h++) begin
        int unsigned i;
        int unsigned v1;
        logic ok;
        i = {addr, 1'(h)};
        v1 = ver[i];
        ok = 1'b0;
        if (v1 - v0[h] >= HIST) fail($sformatf("%s: reference history overflow", what));
        for (int unsigned v = v0[h]; v <= v1; v++) begin
          if (hist[i][v % HIST] === rdata[16*h+:16]) ok = 1'b1;
        end
        if (!ok) begin
          fail($sformatf("%s: addr %h half %0d got %h, now %h (versions %0d..%0d)", what, addr, h,
                         rdata[16*h+:16], mem[i], v0[h], v1));
        end
      end
    end
  endtask

  // A read with no concurrent foreign traffic: exact data and exact latency.
  task automatic read_expect(input string what, input logic [6:0] addr, input int want_lat);
    logic [31:0] d;
    int lat;
    cpu_op(what, 1'b0, addr, 32'd0, d, lat);
    if (d !== {mem[{addr, 1'b1}], mem[{addr, 1'b0}]}) begin
      fail($sformatf("%s: addr %h got %h want %h", what, addr, d,
                     {mem[{addr, 1'b1}], mem[{addr, 1'b0}]}));
    end
    if (lat != want_lat) begin
      fail($sformatf("%s: addr %h latency %0d want %0d", what, addr, lat, want_lat));
    end
  endtask

  task automatic write_expect(input string what, input logic [6:0] addr, input logic [31:0] data);
    logic [31:0] d;
    int lat;
    cpu_op(what, 1'b1, addr, data, d, lat);
    if (lat != LAT_WRITE) fail($sformatf("%s: write latency %0d want %0d", what, lat, LAT_WRITE));
    if ({mem[{addr, 1'b1}], mem[{addr, 1'b0}]} !== data) begin
      fail($sformatf("%s: SRAM holds %h want %h", what, {mem[{addr, 1'b1}], mem[{addr, 1'b0}]},
                     data));
    end
  endtask

  // Client c+1 of bridge b writes 16-bit word w; returns after the commit edge.
  task automatic foreign_write(input int b, input int c, input logic [5:0] w, input logic [15:0] d);
    int n;
    int waited;
    n = fw_count[b][c];
    fw_addr[b][c] = w;
    fw_wdata[b][c] = d;
    fw_valid[b][c] = 1'b1;
    waited = 0;
    while (fw_count[b][c] == n && waited < OP_LIMIT) begin
      step();
      waited++;
    end
    if (fw_count[b][c] == n) fail($sformatf("foreign write bridge %0d client %0d timeout", b, c + 1));
  endtask

  // Waits for the client 0 read grant of word addr on bridge b and returns its cycle. Returns at
  // the start of the next cycle.
  task automatic wait_read_grant(input int b, input logic [5:0] addr, output int grant_cyc);
    logic found;
    found = 1'b0;
    for (int n = 0; n < OP_LIMIT && !found; n++) begin
      @(posedge clk);
      found = br_rd_grant[b] && (br_rd_addr[b] == addr);
    end
    if (!found) fail($sformatf("bridge %0d: no read grant for word %h", b, addr));
    grant_cyc = cyc;
    #1;
  endtask

  function automatic logic [6:0] word(input int b, input int w);
    return {2'(b), 5'(w)};
  endfunction

  // Starts with a step so the response cycle of the previous operation is counted.
  task automatic reset_all;
    step();
    rst_n = 1'b0;
    repeat (3) step();
    rst_n = 1'b1;
    step();
  endtask

  initial begin
    logic [31:0] d;
    int lat;
    logic [6:0] a;
    logic [6:0] p [4];
    logic [3:0][1:0] counts_before;
    logic [31:0] old_word;
    int gc;
    int bb;
    logic [1:0] line_v;

    reset_all();

    // The macro model powers up as X: write every word of the four SRAMs through client 1.
    for (int w = 0; w < 64; w++) begin
      for (int b = 0; b < 4; b++) begin
        fw_addr[b][0] = 6'(w);
        fw_wdata[b][0] = 16'($random(seed));
        fw_valid[b][0] = 1'b1;
      end
      while (fw_pending()) step();
    end

    // Each directed group starts from reset (empty caches at every level, bridges included; the
    // SRAM contents stay), so its expected latencies do not depend on the previous groups.

    // Cold misses on every bridge: both halves miss in the bridge's own cache too.
    reset_all();
    for (int b = 0; b < 4; b++) read_expect("cold miss", word(b, 4 + b), LAT_COLD);

    // L1 hits, back to back, one cycle each.
    for (int r = 0; r < 4; r++) read_expect("L1 hit", word(3, 7), LAT_L1);
    // L2 lost word(0,4) to word(2,6), while L3 still holds it.
    read_expect("other bridge", word(0, 4), LAT_L3);
    read_expect("L1 hit other bridge", word(0, 4), LAT_L1);

    // L2 hit: B evicts A from L1 only (needs more L2 lines than L1 lines).
    reset_all();
    a = word(1, 0);
    read_expect("L2 setup A", a, LAT_COLD);
    read_expect("L2 setup B", a + 7'(L1_LINES), LAT_COLD);
    if (L2_LINES > L1_LINES) read_expect("L2 hit", a, LAT_L2);

    // L3 hit: C evicts A from L1 and L2 only.
    reset_all();
    a = word(2, 0);
    read_expect("L3 setup A", a, LAT_COLD);
    read_expect("L3 setup C", a + 7'(L2_LINES), LAT_COLD);
    if (L3_LINES > L2_LINES) read_expect("L3 hit", a, LAT_L3);

    // Conflict eviction at every level; with A and D on different bridges, A's halves are still
    // in its bridge's cache.
    reset_all();
    a = word(1, 2);
    read_expect("conflict setup A", a, LAT_COLD);
    read_expect("conflict setup A", a, LAT_L1);
    read_expect("conflict D", a + 7'(L3_LINES) + 7'd32, LAT_COLD);
    read_expect("conflict A again", a, LAT_BRIDGE_HIT);
    read_expect("conflict A hit", a, LAT_L1);

    // Write hit: every level updates its line; the own-write snoop does not invalidate.
    reset_all();
    a = word(3, 9);
    read_expect("write hit setup", a, LAT_COLD);
    read_expect("write hit setup", a, LAT_L1);
    write_expect("write hit", a, 32'hcafe_f00d);
    read_expect("after write hit (L1)", a, LAT_L1);
    read_expect("evict from L1", a + 7'(L1_LINES), LAT_COLD);
    if (L2_LINES > L1_LINES) read_expect("after write hit (L2)", a, LAT_L2);
    read_expect("evict from L2", a + 7'(L2_LINES), LAT_COLD);
    if (L3_LINES > L2_LINES) read_expect("after write hit (L3)", a, LAT_L3);

    // Write miss: no level allocates.
    reset_all();
    a = word(2, 21);
    write_expect("write miss", a, 32'h1234_5678);
    read_expect("after write miss", a, LAT_COLD);
    read_expect("after write miss", a, LAT_L1);

    // Foreign writes to either half invalidate the word at every level.
    reset_all();
    a = word(0, 5);
    read_expect("foreign setup", a, LAT_COLD);
    read_expect("foreign setup", a, LAT_L1);
    foreign_write(0, 0, {5'd5, 1'b0}, 16'h1111);
    read_expect("after foreign low write", a, LAT_LO_MISS);
    read_expect("after foreign low write", a, LAT_L1);
    foreign_write(0, 1, {5'd5, 1'b1}, 16'h2222);
    read_expect("after foreign high write", a, LAT_HI_MISS);
    // An unrelated foreign write leaves the line alone.
    foreign_write(0, 0, {5'd6, 1'b0}, 16'h3333);
    read_expect("unrelated foreign write", a, LAT_L1);

    // The same at each level alone: A only in L2 and L3, then only in L3.
    reset_all();
    a = word(1, 12);
    read_expect("L2 inval setup", a, LAT_COLD);
    // Both words share A's bridge cache line, so this access evicts both halves of A.
        read_expect("L2 inval setup", a + 7'(L1_LINES), LAT_COLD);
    foreign_write(1, 1, {5'd12, 1'b1}, 16'h4444);
    read_expect("after foreign write (L2 copy)", a, LAT_COLD);
    read_expect("L3 inval setup", a + 7'(L2_LINES), LAT_COLD);
    foreign_write(1, 0, {5'd12, 1'b0}, 16'h5555);
    read_expect("after foreign write (L3 copy)", a, LAT_COLD);

    // Four foreign writes in one cycle, one per bridge, each hitting a cached word.
    reset_all();
    for (int b = 0; b < 4; b++) begin
      p[b] = word(b, 24 + b);
      read_expect("4-snoop setup", p[b], LAT_COLD);
    end
    for (int b = 0; b < 4; b++) counts_before[b] = 2'(fw_count[b][0]);
    for (int b = 0; b < 4; b++) begin
      fw_addr[b][0] = {p[b][4:0], 1'(b)};
      fw_wdata[b][0] = 16'(16'ha000 + b);
      fw_valid[b][0] = 1'b1;
    end
    step();
    for (int b = 0; b < 4; b++) begin
      if (2'(fw_count[b][0]) == counts_before[b]) fail("4-snoop: writes not on the same edge");
    end
    for (int b = 3; b >= 0; b--) begin
      read_expect("after 4 snoops", p[b], (b % 2 == 0) ? LAT_LO_MISS : LAT_HI_MISS);
    end

    // Race a foreign write against a cold read at each offset. The read may observe either
    // value permitted by the reference history. Check the next read's exact latency from the
    // observed result: one of the hierarchy fills may retain the new value, or all levels miss.
    reset_all();
    for (int h = 0; h < 2; h++) begin
      for (int dly = 0; dly < 14; dly++) begin
        logic [15:0] new_half;
        logic new_seen;
        a = word((dly + h) % 4, 10 + dly);
        new_half = 16'(16'hb000 + 16 * h + dly);
        fork
          cpu_op("racing read", 1'b0, a, 32'd0, d, lat);
          begin
            repeat (dly) step();
            foreign_write(int'(a[6:5]), h, {a[4:0], 1'(h)}, new_half);
          end
        join
        new_seen = (d[16*h +: 16] == new_half);
        if (lat != LAT_COLD && lat != LAT_COLD + 1) begin
          fail($sformatf("racing read: latency %0d want %0d or %0d", lat, LAT_COLD, LAT_COLD + 1));
        end
        read_expect("after race", a,
                    (dly == 0) ? LAT_L1 : (dly == 1) ? LAT_L2 : (dly == 2) ? LAT_L3 :
                    new_seen ? LAT_BRIDGE_HIT : (h == 0) ? LAT_LO_MISS : LAT_HI_MISS);
        read_expect("after race", a, LAT_L1);
      end
    end

    // Window tests: a foreign write to the word of a bridge read, granted in the cycle after the
    // read's grant (k = 1) or two cycles after it (k = 2). The arbiter captures the macro output at
    // the end of the cycle after the grant, while that output still holds the grant-time word. No
    // level may keep that word: the bridge line stays invalid and the next read misses at every
    // level and at the bridge for the written half, then returns the new word. Each
    // half is tested, since the high half is a second bridge read issued after the low half.
    for (int half = 0; half < 2; half++) begin
      for (int k = 1; k <= 2; k++) begin
        reset_all();
        a = word(1 + half, 20 + k);
        bb = a[6:5];
        old_word = {mem[{a, 1'b1}], mem[{a, 1'b0}]};
        last_fw_cyc[bb] = -1;
        fork
          cpu_op("window read", 1'b0, a, 32'd0, d, lat);
          begin
            wait_read_grant(bb, {a[4:0], 1'(half)}, gc);
            repeat (k - 1) step();
            foreign_write(bb, half, {a[4:0], 1'(half)}, 16'(16'hd000 + 16 * half + k));
          end
        join
        if (last_fw_cyc[bb] - gc != k) begin
          fail($sformatf("window %0d/%0d: write committed %0d cycles after the read grant", half, k,
                         last_fw_cyc[bb] - gc));
        end
        if (d !== old_word) begin
          fail($sformatf("window %0d/%0d: read got %h want old %h", half, k, d, old_word));
        end
        if (lat != LAT_COLD) begin
          fail($sformatf("window %0d/%0d: read latency %0d want %0d", half, k, lat, LAT_COLD));
        end
        // A high-half fill lands on the edge that ends its response cycle, and the join can return
        // in that cycle, so look one cycle later.
        step();
        line_v = br_line_valid[bb];
        if (line_v[half]) begin
          fail($sformatf("window %0d/%0d: bridge kept a fill of the old word", half, k));
        end
        read_expect("after window", a, (half == 0) ? LAT_LO_MISS : LAT_HI_MISS);
        read_expect("after window", a, LAT_L1);
      end
    end

    // L1 copies disagree: slice 5 does not pass the request on (its up request is forced low).
    // L2 of CPU 2 never gets both requests, so nothing reaches L3 or the bridges and the CPU never
    // gets a response: a lost slice deadlocks the grid until reset, it never returns mixed data.
    reset_all();
    a = word(3, 30);
    expect_mismatch = 1'b1;
    force dut.l1_up_valid[5] = 1'b0;
    req_valid = 1'b1;
    req_addr = a;
    req_write = 1'b0;
    step();
    req_valid = 1'b0;
    repeat (12) begin
      if (dut.g_l2[2].u_l2.state_q != 2'd0 || dut.u_l3.state_q != 2'd0 || br_req_valid != 4'd0 ||
          rsp_valid) begin
        fail("slice disagreement: request got past the L2 AND");
      end
      step();
    end
    if (mismatches_seen == 0) fail("lockstep checker missed an L1 disagreement");
    // Reset in the same time step as the release, so the stuck request never proceeds.
    rst_n = 1'b0;
    release dut.l1_up_valid[5];
    reset_all();
    mismatches_seen = 0;

    // L2 copies disagree: L2 of CPU 1 holds its up request back for a while. The other L2s wait
    // at the L3 AND; once released, the read completes normally.
    a = word(2, 27);
    force dut.l2_up_valid[1] = 1'b0;
    fork
      cpu_op("held L2", 1'b0, a, 32'd0, d, lat);
      begin
        repeat (8) begin
          step();
          if (dut.u_l3.state_q != 2'd0 || br_req_valid != 4'd0) begin
            fail("L2 disagreement: L3 accepted without all four L2s");
          end
        end
        release dut.l2_up_valid[1];
      end
    join
    if (d !== {mem[{a, 1'b1}], mem[{a, 1'b0}]}) fail("held L2 read data");
    // Six cycles of the eight-cycle hold extend the normal cold-miss pipeline latency.
    if (lat != LAT_COLD + 6) begin
      fail($sformatf("held L2 read latency %0d want %0d", lat, LAT_COLD + 6));
    end
    if (mismatches_seen == 0) fail("lockstep checker missed an L2 disagreement");
    expect_mismatch = 1'b0;
    step();

    // Reset empties every level.
    read_expect("before reset", a, LAT_L1);
    reset_all();
    read_expect("after reset", a, LAT_COLD);

    // Random mixed traffic with random foreign writes on all bridges.
    rand_foreign = 1'b1;
    for (int n = 0; n < RANDOM_OPS; n++) begin
      logic wr;
      wr = (($random(seed) & 3) == 0);
      // Any word, a 4-word working set (mostly hits), or the 32 words the foreign writers favour.
      if (($random(seed) & 7) == 0) a = 7'($random(seed));
      else if (($random(seed) & 1) == 0) a = {1'b0, 1'($random(seed)), hot[$random(seed) & 1]};
      else a = {2'($random(seed)), hot[$random(seed) & 7]};
      cpu_op("random", wr, a, 32'($random(seed)), d, lat);
      if (($random(seed) & 7) == 0) step();
    end
    rand_foreign = 1'b0;
    while (fw_pending()) step();
    step();

    if (rsp_cycles != ops_done) fail($sformatf("%0d response cycles for %0d requests", rsp_cycles,
                                              ops_done));
    $display("ops %0d reads %0d hits L1 %0d L2 %0d L3 %0d foreign writes %0d", ops_done, reads,
             l1_hits, l2_hits, l3_hits, foreign_commits);
    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish(0);
  end
endmodule
