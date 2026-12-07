// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for rtl/br_etpu_tile.sv: one br_bridge with an etpu_port + etpu pair on
// arbiter clients 1 and 2, and the testbench as the CPU on client 0 (through the bridge cache).
// Simulate with the PDK behavioural macro model (-DFUNCTIONAL). The eFPGA stays unconfigured
// (cfg_* and ext_in low). Prints exactly PASS on success; +VERBOSE also prints job cycle counts.
//
// Memory map used by every test, so the CPU and the two eTPUs never write the same word:
//   8..23           CPU scratch, the only words the CPU writes while a job runs
//   24..47          eTPU 0 jobs (weights, stream and results)
//   48..63, 0..7    eTPU 1 jobs; the region wraps from 63 to 0
//
// The checks:
// - Each eTPU's operations, outputs, SRAM reads and result writes against a reference computed
//   here (signed INT8, 32-bit accumulators, ReLU, the operand packing of etpu_port), as in
//   tb/tb_etpu_port.sv. Result writes are checked live as the arbiter accepts them, together with
//   their snoop broadcast.
// - The response tags: a direct client's tag comes exactly one cycle after its grant, at most one
//   tag is high per cycle, client 3 never answers, and the CPU gets one response per request.
// - Every CPU read against a shadow memory. The shadow takes CPU writes when they are accepted and
//   eTPU writes on the edge they commit. A read accepted on edge E and answered after edge R may
//   return either value of a word that an eTPU wrote on an edge in [E, R]; otherwise only the
//   current value. So a cached word that an eTPU overwrote before the read must never be returned.
// - A job with no other traffic finishes exactly 18 + 3 * stream_count edges after its start edge,
//   the etpu_port latency with an arbiter that grants at once.
module tb_br_etpu_tile;
  localparam int TIMEOUT = 200000;
  localparam int JOB_TIMEOUT = 4000;
  localparam logic [5:0] CPU_LO = 6'd8;
  localparam int CPU_WORDS = 16;
  localparam logic [5:0] REGION0 = 6'd24;
  localparam logic [5:0] REGION1 = 6'd48;
  localparam int REGION_WORDS = 24;
  localparam int RANDOM_ROUNDS = 16;

  logic clk = 1'b0;
  logic rst_n = 1'b0;

  logic [7:0]       ext_in = '0;
  logic [7:0]       ext_out;
  logic             cfg_shift = 1'b0;
  logic             cfg_in = 1'b0;
  logic             cfg_update = 1'b0;
  logic             req_valid = 1'b0;
  logic             req_write = 1'b0;
  logic [5:0]       req_addr = '0;
  logic [15:0]      req_wdata = '0;
  logic             req_ready;
  logic             rsp_valid;
  logic [15:0]      rsp_data;
  logic             snoop_valid;
  logic [5:0]       snoop_addr;
  logic [1:0]       snoop_client;
  logic [1:0]       etpu_start = '0;
  logic [1:0][5:0]  etpu_base_addr = '0;
  logic [1:0][5:0]  etpu_stream_addr = '0;
  logic [1:0][5:0]  etpu_stream_count = '0;
  logic [1:0][5:0]  etpu_result_addr = '0;
  logic [1:0]       etpu_busy;
  logic [1:0]       etpu_done;

  always #5 clk = ~clk;

  br_etpu_tile dut (
      .clk,
      .rst_n,
      .ext_in,
      .ext_out,
      .cfg_shift,
      .cfg_in,
      .cfg_update,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client,
      .etpu_start,
      .etpu_base_addr,
      .etpu_stream_addr,
      .etpu_stream_count,
      .etpu_result_addr,
      .etpu_busy,
      .etpu_done
  );

  // Each eTPU's operation port, probed inside the tile.
  logic [1:0][1:0]  mon_op;
  logic [1:0][15:0] mon_op_data;
  logic [1:0]       mon_out_valid;
  logic [1:0][31:0] mon_out_data;
  assign mon_op = {dut.g_etpu[1].op, dut.g_etpu[0].op};
  assign mon_op_data = {dut.g_etpu[1].op_data, dut.g_etpu[0].op_data};
  assign mon_out_valid = {dut.g_etpu[1].out_valid, dut.g_etpu[0].out_valid};
  assign mon_out_data = {dut.g_etpu[1].out_data, dut.g_etpu[0].out_data};

  int          errors = 0;
  int          cycle = 0;
  int          seed = 32'h5EED_7A11;

  // Shadow memory, see the header.
  logic [15:0] mem [64];
  logic [15:0] mem_old [64];
  int          w_edge [64];
  int          race_reads = 0;
  int          refill_discards = 0;

  // The current job of each eTPU and its reference results.
  logic [5:0]  job_base [2];
  logic [5:0]  job_saddr [2];
  logic [5:0]  job_count [2];
  logic [5:0]  job_raddr [2];
  logic [15:0] job_w [2][2];
  logic [15:0] job_words [2][64];
  logic [31:0] exp_result [2][2];
  logic [15:0] exp_half [2][4];

  // Monitor state and logs, per eTPU.
  int          op_count [2];
  int          rd_count [2];
  int          wr_count [2];
  int          out_count [2];
  int          done_count [2];
  int          stall_count [2];
  int          start_edge [2];
  int          done_edge [2];
  logic [17:0] op_log [2][128];
  logic [31:0] out_log [2][8];
  logic        pending [2];
  logic        stalled [2];
  logic        held_write [2];
  logic [5:0]  held_addr [2];
  logic [15:0] held_wdata [2];
  logic        prev_done [2];

  // CPU client.
  int          cpu_outstanding = 0;
  int          cpu_stalls = 0;
  int          cpu_ops = 0;
  logic        traffic_on = 1'b0;

  function automatic int rnd(input int n);
    rnd = int'($unsigned($random(seed)) % n);
  endfunction

  // ---------------------------------------------------------------------------------------------
  // Monitor. It runs on the rising edge and samples the values that edge commits.
  task automatic monitor_etpu(input int i);
    logic        v;
    logic        w;
    logic        rdy;
    logic        rv;
    logic [5:0]  a;
    logic [15:0] d;
    logic [5:0]  want_addr;

    v = dut.tpu_req_valid[i];
    w = dut.tpu_req_write[i];
    a = dut.tpu_req_addr[i];
    d = dut.tpu_req_wdata[i];
    rdy = dut.br_req_ready[i+1];
    rv = dut.br_rsp_valid[i+1];

    if (pending[i] !== rv) begin
      $display("FAIL eTPU %0d response tag: pending=%b rsp_valid=%b", i, pending[i], rv);
      errors++;
    end
    if (pending[i] && v) begin
      $display("FAIL eTPU %0d second request while a response is pending", i);
      errors++;
    end
    if (stalled[i] && (v !== 1'b1 || w !== held_write[i] || a !== held_addr[i] ||
                       d !== held_wdata[i])) begin
      $display("FAIL eTPU %0d stalled request changed", i);
      errors++;
    end
    if ((v || mon_op[i] != 2'd0) && !etpu_busy[i]) begin
      $display("FAIL eTPU %0d request or operation while idle", i);
      errors++;
    end
    if (etpu_done[i] && (prev_done[i] || etpu_busy[i])) begin
      $display("FAIL eTPU %0d done is not a single idle-cycle pulse", i);
      errors++;
    end

    if (etpu_done[i]) begin
      done_count[i]++;
      done_edge[i] = cycle - 1;
    end
    if (mon_op[i] != 2'd0 && op_count[i] < 128) begin
      op_log[i][op_count[i]] = {mon_op[i], mon_op_data[i]};
      op_count[i]++;
    end
    if (mon_out_valid[i] && out_count[i] < 8) begin
      out_log[i][out_count[i]] = mon_out_data[i];
      out_count[i]++;
    end
    if (v && !rdy) stall_count[i]++;

    if (v && rdy) begin
      if (w) begin
        want_addr = job_raddr[i] + 6'(wr_count[i]);
        if (wr_count[i] >= 4) begin
          $display("FAIL eTPU %0d extra write to %0d", i, a);
          errors++;
        end else if (a !== want_addr || d !== exp_half[i][wr_count[i]]) begin
          $display("FAIL eTPU %0d write %0d: SRAM[%0d]=%h want SRAM[%0d]=%h", i, wr_count[i], a,
                   d, want_addr, exp_half[i][wr_count[i]]);
          errors++;
        end
        if (snoop_valid !== 1'b1 || snoop_addr !== a || snoop_client !== 2'(i + 1)) begin
          $display("FAIL eTPU %0d write snoop: valid=%b addr=%0d client=%0d", i, snoop_valid,
                   snoop_addr, snoop_client);
          errors++;
        end
        mem_old[a] = mem[a];
        mem[a] = d;
        w_edge[a] = cycle;
        wr_count[i]++;
      end else begin
        if (rd_count[i] < 2) want_addr = job_base[i] + 6'(rd_count[i]);
        else want_addr = job_saddr[i] + 6'(rd_count[i] - 2);
        if (rd_count[i] >= int'(job_count[i]) + 2 || a !== want_addr) begin
          $display("FAIL eTPU %0d read %0d from %0d want %0d", i, rd_count[i], a, want_addr);
          errors++;
        end
        rd_count[i]++;
      end
    end

    pending[i] = v && rdy;
    stalled[i] = v && !rdy;
    held_write[i] = w;
    held_addr[i] = a;
    held_wdata[i] = d;
    prev_done[i] = etpu_done[i];
  endtask

  always @(posedge clk) begin
    cycle++;
    if (!rst_n) begin
      cpu_outstanding = 0;
      for (int i = 0; i < 2; i++) begin
        pending[i] = 1'b0;
        stalled[i] = 1'b0;
        prev_done[i] = 1'b0;
      end
    end else begin
      if (dut.br_rsp_valid[3] !== 1'b0) begin
        $display("FAIL eFPGA client response with the fabric unconfigured");
        errors++;
      end
      if ((dut.br_rsp_valid & (dut.br_rsp_valid - 4'd1)) !== 4'd0) begin
        $display("FAIL several responses in one cycle: %b", dut.br_rsp_valid);
        errors++;
      end
      // A CPU refill answered in the cycle another client writes the same word: br_cache must not
      // keep that line.
      if (dut.bridge.arb_rsp_valid[0] && snoop_valid && snoop_client != 2'd0 &&
          snoop_addr == dut.bridge.g_cpu_cache.cpu_cache.pending_addr_q)
        refill_discards++;
      if (rsp_valid) begin
        if (cpu_outstanding != 1) begin
          $display("FAIL CPU response with %0d requests outstanding", cpu_outstanding);
          errors++;
        end
        cpu_outstanding = 0;
      end
      if (req_valid && req_ready) begin
        if (cpu_outstanding != 0) begin
          $display("FAIL CPU request accepted while one is outstanding");
          errors++;
        end
        cpu_outstanding = 1;
      end
      for (int i = 0; i < 2; i++) monitor_etpu(i);
    end
  end

  initial begin
    repeat (TIMEOUT) @(posedge clk);
    $display("FAIL timeout after %0d cycles", TIMEOUT);
    $finish;
  end

  // ---------------------------------------------------------------------------------------------
  // CPU accesses on client 0. Called and returning #1 after a rising edge. accept_edge is the edge
  // that accepted the request; the response is valid after the edge on which the task returns.
  task automatic cpu_access(input logic write, input logic [5:0] addr, input logic [15:0] wdata,
                            output logic [15:0] rdata, output int latency,
                            output int accept_edge);
    req_valid = 1'b1;
    req_write = write;
    req_addr = addr;
    req_wdata = wdata;
    #1;
    while (!req_ready) begin
      cpu_stalls++;
      @(posedge clk);
      #1;
    end
    @(posedge clk);
    #1;
    accept_edge = cycle;
    req_valid = 1'b0;
    req_write = 1'b0;
    if (write) mem[addr] = wdata;
    latency = 1;
    while (rsp_valid !== 1'b1 && latency < 20) begin
      @(posedge clk);
      #1;
      latency++;
    end
    if (rsp_valid !== 1'b1) begin
      $display("FAIL CPU response missing for %s of %0d", write ? "write" : "read", addr);
      errors++;
    end
    rdata = rsp_data;
    cpu_ops++;
  endtask

  task automatic cpu_write(input logic [5:0] addr, input logic [15:0] wdata);
    logic [15:0] unused;
    int          latency;
    int          accept_edge;
    cpu_access(1'b1, addr, wdata, unused, latency, accept_edge);
  endtask

  task automatic cpu_read_check(input string what, input logic [5:0] addr, output int latency);
    logic [15:0] word;
    int          accept_edge;
    cpu_access(1'b0, addr, '0, word, latency, accept_edge);
    if (w_edge[addr] >= accept_edge) begin
      race_reads++;
      if (word !== mem[addr] && word !== mem_old[addr]) begin
        $display("FAIL %s: CPU read SRAM[%0d]=%h during its write, want %h or %h", what, addr,
                 word, mem_old[addr], mem[addr]);
        errors++;
      end
    end else if (word !== mem[addr]) begin
      $display("FAIL %s: CPU read SRAM[%0d]=%h want %h", what, addr, word, mem[addr]);
      errors++;
    end
  endtask

  task automatic idle_cycles(input int n);
    repeat (n) @(posedge clk);
    #1;
  endtask

  // Random CPU traffic until traffic_on drops: reads (of the scratch region, or of any word when
  // any_read is set) and writes to the scratch region.
  task automatic cpu_traffic(input logic any_read);
    int          r;
    int          latency;
    logic [5:0]  a;
    while (traffic_on) begin
      r = rnd(10);
      if (r < 5) begin
        if (any_read) a = 6'(rnd(64));
        else a = CPU_LO + 6'(rnd(CPU_WORDS));
        cpu_read_check("CPU traffic", a, latency);
      end else if (r < 8) begin
        cpu_write(CPU_LO + 6'(rnd(CPU_WORDS)), 16'(rnd(65536)));
      end else begin
        idle_cycles(1 + rnd(3));
      end
    end
  endtask

  // ---------------------------------------------------------------------------------------------
  // Jobs. prepare_job stores job_words[i][0 .. count-1] and the weights through the CPU, fills the
  // result words with rfill, and computes the reference.
  task automatic prepare_job(input int i, input logic [5:0] base, input logic [5:0] saddr,
                             input logic [5:0] count, input logic [5:0] raddr,
                             input logic [15:0] w0, input logic [15:0] w1,
                             input logic [15:0] rfill);
    int acc [2];

    job_base[i] = base;
    job_saddr[i] = saddr;
    job_count[i] = count;
    job_raddr[i] = raddr;
    job_w[i][0] = w0;
    job_w[i][1] = w1;
    cpu_write(base, w0);
    cpu_write(base + 6'd1, w1);
    for (int k = 0; k < int'(count); k++) cpu_write(saddr + 6'(k), job_words[i][k]);
    for (int k = 0; k < 4; k++) cpu_write(raddr + 6'(k), rfill);

    acc[0] = 0;
    acc[1] = 0;
    for (int k = 0; k < int'(count); k++) begin
      for (int r = 0; r < 2; r++) begin
        acc[r] = acc[r] +
                 int'($signed(job_w[i][r][7:0])) * int'($signed(job_words[i][k][7:0])) +
                 int'($signed(job_w[i][r][15:8])) * int'($signed(job_words[i][k][15:8]));
      end
    end
    for (int r = 0; r < 2; r++) exp_result[i][r] = (acc[r] < 0) ? 32'd0 : 32'(acc[r]);
    exp_half[i][0] = exp_result[i][0][15:0];
    exp_half[i][1] = exp_result[i][0][31:16];
    exp_half[i][2] = exp_result[i][1][15:0];
    exp_half[i][3] = exp_result[i][1][31:16];
  endtask

  // Pulses start for the eTPUs in mask with their prepared jobs.
  task automatic start_jobs(input logic [1:0] mask);
    for (int i = 0; i < 2; i++) begin
      if (mask[i]) begin
        etpu_base_addr[i] = job_base[i];
        etpu_stream_addr[i] = job_saddr[i];
        etpu_stream_count[i] = job_count[i];
        etpu_result_addr[i] = job_raddr[i];
        op_count[i] = 0;
        rd_count[i] = 0;
        wr_count[i] = 0;
        out_count[i] = 0;
        done_count[i] = 0;
        stall_count[i] = 0;
      end
    end
    etpu_start = mask;
    @(posedge clk);
    #1;
    etpu_start = '0;
    for (int i = 0; i < 2; i++) begin
      if (mask[i]) begin
        start_edge[i] = cycle;
        if (etpu_busy[i] !== 1'b1) begin
          $display("FAIL eTPU %0d busy did not rise", i);
          errors++;
        end
      end
    end
  endtask

  task automatic wait_jobs(input string what, input logic [1:0] mask);
    int n;
    n = 0;
    while (((mask[0] && done_count[0] == 0) || (mask[1] && done_count[1] == 0)) &&
           n < JOB_TIMEOUT) begin
      @(posedge clk);
      #1;
      n++;
    end
    for (int i = 0; i < 2; i++) begin
      if (mask[i] && done_count[i] == 0) begin
        $display("FAIL %s: eTPU %0d timeout waiting for done", what, i);
        errors++;
      end
    end
  endtask

  function automatic int job_cycles(input int i);
    job_cycles = done_edge[i] - start_edge[i];
  endfunction

  // Checks a finished job's logs, then reads its results back through the CPU.
  task automatic check_job(input string what, input int i);
    int          latency;
    logic [5:0]  a;
    logic [15:0] word;
    int          accept_edge;

    if (done_count[i] != 1 || etpu_busy[i] !== 1'b0) begin
      $display("FAIL %s: eTPU %0d done_count=%0d busy=%b", what, i, done_count[i], etpu_busy[i]);
      errors++;
    end
    if (op_count[i] != int'(job_count[i]) + 4) begin
      $display("FAIL %s: eTPU %0d ran %0d operations, want %0d", what, i, op_count[i],
               int'(job_count[i]) + 4);
      errors++;
    end else begin
      if (op_log[i][0] !== {2'd1, job_w[i][0]} || op_log[i][1] !== {2'd1, job_w[i][1]}) begin
        $display("FAIL %s: eTPU %0d LOAD operations %h %h", what, i, op_log[i][0], op_log[i][1]);
        errors++;
      end
      for (int k = 0; k < int'(job_count[i]); k++) begin
        if (op_log[i][k+2] !== {2'd2, job_words[i][k]}) begin
          $display("FAIL %s: eTPU %0d STREAM %0d is %h", what, i, k, op_log[i][k+2]);
          errors++;
        end
      end
      if (op_log[i][job_count[i]+2] !== {2'd3, 16'd0} ||
          op_log[i][job_count[i]+3] !== {2'd3, 16'd0}) begin
        $display("FAIL %s: eTPU %0d READ operations", what, i);
        errors++;
      end
    end
    if (out_count[i] != 2 || out_log[i][0] !== exp_result[i][0] ||
        out_log[i][1] !== exp_result[i][1]) begin
      $display("FAIL %s: eTPU %0d outputs count=%0d %h %h want %h %h", what, i, out_count[i],
               out_log[i][0], out_log[i][1], exp_result[i][0], exp_result[i][1]);
      errors++;
    end
    if (rd_count[i] != int'(job_count[i]) + 2 || wr_count[i] != 4) begin
      $display("FAIL %s: eTPU %0d made %0d reads and %0d writes", what, i, rd_count[i],
               wr_count[i]);
      errors++;
    end
    for (int k = 0; k < 4; k++) begin
      a = job_raddr[i] + 6'(k);
      cpu_access(1'b0, a, '0, word, latency, accept_edge);
      if (word !== exp_half[i][k]) begin
        $display("FAIL %s: eTPU %0d result SRAM[%0d]=%h want %h", what, i, a, word,
                 exp_half[i][k]);
        errors++;
      end
    end
  endtask

  task automatic report(input string what, input int i);
    if ($test$plusargs("VERBOSE"))
      $display("INFO %s: eTPU %0d stream_count=%0d took %0d cycles (uncontended 18+3n=%0d), %0d stalled requests",
               what, i, job_count[i], job_cycles(i), 18 + 3 * int'(job_count[i]), stall_count[i]);
  endtask

  // A random layout of one job inside a 24-word region: the 2 weight words, the stream and the
  // 4 result words, in a random order with random gaps.
  task automatic random_job(input int i, input logic [5:0] region);
    int         n;
    int         slack;
    int         g;
    int         pos;
    int         j;
    int         t;
    int         size [3];
    int         order [3];
    int         start [3];

    n = rnd(15);
    size[0] = 2;
    size[1] = n;
    size[2] = 4;
    for (int k = 0; k < 3; k++) order[k] = k;
    j = rnd(3);
    t = order[0];
    order[0] = order[j];
    order[j] = t;
    j = 1 + rnd(2);
    t = order[1];
    order[1] = order[j];
    order[j] = t;
    slack = REGION_WORDS - 6 - n;
    pos = 0;
    for (int k = 0; k < 3; k++) begin
      g = rnd(slack + 1);
      slack -= g;
      pos += g;
      start[order[k]] = pos;
      pos += size[order[k]];
    end
    for (int k = 0; k < n; k++) job_words[i][k] = 16'(rnd(65536));
    prepare_job(i, region + 6'(start[0]), region + 6'(start[1]), 6'(n), region + 6'(start[2]),
                16'(rnd(65536)), 16'(rnd(65536)), 16'(rnd(65536)));
  endtask

  // ---------------------------------------------------------------------------------------------
  initial begin
    int          latency;
    int          mask;
    int          first;
    int          skew;
    int          ops_before;
    int          pick;
    logic [5:0]  r;

    for (int a = 0; a < 64; a++) w_edge[a] = -1;

    repeat (2) @(posedge clk);
    #1;
    if (etpu_busy !== 2'b00 || etpu_done !== 2'b00 || req_ready !== 1'b0 || rsp_valid !== 1'b0) begin
      $display("FAIL outputs during reset");
      errors++;
    end
    rst_n = 1'b1;
    idle_cycles(1);
    if (ext_out !== '0) begin
      $display("FAIL unconfigured fabric drives ext_out=%b", ext_out);
      errors++;
    end

    // 1. Preload every word through the CPU, so all of the shadow memory is known, and read it all
    // back.
    for (int a = 0; a < 64; a++) cpu_write(6'(a), 16'(rnd(65536)));
    for (int a = 0; a < 64; a++) cpu_read_check("preload", 6'(a), latency);

    // Two jobs with mixed signs; eTPU 1's results wrap from 63 to 0, and row 1 of eTPU 0 goes
    // negative and is clamped by ReLU.
    job_words[0][0] = 16'h0302;
    job_words[0][1] = 16'hFF05;
    job_words[0][2] = 16'h7F80;
    job_words[0][3] = 16'h8001;
    job_words[0][4] = 16'h10F0;
    prepare_job(0, 6'd24, 6'd26, 6'd5, 6'd40, 16'h0201, 16'hFC03, 16'hDEAD);
    for (int k = 0; k < 7; k++) job_words[1][k] = 16'(16'h1111 * (k + 1));
    prepare_job(1, 6'd48, 6'd50, 6'd7, 6'd62, 16'h7F7F, 16'h0180, 16'hBEEF);

    // Each job alone, with no other traffic: exactly the uncontended etpu_port latency.
    for (int i = 0; i < 2; i++) begin
      start_jobs(2'(1 << i));
      wait_jobs("solo", 2'(1 << i));
      report("solo", i);
      if (job_cycles(i) != 18 + 3 * int'(job_count[i]) || stall_count[i] != 0) begin
        $display("FAIL solo eTPU %0d: %0d cycles, %0d stalls, want %0d and 0", i, job_cycles(i),
                 stall_count[i], 18 + 3 * int'(job_count[i]));
        errors++;
      end
      check_job("solo", i);
    end

    // 2. Both jobs started together, with new operands.
    for (int k = 0; k < 6; k++) job_words[0][k] = 16'(16'h2357 * (k + 3));
    prepare_job(0, 6'd30, 6'd24, 6'd6, 6'd44, 16'h80FF, 16'h0C0D, 16'h1234);
    for (int k = 0; k < 9; k++) job_words[1][k] = 16'(16'hF00D - 16'h0505 * k);
    prepare_job(1, 6'd0, 6'd52, 6'd9, 6'd2, 16'hFF01, 16'h7F80, 16'h4321);
    start_jobs(2'b11);
    wait_jobs("concurrent", 2'b11);
    for (int i = 0; i < 2; i++) begin
      report("concurrent", i);
      check_job("concurrent", i);
    end

    // 3. Both jobs again while the CPU reads and writes its scratch words.
    ops_before = cpu_ops;
    cpu_stalls = 0;
    traffic_on = 1'b1;
    fork
      begin
        start_jobs(2'b11);
        wait_jobs("with CPU traffic", 2'b11);
        traffic_on = 1'b0;
      end
      cpu_traffic(1'b0);
    join
    for (int i = 0; i < 2; i++) begin
      report("with CPU traffic", i);
      if (stall_count[i] == 0) begin
        $display("FAIL with CPU traffic: eTPU %0d was never stalled", i);
        errors++;
      end
    end
    if ($test$plusargs("VERBOSE"))
      $display("INFO with CPU traffic: %0d CPU accesses, %0d CPU stall cycles",
               cpu_ops - ops_before, cpu_stalls);
    if (cpu_ops - ops_before < 8) begin
      $display("FAIL with CPU traffic: only %0d CPU accesses", cpu_ops - ops_before);
      errors++;
    end
    for (int i = 0; i < 2; i++) check_job("with CPU traffic", i);

    // 4. Coherence. The CPU caches two result words (one per cache line) and hits on them; the
    // eTPU then overwrites them, and the next CPU reads must miss and return the new words.
    for (int i = 0; i < 2; i++) begin
      for (int k = 0; k < 3; k++) job_words[i][k] = 16'(16'h0701 * (k + 1) + 16'(i));
      if (i == 0) prepare_job(0, 6'd24, 6'd26, 6'd3, 6'd36, 16'h0303, 16'h0102, 16'hCAFE);
      else prepare_job(1, 6'd56, 6'd58, 6'd3, 6'd63, 16'h0405, 16'h0201, 16'hCAFE);
      r = job_raddr[i];
      cpu_read_check("coherence fill", r, latency);
      cpu_read_check("coherence fill", r + 6'd1, latency);
      cpu_read_check("coherence hit", r, latency);
      if (latency != 1) begin
        $display("FAIL coherence: eTPU %0d result word %0d not cached (latency %0d)", i, r,
                 latency);
        errors++;
      end
      cpu_read_check("coherence hit", r + 6'd1, latency);
      if (latency != 1) begin
        $display("FAIL coherence: eTPU %0d result word %0d not cached (latency %0d)", i, r + 1,
                 latency);
        errors++;
      end
      start_jobs(2'(1 << i));
      wait_jobs("coherence", 2'(1 << i));
      for (int k = 0; k < 2; k++) begin
        cpu_read_check("coherence after job", r + 6'(k), latency);
        if (latency < 2) begin
          $display("FAIL coherence: eTPU %0d result word %0d still hit after the job", i, r + k);
          errors++;
        end
        if (mem[r+6'(k)] !== exp_half[i][k]) begin
          $display("FAIL coherence: eTPU %0d result word %0d not written", i, r + k);
          errors++;
        end
      end
      check_job("coherence", i);
    end

    // The same, with the CPU reading result words over and over while the job writes them, so
    // refills race with the eTPU's writes. The CPU alternates between the word the eTPU writes next
    // and the result word two away, which maps to the same cache line, so every read misses: the
    // eTPU write then either wins the arbiter before the refill (the refill reads the new word) or
    // lands in the refill's response cycle (the cache must drop the refilled line). With one eTPU
    // alone, round-robin makes its writes after the first always lose to a waiting refill, so the
    // other eTPU streams a long job meanwhile to shift the arbiter's phase, and random gaps between
    // the reads vary it further.
    for (int rep = 0; rep < 8; rep++) begin
      for (int i = 0; i < 2; i++) begin
        for (int k = 0; k < 14; k++) job_words[1-i][k] = 16'(16'h0B0D * (k + rep) + 16'(i));
        if (i == 0) prepare_job(1, 6'd0, 6'd48, 6'd12, 6'd60, 16'h0302, 16'hFD04, 16'h9999);
        else prepare_job(0, 6'd24, 6'd26, 6'd14, 6'd42, 16'h0506, 16'h02FE, 16'h6666);
        for (int k = 0; k < 4; k++) job_words[i][k] = 16'(16'h1357 * (k + 5 + rep) + 16'(i));
        if (i == 0) prepare_job(0, 6'd28, 6'd30, 6'd4, 6'd42, 16'h7F01, 16'hF00F, 16'h5555);
        else prepare_job(1, 6'd4, 6'd48, 6'd4, 6'd60, 16'h017F, 16'h0FF0, 16'hAAAA);
        r = job_raddr[i];
        traffic_on = 1'b1;
        fork
          begin
            start_jobs(2'b11);
            wait_jobs("coherence race", 2'b11);
            traffic_on = 1'b0;
          end
          while (traffic_on) begin
            pick = (wr_count[i] < 4) ? wr_count[i] : rnd(4);
            idle_cycles(1 + rnd(3));
            cpu_read_check("coherence race", r + 6'(pick), latency);
            cpu_read_check("coherence race", r + 6'((pick + 2) % 4), latency);
          end
        join
        for (int k = 0; k < 4; k++) begin
          cpu_read_check("coherence race after job", r + 6'(k), latency);
        end
        check_job("coherence race", 1 - i);
        check_job("coherence race", i);
      end
    end
    if (race_reads == 0 || refill_discards == 0) begin
      $display("FAIL coherence race: %0d CPU reads overlapped an eTPU write, %0d refills dropped",
               race_reads, refill_discards);
      errors++;
    end
    if ($test$plusargs("VERBOSE"))
      $display("INFO coherence race: %0d CPU reads overlapped an eTPU write, %0d refills dropped",
               race_reads, refill_discards);

    // 5. Random jobs on one or both eTPUs, with random start skew, a cached result word per job,
    // and random CPU traffic over every address.
    for (int round = 0; round < RANDOM_ROUNDS; round++) begin
      mask = 1 + rnd(3);
      if (mask[0]) random_job(0, REGION0);
      if (mask[1]) random_job(1, REGION1);
      for (int i = 0; i < 2; i++) begin
        if (mask[i]) cpu_read_check("random fill", job_raddr[i] + 6'(rnd(4)), latency);
      end
      traffic_on = 1'b1;
      fork
        begin
          if (mask == 3) begin
            first = rnd(2);
            skew = rnd(12);
            if (skew == 0) begin
              start_jobs(2'b11);
            end else begin
              start_jobs(2'(1 << first));
              idle_cycles(skew);
              start_jobs(2'(1 << (1 - first)));
            end
          end else begin
            start_jobs(2'(mask));
          end
          wait_jobs("random", 2'(mask));
          traffic_on = 1'b0;
        end
        cpu_traffic(1'b1);
      join
      for (int i = 0; i < 2; i++) begin
        if (mask[i]) begin
          report("random", i);
          check_job("random", i);
        end
      end
    end
    if ($test$plusargs("VERBOSE"))
      $display("INFO %0d CPU accesses, %0d CPU reads overlapped an eTPU write to their word",
               cpu_ops, race_reads);

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
