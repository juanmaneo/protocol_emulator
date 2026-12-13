// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for systemverilog/rtl/etpu_single.sv with the real br_sram_arbiter and br_sram.
// Client 0 is the testbench's SRAM access port, clients 1 and 3 are random background readers,
// and client 2 is the eTPU's single SRAM client. It prints PASS or FAIL.
module tb_etpu_single;
  localparam int PORT = 2;
  localparam int TIMEOUT = 2000;

  logic clk = 1'b0;
  logic rst_n = 1'b0;

  // Testbench SRAM client.
  logic        c0_valid = 1'b0;
  logic        c0_write = 1'b0;
  logic [5:0]  c0_addr = '0;
  logic [15:0] c0_wdata = '0;

  // Background clients.
  logic        bg_enable = 1'b0;
  logic        bg_valid;
  logic [5:0]  bg_addr;
  logic        bg3_valid;
  logic [5:0]  bg3_addr;
  logic [15:0] lfsr;

  // etpu_port control.
  logic        start = 1'b0;
  logic [5:0]  base_addr = '0;
  logic [5:0]  stream_addr = '0;
  logic [5:0]  stream_count = '0;
  logic [5:0]  result_addr = '0;
  logic        busy;
  logic        done;
  logic        p_req_valid;
  logic        p_req_write;
  logic [5:0]  p_req_addr;
  logic [15:0] p_req_wdata;
  logic [1:0]  op;
  logic [15:0] op_data;
  logic        out_valid;
  logic [31:0] out_data;

  logic [3:0]       req_valid;
  logic [3:0]       req_write;
  logic [3:0][5:0]  req_addr;
  logic [3:0][15:0] req_wdata;
  logic [3:0]       req_ready;
  logic [3:0]       rsp_valid;
  logic [15:0]      rsp_data;
  logic             snoop_valid;
  logic [5:0]       snoop_addr;
  logic [1:0]       snoop_client;
  logic             sram_ce;
  logic             sram_we;
  logic [5:0]       sram_addr;
  logic [15:0]      sram_wdata;
  logic [15:0]      sram_rdata;

  assign req_valid = {bg3_valid, p_req_valid, bg_valid, c0_valid};
  assign req_write = {1'b0, p_req_write, 1'b0, c0_write};
  assign req_addr  = {bg3_addr, p_req_addr, bg_addr, c0_addr};
  assign req_wdata = {16'd0, p_req_wdata, 16'd0, c0_wdata};

  always #5 clk = ~clk;

  etpu_single dut (
      .clk,
      .rst_n,
      .start,
      .base_addr,
      .stream_addr,
      .stream_count,
      .result_addr,
      .busy,
      .done,
      .req_valid (p_req_valid),
      .req_write (p_req_write),
      .req_addr  (p_req_addr),
      .req_wdata (p_req_wdata),
      .req_ready (req_ready[PORT]),
      .rsp_valid (rsp_valid[PORT]),
      .rsp_data
  );

  assign op = dut.port.op;
  assign op_data = dut.port.op_data;
  assign out_valid = dut.matrix.out_valid;
  assign out_data = dut.matrix.out_data;

  br_sram_arbiter arbiter (
      .clk,
      .rst_n,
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
      .sram_ce,
      .sram_we,
      .sram_addr,
      .sram_wdata,
      .sram_rdata
  );

  br_sram memory (
      .clk,
      .ce   (sram_ce),
      .we   (sram_we),
      .addr (sram_addr),
      .wdata(sram_wdata),
      .rdata(sram_rdata)
  );

  // Background reads hold their request until accepted; the addresses avoid every job region.
  always @(posedge clk) begin
    if (!rst_n) begin
      lfsr <= 16'hACE1;
      bg_valid <= 1'b0;
      bg_addr <= 6'd56;
      bg3_valid <= 1'b0;
      bg3_addr <= 6'd56;
    end else begin
      lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
      if (!bg_valid || req_ready[1]) begin
        bg_valid <= bg_enable & lfsr[0];
        bg_addr <= {3'b111, lfsr[3:1]};
      end
      if (!bg3_valid || req_ready[3]) begin
        bg3_valid <= bg_enable & (lfsr[4] | lfsr[7]);
        bg3_addr <= {3'b111, lfsr[10:8]};
      end
    end
  end

  // ---------------------------------------------------------------------------------------------
  // Protocol monitor for etpu_port. It samples the values that the rising edge commits.
  int          errors = 0;
  int          op_count = 0;
  logic [17:0] op_log [128];
  int          wr_count = 0;
  logic [21:0] wr_log [16];
  int          out_count = 0;
  logic [31:0] out_log [8];
  int          done_count = 0;
  int          stall_count = 0;
  logic        in_flight = 1'b0;
  logic        pending = 1'b0;
  logic        stalled = 1'b0;
  logic        prev_done = 1'b0;
  logic        held_write = 1'b0;
  logic [5:0]  held_addr = '0;
  logic [15:0] held_wdata = '0;

  always @(posedge clk) begin
    if (!rst_n) begin
      in_flight = 1'b0;
      pending = 1'b0;
      stalled = 1'b0;
      prev_done = 1'b0;
    end else begin
      if (pending !== rsp_valid[PORT]) begin
        $display("FAIL response tag: pending=%b rsp_valid=%b", pending, rsp_valid[PORT]);
        errors++;
      end
      if ((pending || in_flight) && p_req_valid) begin
        $display("FAIL second request while a response is pending");
        errors++;
      end
      if (stalled && (p_req_valid !== 1'b1 || p_req_write !== held_write ||
                      p_req_addr !== held_addr || p_req_wdata !== held_wdata)) begin
        $display("FAIL stalled request changed");
        errors++;
      end
      if (p_req_valid && !busy) begin
        $display("FAIL request while idle");
        errors++;
      end
      if (op != 2'd0 && !busy) begin
        $display("FAIL eTPU operation while idle");
        errors++;
      end
      if ((op == 2'd0 || op == 2'd3) && op_data !== 16'd0) begin
        $display("FAIL nonzero op_data %h with op %0d", op_data, op);
        errors++;
      end
      if (done && (prev_done || busy)) begin
        $display("FAIL done is not a single idle-cycle pulse");
        errors++;
      end

      if (op != 2'd0 && op_count < 128) begin
        op_log[op_count] = {op, op_data};
        op_count++;
      end
      if (out_valid && out_count < 8) begin
        out_log[out_count] = out_data;
        out_count++;
      end
      if (p_req_valid && req_ready[PORT] && p_req_write && wr_count < 16) begin
        wr_log[wr_count] = {p_req_addr, p_req_wdata};
        wr_count++;
      end
      if (done) done_count++;
      if (p_req_valid && !req_ready[PORT]) stall_count++;

      pending = in_flight;
      in_flight = p_req_valid && req_ready[PORT];
      stalled = p_req_valid && !req_ready[PORT];
      held_write = p_req_write;
      held_addr = p_req_addr;
      held_wdata = p_req_wdata;
      prev_done = done;
    end
  end

  // ---------------------------------------------------------------------------------------------
  task automatic sram_access(input logic write, input logic [5:0] addr, input logic [15:0] wdata,
                             output logic [15:0] rdata);
    c0_valid = 1'b1;
    c0_write = write;
    c0_addr = addr;
    c0_wdata = wdata;
    #1;
    while (!req_ready[0]) begin
      @(posedge clk);
      #1;
    end
    @(posedge clk);
    #1;
    c0_valid = 1'b0;
    c0_write = 1'b0;
    // The response is in cycle g+2, where g is the grant cycle (systemverilog/rtl/br_sram_arbiter.sv), so one
    // more edge passes before it is sampled.
    @(posedge clk);
    #1;
    if (rsp_valid[0] !== 1'b1) begin
      $display("FAIL testbench client response missing");
      errors++;
    end
    rdata = rsp_data;
  endtask

  task automatic sram_write(input logic [5:0] addr, input logic [15:0] wdata);
    logic [15:0] unused;
    sram_access(1'b1, addr, wdata, unused);
  endtask

  task automatic sram_read(input logic [5:0] addr, output logic [15:0] rdata);
    sram_access(1'b0, addr, '0, rdata);
  endtask

  task automatic clear_logs();
    op_count = 0;
    wr_count = 0;
    out_count = 0;
    done_count = 0;
  endtask

  task automatic pulse_start(input logic [5:0] base, input logic [5:0] saddr,
                             input logic [5:0] count, input logic [5:0] raddr);
    base_addr = base;
    stream_addr = saddr;
    stream_count = count;
    result_addr = raddr;
    start = 1'b1;
    @(posedge clk);
    #1;
    start = 1'b0;
  endtask

  task automatic wait_done(input string what);
    int cycles;
    cycles = 0;
    while (done_count == 0 && cycles < TIMEOUT) begin
      @(posedge clk);
      #1;
      cycles++;
    end
    if (done_count == 0) begin
      $display("FAIL %s: timeout waiting for done", what);
      errors++;
    end
  endtask

  // Preloads a job, runs it, and checks the eTPU operations, the outputs and the stored results.
  logic [15:0] job_words [64];

  task automatic run_job(input string what, input logic [5:0] base, input logic [5:0] saddr,
                         input logic [5:0] count, input logic [5:0] raddr,
                         input logic [15:0] w0, input logic [15:0] w1);
    int          acc [2];
    logic [15:0] weights [2];
    logic [31:0] expect_result [2];
    logic [15:0] expect_half [4];
    logic [15:0] word;
    logic [5:0]  a;

    weights[0] = w0;
    weights[1] = w1;
    sram_write(base, w0);
    sram_write(base + 6'd1, w1);
    for (int i = 0; i < int'(count); i++) sram_write(saddr + 6'(i), job_words[i]);
    for (int i = 0; i < 4; i++) sram_write(raddr + 6'(i), 16'hDEAD);

    acc[0] = 0;
    acc[1] = 0;
    for (int i = 0; i < int'(count); i++) begin
      for (int r = 0; r < 2; r++) begin
        acc[r] = acc[r] + int'($signed(weights[r][7:0])) * int'($signed(job_words[i][7:0])) +
                 int'($signed(weights[r][15:8])) * int'($signed(job_words[i][15:8]));
      end
    end
    for (int r = 0; r < 2; r++) expect_result[r] = (acc[r] < 0) ? 32'd0 : 32'(acc[r]);
    expect_half[0] = expect_result[0][15:0];
    expect_half[1] = expect_result[0][31:16];
    expect_half[2] = expect_result[1][15:0];
    expect_half[3] = expect_result[1][31:16];

    clear_logs();
    pulse_start(base, saddr, count, raddr);
    if (busy !== 1'b1) begin
      $display("FAIL %s: busy did not rise", what);
      errors++;
    end
    wait_done(what);
    if (busy !== 1'b0) begin
      $display("FAIL %s: busy high after done", what);
      errors++;
    end

    if (op_count != int'(count) + 4) begin
      $display("FAIL %s: %0d eTPU operations, want %0d", what, op_count, int'(count) + 4);
      errors++;
    end else begin
      if (op_log[0] !== {2'd1, w0} || op_log[1] !== {2'd1, w1}) begin
        $display("FAIL %s: LOAD operations %h %h", what, op_log[0], op_log[1]);
        errors++;
      end
      for (int i = 0; i < int'(count); i++) begin
        if (op_log[i + 2] !== {2'd2, job_words[i]}) begin
          $display("FAIL %s: STREAM %0d is %h", what, i, op_log[i + 2]);
          errors++;
        end
      end
      if (op_log[count + 2] !== {2'd3, 16'd0} || op_log[count + 3] !== {2'd3, 16'd0}) begin
        $display("FAIL %s: READ operations", what);
        errors++;
      end
    end

    if (out_count != 2 || out_log[0] !== expect_result[0] || out_log[1] !== expect_result[1]) begin
      $display("FAIL %s: eTPU outputs count=%0d %h %h want %h %h", what, out_count, out_log[0],
               out_log[1], expect_result[0], expect_result[1]);
      errors++;
    end

    if (wr_count != 4) begin
      $display("FAIL %s: %0d writes, want 4", what, wr_count);
      errors++;
    end else begin
      for (int i = 0; i < 4; i++) begin
        if (wr_log[i] !== {raddr + 6'(i), expect_half[i]}) begin
          $display("FAIL %s: write %0d is %h", what, i, wr_log[i]);
          errors++;
        end
      end
    end

    for (int i = 0; i < 4; i++) begin
      a = raddr + 6'(i);
      sram_read(a, word);
      if (word !== expect_half[i]) begin
        $display("FAIL %s: SRAM[%0d]=%h want %h", what, a, word, expect_half[i]);
        errors++;
      end
    end
  endtask

  task automatic idle_cycles(input int n);
    repeat (n) @(posedge clk);
    #1;
  endtask

  // ---------------------------------------------------------------------------------------------
  initial begin
    logic [15:0] word;

    repeat (2) @(posedge clk);
    #1;
    if (busy !== 1'b0 || done !== 1'b0 || p_req_valid !== 1'b0 || op !== 2'd0) begin
      $display("FAIL outputs during reset");
      errors++;
    end
    rst_n = 1'b1;
    idle_cycles(1);

    // Mixed signs, no contention.
    job_words[0] = 16'h0302;
    job_words[1] = 16'hFF05;
    job_words[2] = 16'h7F80;
    run_job("basic", 6'd0, 6'd8, 6'd3, 6'd32, 16'h0201, 16'hFC03);

    // Same with background traffic stalling every SRAM request.
    bg_enable = 1'b1;
    for (int i = 0; i < 6; i++) job_words[i] = 16'(16'h1111 * (i + 1));
    stall_count = 0;
    run_job("contended", 6'd2, 6'd10, 6'd6, 6'd36, 16'h7F7F, 16'h0180);
    if (stall_count == 0) begin
      $display("FAIL contended: the arbiter never stalled etpu_port");
      errors++;
    end

    // Zero-length stream with a base address that wraps from 63 to 0.
    run_job("empty stream", 6'd63, 6'd20, 6'd0, 6'd50, 16'h0101, 16'h0101);

    // Large positive accumulation and an all-negative row clamped by ReLU.
    for (int i = 0; i < 20; i++) job_words[i] = 16'h8080;
    run_job("long stream", 6'd4, 6'd12, 6'd20, 6'd40, 16'h8080, 16'h7F7F);

    // A start edge while busy, with different parameters, must be ignored.
    for (int i = 0; i < 4; i++) sram_write(6'd44 + 6'(i), 16'hBEEF);
    job_words[0] = 16'h0101;
    job_words[1] = 16'h0202;
    fork
      run_job("start while busy", 6'd0, 6'd8, 6'd2, 6'd32, 16'h0102, 16'h0304);
      begin
        wait (busy === 1'b1);
        idle_cycles(6);
        pulse_start(6'd4, 6'd12, 6'd5, 6'd44);
        idle_cycles(3);
        start = 1'b1;
        idle_cycles(2);
        start = 1'b0;
      end
    join
    idle_cycles(20);
    if (busy !== 1'b0 || done_count != 1) begin
      $display("FAIL start while busy retriggered: busy=%b done_count=%0d", busy, done_count);
      errors++;
    end
    for (int i = 0; i < 4; i++) begin
      sram_read(6'd44 + 6'(i), word);
      if (word !== 16'hBEEF) begin
        $display("FAIL start while busy overwrote SRAM[%0d]", 44 + i);
        errors++;
      end
    end

    // A start held high runs exactly one job.
    clear_logs();
    base_addr = 6'd0;
    stream_addr = 6'd8;
    stream_count = 6'd2;
    result_addr = 6'd32;
    start = 1'b1;
    wait_done("held start");
    idle_cycles(30);
    if (busy !== 1'b0 || done_count != 1) begin
      $display("FAIL held start retriggered: busy=%b done_count=%0d", busy, done_count);
      errors++;
    end
    start = 1'b0;

    // Reset in the middle of a job returns to idle; the next job runs normally.
    clear_logs();
    pulse_start(6'd4, 6'd12, 6'd20, 6'd40);
    idle_cycles(15);
    rst_n = 1'b0;
    idle_cycles(1);
    if (busy !== 1'b0 || done !== 1'b0 || p_req_valid !== 1'b0 || op !== 2'd0) begin
      $display("FAIL outputs after mid-job reset");
      errors++;
    end
    rst_n = 1'b1;
    idle_cycles(5);
    if (busy !== 1'b0) begin
      $display("FAIL busy after mid-job reset");
      errors++;
    end
    job_words[0] = 16'h0403;
    job_words[1] = 16'h0605;
    // Result addresses wrap from 63 to 0.
    run_job("after reset", 6'd16, 6'd18, 6'd2, 6'd62, 16'h0102, 16'h0201);

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
