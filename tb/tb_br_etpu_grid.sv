// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking system test for the four-bridge, four-eTPU grid.
module tb_br_etpu_grid;
  localparam int TIMEOUT = 800000;
  localparam int JOB_TIMEOUT = 4000;
  localparam int CPU_WORDS = 16;
  localparam int REGION_WORDS = 24;
  localparam int RANDOM_ROUNDS = 16;
  localparam int RACE_OFFSETS = 48;
  localparam int ETPU_READ_LAT = 2;

  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [3:0][7:0] ext_in = '0;
  logic [3:0][7:0] ext_out;
  logic [3:0] cfg_shift = '0;
  logic [3:0] cfg_in = '0;
  logic [3:0] cfg_update = '0;
  logic [3:0] req_valid = '0;
  logic [3:0] req_write = '0;
  logic [3:0][5:0] req_addr = '0;
  logic [3:0][15:0] req_wdata = '0;
  logic [3:0] req_ready;
  logic [3:0] rsp_valid;
  logic [3:0][15:0] rsp_data;
  logic [3:0] snoop_valid;
  logic [3:0][5:0] snoop_addr;
  logic [3:0][1:0] snoop_client;
  logic [3:0] etpu_start = '0;
  logic [3:0] etpu_sel = '0;
  logic flip_sel_after_start = 1'b0;
  logic [3:0][5:0] etpu_base_addr = '0;
  logic [3:0][5:0] etpu_stream_addr = '0;
  logic [3:0][5:0] etpu_stream_count = '0;
  logic [3:0][5:0] etpu_result_addr = '0;
  logic [3:0] etpu_busy;
  logic [3:0] etpu_done;

  always #5 clk = ~clk;

  br_etpu_grid dut (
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
      .etpu_sel,
      .etpu_base_addr,
      .etpu_stream_addr,
      .etpu_stream_count,
      .etpu_result_addr,
      .etpu_busy,
      .etpu_done
  );

  // Constant-index generated probes avoid Icarus's unsupported variable generate indexing.
  wire [7:0] mon_pt_req_valid;
  wire [7:0] mon_pt_req_write;
  wire [7:0][5:0] mon_pt_req_addr;
  wire [7:0][15:0] mon_pt_req_wdata;
  wire [7:0] mon_pt_req_ready;
  wire [7:0] mon_pt_rsp_valid;
  wire [7:0][15:0] mon_pt_rsp_data;
  wire [3:0][1:0] mon_op;
  wire [3:0][15:0] mon_op_data;
  wire [3:0] mon_out_valid;
  wire [3:0][31:0] mon_out_data;
  wire [3:0][3:0] mon_bridge_rsp_tags;
  wire [3:0][3:0] mon_bridge_arb_rsp;
  wire [3:0][5:0] mon_cache_pending_addr;
  wire [3:0] mon_cache_arb_cpu_rsp;
  wire [3:0] mon_cache_read_grant;
  wire [3:0] mon_efpga_rsp_tag;
  wire [3:0] mon_efpga_arb_rsp_tag;

  for (genvar k = 0; k < 4; k++) begin : g_probe_etpu
    assign mon_op[k] = dut.g_etpu[k].tpu.op;
    assign mon_op_data[k] = dut.g_etpu[k].tpu.op_data;
    assign mon_out_valid[k] = dut.g_etpu[k].tpu.out_valid;
    assign mon_out_data[k] = dut.g_etpu[k].tpu.out_data;
    for (genvar p = 0; p < 2; p++) begin : g_probe_port
      localparam int FLAT = 2*k + p;
      assign mon_pt_req_valid[FLAT] = dut.pt_req_valid[k][p];
      assign mon_pt_req_write[FLAT] = dut.pt_req_write[k][p];
      assign mon_pt_req_addr[FLAT] = dut.pt_req_addr[k][p];
      assign mon_pt_req_wdata[FLAT] = dut.pt_req_wdata[k][p];
      assign mon_pt_req_ready[FLAT] = dut.pt_req_ready[k][p];
      assign mon_pt_rsp_valid[FLAT] = dut.pt_rsp_valid[k][p];
      assign mon_pt_rsp_data[FLAT] = dut.pt_rsp_data[k][p];
    end
  end
  for (genvar b = 0; b < 4; b++) begin : g_probe_bridge
    assign mon_bridge_rsp_tags[b] = dut.g_bridge[b].br_rsp_valid;
    assign mon_efpga_rsp_tag[b] = dut.g_bridge[b].br_rsp_valid[3];
    assign mon_efpga_arb_rsp_tag[b] = dut.g_bridge[b].bridge.arb_rsp_valid[3];
    assign mon_bridge_arb_rsp[b] = dut.g_bridge[b].bridge.arb_rsp_valid;
    assign mon_cache_pending_addr[b] =
        dut.g_bridge[b].bridge.g_cpu_cache.cpu_cache.pending_addr_q;
    assign mon_cache_arb_cpu_rsp[b] = dut.g_bridge[b].bridge.arb_rsp_valid[0];
    assign mon_cache_read_grant[b] = dut.g_bridge[b].bridge.arb_req_valid[0] &&
        dut.g_bridge[b].bridge.arb_req_ready[0] && !dut.g_bridge[b].bridge.arb_req_write[0];
  end

  int errors = 0;
  int cycle = 0;
  int seed = 32'h5EED_7A11;
  logic [15:0] mem [4][64];
  logic [15:0] mem_old [4][64];
  int w_edge [4][64];
  // Race counts per bridge: reads overlapping a foreign write, and fills dropped by a write granted
  // at grant+1 (poison_q) or grant+2 (pending_snoop) of the cache's read.
  int race_reads [4];
  int grant1_discards [4];
  int refill_discards [4];
  logic prev_cache_read_grant [4];
  int cpu_outstanding [4];
  int cpu_stalls [4];
  int cpu_ops [4];
  logic traffic_on [4];

  logic [5:0] job_base [4];
  logic [5:0] job_saddr [4];
  logic [5:0] job_count [4];
  logic [5:0] job_raddr [4];
  logic [15:0] job_w [4][2];
  logic [15:0] job_words [4][64];
  logic [31:0] exp_result [4][2];
  logic [15:0] exp_half [4][4];
  int job_bridge [4];
  int job_client [4];
  logic job_sel [4];

  int op_count [4];
  int rd_count [4];
  int wr_count [4];
  int out_count [4];
  int done_count [4];
  int stall_count [4];
  int start_edge [4];
  int done_edge [4];
  int read_issue_edge [4];

  logic read_pending [4];
  logic [17:0] op_log [4][128];
  logic [31:0] out_log [4][8];
  logic pending_port [8];
  logic stalled_port [8];
  logic held_write [8];
  logic [5:0] held_addr [8];
  logic [15:0] held_wdata [8];
  logic prev_done [4];
  logic in_flight_port [8];

  function automatic int rnd(input int n);
    rnd = int'($unsigned($random(seed)) % n);
  endfunction

  function automatic int bridge_for(input int k, input logic sel);
    if (!sel) bridge_for = (k < 2) ? 0 : 3;
    else bridge_for = ((k == 0) || (k == 2)) ? 1 : 2;
  endfunction

  function automatic int client_for(input int k, input logic sel);
    case (bridge_for(k, sel))
      0: client_for = (k == 0) ? 1 : 2;
      1: client_for = (k == 0) ? 1 : 2;
      2: client_for = (k == 1) ? 1 : 2;
      default: client_for = (k == 2) ? 1 : 2;
    endcase
  endfunction

  function automatic int partner_for(input int k, input logic sel);
    if (!sel) partner_for = k ^ 1;
    else if ((k == 0) || (k == 2)) partner_for = 2 - k;
    else partner_for = 4 - k;
  endfunction

  task automatic monitor_port(input int flat);
    int k;
    logic v;
    logic w;
    logic rdy;
    logic rv;
    logic [5:0] a;
    logic [15:0] d;
    logic [5:0] want_addr;
    k = flat / 2;
    v = mon_pt_req_valid[flat];
    w = mon_pt_req_write[flat];
    a = mon_pt_req_addr[flat];
    d = mon_pt_req_wdata[flat];
    rdy = mon_pt_req_ready[flat];
    rv = mon_pt_rsp_valid[flat];

    if (pending_port[flat] !== rv) begin
      $display("FAIL eTPU %0d port %0d response tag: pending=%b rsp_valid=%b", k,
               flat % 2, pending_port[flat], rv);
      errors++;
    end
    if ((pending_port[flat] || in_flight_port[flat]) && v) begin
      $display("FAIL eTPU %0d port %0d requested with a response pending", k, flat % 2);
      errors++;
    end
    if (stalled_port[flat] && (v !== 1'b1 || w !== held_write[flat] ||
                               a !== held_addr[flat] || d !== held_wdata[flat])) begin
      $display("FAIL eTPU %0d port %0d changed a stalled request", k, flat % 2);
      errors++;
    end
    if ((v || ((flat % 2 == (job_sel[k] ? 1 : 0)) && mon_op[k] != 2'd0)) &&
        !etpu_busy[k]) begin
      $display("FAIL eTPU %0d request or operation while idle", k);
      errors++;
    end
    if (v && !rdy && (flat % 2 == (job_sel[k] ? 1 : 0))) stall_count[k]++;

    if (v && rdy) begin
      if (flat % 2 != (job_sel[k] ? 1 : 0)) begin
        $display("FAIL eTPU %0d used unselected port %0d", k, flat % 2);
        errors++;
      end
      if (w) begin
        want_addr = job_raddr[k] + 6'(wr_count[k]);
        if (wr_count[k] >= 4) begin
          $display("FAIL eTPU %0d extra write to %0d", k, a);
          errors++;
        end else if (a !== want_addr || d !== exp_half[k][wr_count[k]]) begin
          $display("FAIL eTPU %0d write %0d: addr/data %0d/%h want %0d/%h", k,
                   wr_count[k], a, d, want_addr, exp_half[k][wr_count[k]]);
          errors++;
        end
        if (snoop_valid[job_bridge[k]] !== 1'b1 ||
            snoop_addr[job_bridge[k]] !== a ||
            snoop_client[job_bridge[k]] !== 2'(job_client[k])) begin
          $display("FAIL eTPU %0d write snoop: bridge=%0d valid=%b addr=%0d client=%0d want client=%0d",
                   k, job_bridge[k], snoop_valid[job_bridge[k]],
                   snoop_addr[job_bridge[k]], snoop_client[job_bridge[k]], job_client[k]);
          errors++;
        end
        mem_old[job_bridge[k]][a] = mem[job_bridge[k]][a];
        mem[job_bridge[k]][a] = d;
        w_edge[job_bridge[k]][a] = cycle;
        wr_count[k]++;
      end else begin
        if (rd_count[k] < 2) want_addr = job_base[k] + 6'(rd_count[k]);
        else want_addr = job_saddr[k] + 6'(rd_count[k] - 2);
        if (rd_count[k] >= int'(job_count[k]) + 2 || a !== want_addr) begin
          $display("FAIL eTPU %0d read %0d from %0d want %0d", k, rd_count[k], a, want_addr);
          errors++;
        end
        rd_count[k]++;
      end
    end
    pending_port[flat] = in_flight_port[flat];
    in_flight_port[flat] = v && rdy;
    stalled_port[flat] = v && !rdy;
    held_write[flat] = w;
    held_addr[flat] = a;
    held_wdata[flat] = d;
  endtask

  always @(posedge clk) begin
    cycle++;
    if (!rst_n) begin
      for (int b = 0; b < 4; b++) begin
        cpu_outstanding[b] = 0;
        prev_cache_read_grant[b] = 1'b0;
      end
      for (int f = 0; f < 8; f++) begin
        pending_port[f] = 1'b0;
        in_flight_port[f] = 1'b0;
        stalled_port[f] = 1'b0;
      end
      for (int k = 0; k < 4; k++) begin
        prev_done[k] = 1'b0;
        read_pending[k] = 1'b0;
      end
    end else begin
      if (ext_out !== '0) begin
        $display("FAIL unconfigured fabric drives ext_out=%h", ext_out);
        errors++;
      end
      for (int b = 0; b < 4; b++) begin
        if ((mon_bridge_rsp_tags[b] & (mon_bridge_rsp_tags[b] - 4'd1)) !== 4'd0) begin
          $display("FAIL bridge %0d has multiple response tags %b", b, mon_bridge_rsp_tags[b]);
          errors++;
        end
        if ((mon_bridge_arb_rsp[b] & (mon_bridge_arb_rsp[b] - 4'd1)) !== 4'd0) begin
          $display("FAIL bridge %0d has multiple arbiter response tags %b", b,
                   mon_bridge_arb_rsp[b]);
          errors++;
        end
        if (mon_efpga_rsp_tag[b] !== 1'b0 || mon_efpga_arb_rsp_tag[b] !== 1'b0) begin
          $display("FAIL bridge %0d unconfigured eFPGA client responded", b);
          errors++;
        end
        if (mon_cache_arb_cpu_rsp[b] && snoop_valid[b] && snoop_client[b] != 2'd0 &&
            snoop_addr[b] == mon_cache_pending_addr[b]) begin
          refill_discards[b]++;
        end
        if (prev_cache_read_grant[b] && snoop_valid[b] && snoop_client[b] != 2'd0 &&
            snoop_addr[b] == mon_cache_pending_addr[b]) begin
          grant1_discards[b]++;
        end
        prev_cache_read_grant[b] = mon_cache_read_grant[b];
        if (rsp_valid[b]) begin
          if (cpu_outstanding[b] != 1) begin
            $display("FAIL bridge %0d CPU response with %0d requests outstanding", b,
                     cpu_outstanding[b]);
            errors++;
          end
          cpu_outstanding[b] = 0;
        end
        if (req_valid[b] && req_ready[b]) begin
          if (cpu_outstanding[b] != 0) begin
            $display("FAIL bridge %0d CPU request accepted while one is outstanding", b);
            errors++;
          end
          cpu_outstanding[b] = 1;
        end
      end
      for (int f = 0; f < 8; f++) monitor_port(f);
      for (int k = 0; k < 4; k++) begin
        if (etpu_done[k] && (prev_done[k] || etpu_busy[k])) begin
          $display("FAIL eTPU %0d done is not a single idle-cycle pulse", k);
          errors++;
        end
        if (etpu_done[k]) begin
          done_count[k]++;
          done_edge[k] = cycle - 1;
        end
        if (mon_op[k] != 2'd0 && op_count[k] < 128) begin
          op_log[k][op_count[k]] = {mon_op[k], mon_op_data[k]};
          op_count[k]++;
        end
        if (mon_out_valid[k] && out_count[k] < 8) begin
          out_log[k][out_count[k]] = mon_out_data[k];
          out_count[k]++;
        end
        // The answer is checked first: a READ may be sampled on the edge its predecessor's out_valid is.
        if (mon_out_valid[k]) begin
          if (!read_pending[k]) begin
            $display("FAIL eTPU %0d out_valid without a READ", k);
            errors++;
          end
          if (cycle - read_issue_edge[k] != ETPU_READ_LAT) begin
            $display("FAIL eTPU %0d READ latency: %0d cycles, want %0d", k,
                     cycle - read_issue_edge[k], ETPU_READ_LAT);
            errors++;
          end
          read_pending[k] = 1'b0;
        end
        if (mon_op[k] == 2'd3) begin
          if (read_pending[k]) begin
            $display("FAIL eTPU %0d READ issued before the previous out_valid", k);
            errors++;
          end
          read_pending[k] = 1'b1;
          read_issue_edge[k] = cycle;
        end
        prev_done[k] = etpu_done[k];
      end
    end
  end

  initial begin
    repeat (TIMEOUT) @(posedge clk);
    $fatal(1, "timeout after %0d cycles", TIMEOUT);
  end

  task automatic cpu_access(input int b, input logic write,
                            input logic [5:0] addr, input logic [15:0] wdata,
                            output logic [15:0] rdata, output int latency,
                            output int accept_edge);
    req_valid[b] = 1'b1;
    req_write[b] = write;
    req_addr[b] = addr;
    req_wdata[b] = wdata;
    #1;
    while (!req_ready[b]) begin
      cpu_stalls[b]++;
      @(posedge clk);
      #1;
    end
    @(posedge clk);
    #1;
    accept_edge = cycle;
    req_valid[b] = 1'b0;
    req_write[b] = 1'b0;
    if (write) mem[b][addr] = wdata;
    latency = 1;
    while (rsp_valid[b] !== 1'b1 && latency < 30) begin
      @(posedge clk);
      #1;
      latency++;
    end
    if (rsp_valid[b] !== 1'b1) begin
      $display("FAIL bridge %0d CPU response missing for %s of %0d", b,
               write ? "write" : "read", addr);
      errors++;
    end
    rdata = rsp_data[b];
    cpu_ops[b]++;
  endtask

  task automatic cpu_write(input int b, input logic [5:0] addr,
                           input logic [15:0] wdata);
    logic [15:0] unused;
    int latency;
    int accept_edge;
    cpu_access(b, 1'b1, addr, wdata, unused, latency, accept_edge);
  endtask

  task automatic cpu_read_check(input int b, input string what,
                                input logic [5:0] addr, output int latency);
    logic [15:0] word;
    int accept_edge;
    cpu_access(b, 1'b0, addr, '0, word, latency, accept_edge);
    if (w_edge[b][addr] >= accept_edge - 1) begin
      race_reads[b]++;
      if (word !== mem[b][addr] && word !== mem_old[b][addr]) begin
        $display("FAIL %s bridge %0d read SRAM[%0d]=%h during write, want %h or %h",
                 what, b, addr, word, mem_old[b][addr], mem[b][addr]);
        errors++;
      end
    end else if (word !== mem[b][addr]) begin
      $display("FAIL %s bridge %0d read SRAM[%0d]=%h want %h", what, b, addr, word,
               mem[b][addr]);
      errors++;
    end
  endtask

  task automatic idle_cycles(input int n);
    repeat (n) @(posedge clk);
    #1;
  endtask

  task automatic cpu_traffic(input int b, input logic any_read);
    int r;
    int latency;
    logic [5:0] a;
    while (traffic_on[b]) begin
      r = rnd(10);
      if (r < 5) begin
        if (any_read) a = 6'(rnd(64));
        else a = 6'd8 + 6'(rnd(CPU_WORDS));
        cpu_read_check(b, "CPU traffic", a, latency);
      end else if (r < 8) begin
        cpu_write(b, 6'd8 + 6'(rnd(CPU_WORDS)), 16'(rnd(65536)));
      end else begin
        idle_cycles(1 + rnd(3));
      end
    end
  endtask

  task automatic prepare_job(input int k, input logic sel,
                             input logic [5:0] base, input logic [5:0] saddr,
                             input logic [5:0] count, input logic [5:0] raddr,
                             input logic [15:0] w0, input logic [15:0] w1,
                             input logic [15:0] rfill);
    int b;
    int acc [2];
    b = bridge_for(k, sel);
    job_bridge[k] = b;
    job_client[k] = client_for(k, sel);
    job_sel[k] = sel;
    job_base[k] = base;
    job_saddr[k] = saddr;
    job_count[k] = count;
    job_raddr[k] = raddr;
    job_w[k][0] = w0;
    job_w[k][1] = w1;
    cpu_write(b, base, w0);
    cpu_write(b, base + 6'd1, w1);
    for (int j = 0; j < int'(count); j++) cpu_write(b, saddr + 6'(j), job_words[k][j]);
    for (int j = 0; j < 4; j++) cpu_write(b, raddr + 6'(j), rfill);

    acc[0] = 0;
    acc[1] = 0;
    for (int j = 0; j < int'(count); j++) begin
      for (int row = 0; row < 2; row++) begin
        acc[row] = acc[row] +
                   int'($signed(job_w[k][row][7:0])) * int'($signed(job_words[k][j][7:0])) +
                   int'($signed(job_w[k][row][15:8])) * int'($signed(job_words[k][j][15:8]));
      end
    end
    for (int row = 0; row < 2; row++)
      exp_result[k][row] = (acc[row] < 0) ? 32'd0 : 32'(acc[row]);
    exp_half[k][0] = exp_result[k][0][15:0];
    exp_half[k][1] = exp_result[k][0][31:16];
    exp_half[k][2] = exp_result[k][1][15:0];
    exp_half[k][3] = exp_result[k][1][31:16];
  endtask

  task automatic start_jobs(input logic [3:0] mask);
    for (int k = 0; k < 4; k++) begin
      if (mask[k]) begin
        etpu_base_addr[k] = job_base[k];
        etpu_stream_addr[k] = job_saddr[k];
        etpu_stream_count[k] = job_count[k];
        etpu_result_addr[k] = job_raddr[k];
        op_count[k] = 0;
        rd_count[k] = 0;
        wr_count[k] = 0;
        out_count[k] = 0;
        done_count[k] = 0;
        stall_count[k] = 0;
        etpu_sel[k] = job_sel[k];
      end
    end
    etpu_start = mask;
    @(posedge clk);
    #1;
    etpu_start = '0;
    if (flip_sel_after_start) begin
      for (int k = 0; k < 4; k++)
        if (mask[k]) etpu_sel[k] = ~etpu_sel[k];
      flip_sel_after_start = 1'b0;
    end
    for (int k = 0; k < 4; k++) begin
      if (mask[k]) begin
        start_edge[k] = cycle;
        if (etpu_busy[k] !== 1'b1) begin
          $display("FAIL eTPU %0d busy did not rise", k);
          errors++;
        end
      end
    end
  endtask

  task automatic wait_jobs(input string what, input logic [3:0] mask);
    int n;
    n = 0;
    while (((mask[0] && done_count[0] == 0) || (mask[1] && done_count[1] == 0) ||
            (mask[2] && done_count[2] == 0) || (mask[3] && done_count[3] == 0)) &&
           n < JOB_TIMEOUT) begin
      @(posedge clk);
      #1;
      n++;
    end
    for (int k = 0; k < 4; k++) begin
      if (mask[k] && done_count[k] == 0) begin
        $display("FAIL %s: eTPU %0d timeout waiting for done", what, k);
        errors++;
      end
    end
  endtask

  function automatic int job_cycles(input int k);
    job_cycles = done_edge[k] - start_edge[k];
  endfunction

  // Start edge to done for n stream words: the two LOAD and n STREAM states, the two READ states,
  // and every SRAM access (two LOADs, n STREAMs, four writes), which takes one request cycle plus
  // SRAM_LAT response-wait cycles. Each READ state costs its operation cycle plus the fixed READ
  // response latency, asserted independently above so this expectation cannot drift with RTL.
  localparam int SRAM_LAT = 2;
  function automatic int job_cycles_expected(input int n);
    job_cycles_expected = 2 + n + 2 * (ETPU_READ_LAT + 1) + (6 + n) * (SRAM_LAT + 1);
  endfunction

  task automatic check_job(input string what, input int k);
    int latency;
    logic [5:0] a;
    logic [15:0] word;
    int accept_edge;
    int b;
    b = job_bridge[k];
    if (done_count[k] != 1 || etpu_busy[k] !== 1'b0) begin
      $display("FAIL %s: eTPU %0d done_count=%0d busy=%b", what, k, done_count[k],
               etpu_busy[k]);
      errors++;
    end
    if (op_count[k] != int'(job_count[k]) + 4) begin
      $display("FAIL %s: eTPU %0d ran %0d operations, want %0d", what, k, op_count[k],
               int'(job_count[k]) + 4);
      errors++;
    end else begin
      if (op_log[k][0] !== {2'd1, job_w[k][0]} || op_log[k][1] !== {2'd1, job_w[k][1]}) begin
        $display("FAIL %s: eTPU %0d LOAD operations %h %h", what, k,
                 op_log[k][0], op_log[k][1]);
        errors++;
      end
      for (int j = 0; j < int'(job_count[k]); j++) begin
        if (op_log[k][j+2] !== {2'd2, job_words[k][j]}) begin
          $display("FAIL %s: eTPU %0d STREAM %0d is %h", what, k, j, op_log[k][j+2]);
          errors++;
        end
      end
      if (op_log[k][job_count[k]+2] !== {2'd3, 16'd0} ||
          op_log[k][job_count[k]+3] !== {2'd3, 16'd0}) begin
        $display("FAIL %s: eTPU %0d READ operations", what, k);
        errors++;
      end
    end
    if (out_count[k] != 2 || out_log[k][0] !== exp_result[k][0] ||
        out_log[k][1] !== exp_result[k][1]) begin
      $display("FAIL %s: eTPU %0d outputs count=%0d %h %h want %h %h", what, k,
               out_count[k], out_log[k][0], out_log[k][1], exp_result[k][0], exp_result[k][1]);
      errors++;
    end
    if (rd_count[k] != int'(job_count[k]) + 2 || wr_count[k] != 4) begin
      $display("FAIL %s: eTPU %0d made %0d reads and %0d writes", what, k, rd_count[k],
               wr_count[k]);
      errors++;
    end
    for (int j = 0; j < 4; j++) begin
      a = job_raddr[k] + 6'(j);
      cpu_access(b, 1'b0, a, '0, word, latency, accept_edge);
      if (word !== exp_half[k][j]) begin
        $display("FAIL %s: eTPU %0d result SRAM[%0d]=%h want %h", what, k, a, word,
                 exp_half[k][j]);
        errors++;
      end
    end
  endtask

  task automatic report(input string what, input int k);
    if ($test$plusargs("VERBOSE"))
      $display("INFO %s: eTPU %0d bridge=%0d client=%0d sel=%0d count=%0d cycles=%0d expected=%0d stalls=%0d",
               what, k, job_bridge[k], job_client[k], job_sel[k], job_count[k], job_cycles(k),
               job_cycles_expected(int'(job_count[k])), stall_count[k]);
  endtask

  task automatic random_job(input int k, input logic sel);
    int n;
    int slack;
    int g;
    int pos;
    int j;
    int t;
    int size [3];
    int order [3];
    int start [3];
    int region;
    n = rnd(15);
    region = (client_for(k, sel) == 1) ? 24 : 48;
    size[0] = 2;
    size[1] = n;
    size[2] = 4;
    for (int i = 0; i < 3; i++) order[i] = i;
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
    for (int i = 0; i < 3; i++) begin
      g = rnd(slack + 1);
      slack -= g;
      pos += g;
      start[order[i]] = pos;
      pos += size[order[i]];
    end
    for (int i = 0; i < n; i++) job_words[k][i] = 16'(rnd(65536));
    prepare_job(k, sel, 6'(region + start[0]), 6'(region + start[1]), 6'(n),
                6'(region + start[2]), 16'(rnd(65536)), 16'(rnd(65536)),
                16'(rnd(65536)));
  endtask

  // The first read starts first_delay cycles after the jobs, so sweeping first_delay moves the
  // CPU miss across every cycle of the writer's result window.
  task automatic race_reader(input int b, input int k, input int first_delay);
    int latency;
    int pick;
    logic [5:0] r;
    r = job_raddr[k];
    idle_cycles(first_delay);
    while (traffic_on[b]) begin
      pick = (wr_count[k] < 4) ? wr_count[k] : rnd(4);
      idle_cycles(1 + rnd(3));
      cpu_read_check(b, "coherence race", r + 6'(pick), latency);
      cpu_read_check(b, "coherence race", r + 6'((pick + 2) % 4), latency);
    end
  endtask

  initial begin
    int latency;
    int mask;
    int first;
    int skew;
    int ops_before;
    int k;
    int sel_int;
    int partner;
    int b;
    int region;
    logic [3:0] run_mask;
    logic [5:0] r;

    for (int bridge = 0; bridge < 4; bridge++) begin
      cpu_outstanding[bridge] = 0;
      cpu_stalls[bridge] = 0;
      cpu_ops[bridge] = 0;
      traffic_on[bridge] = 1'b0;
      race_reads[bridge] = 0;
      grant1_discards[bridge] = 0;
      refill_discards[bridge] = 0;
      for (int a = 0; a < 64; a++) w_edge[bridge][a] = -1;
    end
    repeat (2) @(posedge clk);
    #1;
    if (etpu_busy !== 4'b0000 || etpu_done !== 4'b0000 || req_ready !== 4'b0000 ||
        rsp_valid !== 4'b0000) begin
      $display("FAIL outputs during reset");
      errors++;
    end
    rst_n = 1'b1;
    idle_cycles(1);
    if (ext_out !== '0) begin
      $display("FAIL unconfigured fabric drives ext_out=%h", ext_out);
      errors++;
    end

    // Initialize every word in every bridge, then verify it through that bridge's CPU/cache.
    for (int bridge = 0; bridge < 4; bridge++)
      for (int a = 0; a < 64; a++) cpu_write(bridge, 6'(a), 16'(rnd(65536)));
    for (int bridge = 0; bridge < 4; bridge++)
      for (int a = 0; a < 64; a++) cpu_read_check(bridge, "preload", 6'(a), latency);

    // Solo job on each eTPU/sel combination; the cycle count must match job_cycles_expected.
    for (int sel_loop = 0; sel_loop < 2; sel_loop++) begin
      for (int i = 0; i < 4; i++) begin
        for (int j = 0; j < 5 + i; j++)
          job_words[i][j] = 16'(16'h1357 * (j + 2 + i) ^ (16'h0711 * sel_loop));
        region = (client_for(i, 1'(sel_loop)) == 1) ? 24 : 48;
        prepare_job(i, 1'(sel_loop), 6'(region), 6'(region + 2), 6'(5 + i),
                    6'(region + 12), 16'(16'h0201 + 16'h0301 * i),
                    16'(16'hFC03 + 16'h0101 * sel_loop), 16'hDEAD);
        // Change the live selector after acceptance; the selected bridge must stay fixed for the job.
        flip_sel_after_start = 1'b1;
        start_jobs(4'(1 << i));
        wait_jobs("solo", 4'(1 << i));
        report("solo", i);
        if (job_cycles(i) != job_cycles_expected(int'(job_count[i])) ||
            stall_count[i] != 0) begin
          $display("FAIL solo eTPU %0d sel=%0d: %0d cycles, %0d stalls, want %0d and 0",
                   i, sel_loop, job_cycles(i), stall_count[i],
                   job_cycles_expected(int'(job_count[i])));
          errors++;
        end
        check_job("solo", i);
      end
    end

    // Four jobs together with both complementary bridge-selection patterns.
    for (int layout = 0; layout < 2; layout++) begin
      for (int i = 0; i < 4; i++) begin
        sel_int = (layout == 0) ? ((i == 1) || (i == 2)) : ((i == 0) || (i == 3));
        region = (client_for(i, 1'(sel_int)) == 1) ? 24 : 48;
        for (int j = 0; j < 6 + i; j++)
          job_words[i][j] = 16'(16'h2357 * (j + 3 + i) + 16'h1011 * layout);
        prepare_job(i, 1'(sel_int), 6'(region), 6'(region + 2), 6'(6 + i),
                    6'(region + 14), 16'(16'h80FF + i), 16'(16'h0C0D + layout),
                    16'(16'h1234 + i));
      end
      start_jobs(4'b1111);
      wait_jobs("four-way concurrent", 4'b1111);
      for (int i = 0; i < 4; i++) begin
        report("four-way concurrent", i);
        check_job("four-way concurrent", i);
      end
    end

    // Concurrent jobs and independent random CPU clients on all four bridges.
    for (int i = 0; i < 4; i++) begin
      sel_int = (i == 1) || (i == 2);
      region = (client_for(i, 1'(sel_int)) == 1) ? 24 : 48;
      for (int j = 0; j < 10; j++) job_words[i][j] = 16'(16'hF00D - 16'h0505 * (j + i));
      prepare_job(i, 1'(sel_int), 6'(region), 6'(region + 2), 6'(10),
                  6'(region + 14), 16'(16'hFF01 + i), 16'(16'h7F80 - i), 16'h4321);
      traffic_on[i] = 1'b1;
      cpu_stalls[i] = 0;
      ops_before = cpu_ops[i];
    end
    fork
      begin
        start_jobs(4'b1111);
        wait_jobs("with CPU traffic", 4'b1111);
        for (int bridge = 0; bridge < 4; bridge++) traffic_on[bridge] = 1'b0;
      end
      cpu_traffic(0, 1'b0);
      cpu_traffic(1, 1'b0);
      cpu_traffic(2, 1'b0);
      cpu_traffic(3, 1'b0);
    join
    for (int i = 0; i < 4; i++) begin
      report("with CPU traffic", i);
      if (stall_count[i] == 0) begin
        $display("FAIL with CPU traffic: eTPU %0d was never stalled", i);
        errors++;
      end
      if (cpu_ops[i] - ops_before < 8) begin
        $display("FAIL with CPU traffic: bridge %0d had only %0d CPU accesses", i,
                 cpu_ops[i] - ops_before);
        errors++;
      end
      check_job("with CPU traffic", i);
    end

    // Cache two result words, prove hit latency, then prove each selected eTPU invalidates them.
    for (int sel_loop = 0; sel_loop < 2; sel_loop++) begin
      for (int i = 0; i < 4; i++) begin
        region = (client_for(i, 1'(sel_loop)) == 1) ? 24 : 48;
        for (int j = 0; j < 3; j++) job_words[i][j] = 16'(16'h0701 * (j + 1) + i);
        prepare_job(i, 1'(sel_loop), 6'(region), 6'(region + 2), 6'd3,
                    6'(region + 12), 16'(16'h0303 + i), 16'(16'h0102 + sel_loop), 16'hCAFE);
        b = job_bridge[i];
        r = job_raddr[i];
        cpu_read_check(b, "coherence fill", r, latency);
        cpu_read_check(b, "coherence fill", r + 6'd1, latency);
        cpu_read_check(b, "coherence hit", r, latency);
        if (latency != 2) begin
          $display("FAIL coherence: eTPU %0d sel=%0d first word hit latency %0d", i,
                   sel_loop, latency);
          errors++;
        end
        cpu_read_check(b, "coherence hit", r + 6'd1, latency);
        if (latency != 2) begin
          $display("FAIL coherence: eTPU %0d sel=%0d second word hit latency %0d", i,
                   sel_loop, latency);
          errors++;
        end
        start_jobs(4'(1 << i));
        wait_jobs("coherence", 4'(1 << i));
        for (int j = 0; j < 2; j++) begin
          cpu_read_check(b, "coherence after job", r + 6'(j), latency);
          if (latency != 3) begin
            $display("FAIL coherence: eTPU %0d sel=%0d result %0d latency %0d want 3 (miss)", i,
                     sel_loop, r + j, latency);
            errors++;
          end
          if (mem[b][r+6'(j)] !== exp_half[i][j]) begin
            $display("FAIL coherence: eTPU %0d result word %0d not written", i, r + j);
            errors++;
          end
        end
        check_job("coherence", i);
      end
    end

    // Refill/write races: the short writer and a long eTPU share a selected bridge, while the CPU
    // alternates result words that alias in the two-line cache. Each eTPU/sel target runs at every
    // CPU start offset below RACE_OFFSETS, so the first CPU miss can land one or two cycles before
    // each result store regardless of the random gaps.
    for (int rep = 0; rep < 8; rep++) begin
      k = rep % 4;
      sel_int = rep / 4;
      partner = partner_for(k, 1'(sel_int));
      b = bridge_for(k, 1'(sel_int));
      for (int j = 0; j < 14; j++) job_words[partner][j] = 16'(16'h0B0D * (j + rep) + k);
      for (int j = 0; j < 4; j++) job_words[k][j] = 16'(16'h1357 * (j + 5 + rep) + k);
      for (int d0 = 0; d0 < RACE_OFFSETS; d0++) begin
        // The partner occupies the other arbiter client and therefore the other eTPU region.
        region = (client_for(partner, 1'(sel_int)) == 1) ? 24 : 48;
        prepare_job(partner, 1'(sel_int), 6'(region), 6'(region + 2), 6'd14,
                    6'(region + 18), 16'(16'h0302 + rep), 16'(16'hFD04 - rep), 16'h9999);
        region = (client_for(k, 1'(sel_int)) == 1) ? 24 : 48;
        prepare_job(k, 1'(sel_int), 6'(region), 6'(region + 2), 6'd4,
                    6'(region + 12), 16'(16'h7F01 + rep), 16'(16'hF00F - rep), 16'h5555);
        traffic_on[b] = 1'b1;
        fork
          begin
            start_jobs((4'(1 << k)) | (4'(1 << partner)));
            wait_jobs("coherence race", (4'(1 << k)) | (4'(1 << partner)));
            traffic_on[b] = 1'b0;
          end
          race_reader(b, k, d0);
        join
        for (int j = 0; j < 4; j++) cpu_read_check(b, "coherence race after job",
                                                   job_raddr[k] + 6'(j), latency);
        check_job("coherence race", partner);
        check_job("coherence race", k);
      end
    end
    for (int bridge = 0; bridge < 4; bridge++) begin
      if (race_reads[bridge] == 0 || grant1_discards[bridge] == 0 ||
          refill_discards[bridge] == 0) begin
        $display("FAIL race bridge %0d: %0d race reads, %0d dropped at grant+1, %0d at grant+2",
                 bridge, race_reads[bridge], grant1_discards[bridge], refill_discards[bridge]);
        errors++;
      end
      if ($test$plusargs("VERBOSE"))
        $display("INFO race bridge %0d: %0d race reads, %0d dropped at grant+1, %0d at grant+2",
                 bridge, race_reads[bridge], grant1_discards[bridge], refill_discards[bridge]);
    end

    // Sixteen seeded random layouts, masks, selected ports and start skews with CPU traffic.
    for (int round = 0; round < RANDOM_ROUNDS; round++) begin
      mask = 1 + rnd(15);
      run_mask = 4'(mask);
      for (int i = 0; i < 4; i++) begin
        if (run_mask[i]) random_job(i, 1'(rnd(2)));
      end
      for (int i = 0; i < 4; i++) begin
        if (run_mask[i])
          cpu_read_check(job_bridge[i], "random fill",
                         job_raddr[i] + 6'(rnd(4)), latency);
      end
      for (int bridge = 0; bridge < 4; bridge++) traffic_on[bridge] = 1'b1;
      fork
        begin
          if (run_mask == 4'b1111) begin
            first = rnd(2);
            skew = rnd(12);
            if (skew == 0) start_jobs(run_mask);
            else begin
              start_jobs(4'(1 << first));
              idle_cycles(skew);
              start_jobs(4'(run_mask & ~(4'(1 << first))));
            end
          end else begin
            start_jobs(run_mask);
          end
          wait_jobs("random", run_mask);
          for (int bridge = 0; bridge < 4; bridge++) traffic_on[bridge] = 1'b0;
        end
        cpu_traffic(0, 1'b1);
        cpu_traffic(1, 1'b1);
        cpu_traffic(2, 1'b1);
        cpu_traffic(3, 1'b1);
      join
      for (int i = 0; i < 4; i++) begin
        if (run_mask[i]) begin
          report("random", i);
          check_job("random", i);
        end
      end
    end

    if (errors != 0) $fatal(1, "%0d errors", errors);
    $display("PASS");
    $finish_and_return(0);
  end
endmodule
