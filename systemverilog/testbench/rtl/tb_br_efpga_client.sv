// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// br_efpga_client as arbiter client 3, against the real br_sram_arbiter and br_sram. Client 0 is
// the bench's own SRAM port, and clients 1 and 2 are background readers that contend for the SRAM
// when enabled. A monitor keeps a model of the SRAM from every accepted write and checks the
// client's request and response protocol. Inputs change 1 time unit after a rising edge and outputs
// are sampled at that point. Prints exactly PASS on success, and exits through $fatal on failure.
module tb_br_efpga_client;
  localparam int CLIENT = 3;
  localparam int TIMEOUT = 50;

  logic clk = 1'b0;
  logic rst_n = 1'b0;

  // Fabric side of the client.
  logic        bit_in = 1'b0;
  logic        shift = 1'b0;
  logic        go = 1'b0;
  logic        busy;
  logic        rsp_bit;
  logic        f_req_valid;
  logic        f_req_write;
  logic [5:0]  f_req_addr;
  logic [15:0] f_req_wdata;

  // Bench SRAM client.
  logic        c0_valid = 1'b0;
  logic        c0_write = 1'b0;
  logic [5:0]  c0_addr = '0;
  logic [15:0] c0_wdata = '0;

  // Background readers. bg_force makes them request every cycle.
  logic        bg_enable = 1'b0;
  logic        bg_force = 1'b0;
  logic        bg1_valid;
  logic [5:0]  bg1_addr;
  logic        bg2_valid;
  logic [5:0]  bg2_addr;
  logic [15:0] lfsr;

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

  assign req_valid = {f_req_valid, bg2_valid, bg1_valid, c0_valid};
  assign req_write = {f_req_write, 1'b0, 1'b0, c0_write};
  assign req_addr  = {f_req_addr, bg2_addr, bg1_addr, c0_addr};
  assign req_wdata = {f_req_wdata, 16'd0, 16'd0, c0_wdata};

  always #5 clk = ~clk;

  br_efpga_client dut (
      .clk,
      .rst_n,
      .bit_in,
      .shift,
      .go,
      .busy,
      .rsp_bit,
      .req_valid(f_req_valid),
      .req_write(f_req_write),
      .req_addr (f_req_addr),
      .req_wdata(f_req_wdata),
      .req_ready(req_ready[CLIENT]),
      .rsp_valid(rsp_valid[CLIENT]),
      .rsp_data
  );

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

  // Background reads hold their request until accepted.
  always @(posedge clk) begin
    if (!rst_n) begin
      lfsr <= 16'hACE1;
      bg1_valid <= 1'b0;
      bg1_addr <= '0;
      bg2_valid <= 1'b0;
      bg2_addr <= '0;
    end else begin
      lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
      if (!bg1_valid || req_ready[1]) begin
        bg1_valid <= bg_enable & (bg_force | lfsr[0]);
        bg1_addr <= lfsr[6:1];
      end
      if (!bg2_valid || req_ready[2]) begin
        bg2_valid <= bg_enable & (bg_force | lfsr[7] | lfsr[9]);
        bg2_addr <= lfsr[15:10];
      end
    end
  end

  // ---------------------------------------------------------------------------------------------
  // Monitor. It samples the values that the rising edge commits.
  int          errors = 0;
  logic [15:0] model [64];
  int          accepts = 0;
  int          responses = 0;
  int          stall_count = 0;
  logic [22:0] last_cmd = '0;
  logic [15:0] expect_rsp = '0;
  logic        wait_rsp = 1'b0;
  logic        pending = 1'b0;
  logic        stalled = 1'b0;
  logic [22:0] held_req = '0;

  always @(posedge clk) begin
    if (!rst_n) begin
      wait_rsp = 1'b0;
      pending = 1'b0;
      stalled = 1'b0;
    end else begin
      if (rsp_valid[CLIENT] !== pending) begin
        $display("FAIL response tag: pending=%b rsp_valid=%b", pending, rsp_valid[CLIENT]);
        errors++;
      end
      if (pending && rsp_data !== expect_rsp) begin
        $display("FAIL response data %h want %h", rsp_data, expect_rsp);
        errors++;
      end
      if ((wait_rsp || pending) && f_req_valid) begin
        $display("FAIL second request while a response is pending");
        errors++;
      end
      if (stalled && (f_req_valid !== 1'b1 ||
                      {f_req_write, f_req_addr, f_req_wdata} !== held_req)) begin
        $display("FAIL stalled request changed");
        errors++;
      end
      if (f_req_valid && !busy) begin
        $display("FAIL request while idle");
        errors++;
      end

      if (pending) responses++;
      if (f_req_valid && !req_ready[CLIENT]) stall_count++;
      if (f_req_valid && req_ready[CLIENT]) begin
        accepts++;
        last_cmd = {f_req_write, f_req_addr, f_req_wdata};
        // The SRAM is write-through, so a write responds with the word it wrote. A read responds
        // with the word committed before its grant.
        expect_rsp = f_req_write ? f_req_wdata : model[f_req_addr];
      end
      for (int c = 0; c < 4; c++) begin
        if (req_valid[c] && req_ready[c] && req_write[c]) model[req_addr[c]] = req_wdata[c];
      end

      // The response is two cycles after the grant, so it is checked one cycle after wait_rsp.
      pending = wait_rsp;
      wait_rsp = f_req_valid && req_ready[CLIENT];
      stalled = f_req_valid && !req_ready[CLIENT];
      held_req = {f_req_write, f_req_addr, f_req_wdata};
    end
  end

  // ---------------------------------------------------------------------------------------------
  task automatic idle_cycles(input int n);
    repeat (n) @(posedge clk);
    #1;
  endtask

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
    // The response is two cycles after the grant.
    @(posedge clk);
    #1;
    if (rsp_valid[0] !== 1'b1) begin
      $display("FAIL bench client response missing");
      errors++;
    end
    rdata = rsp_data;
  endtask

  task automatic sram_check(input string what, input logic [5:0] addr, input logic [15:0] want);
    logic [15:0] word;
    sram_access(1'b0, addr, '0, word);
    if (word !== want) begin
      $display("FAIL %s: SRAM[%0d]=%h want %h", what, addr, word, want);
      errors++;
    end
  endtask

  function automatic logic [22:0] wr(input logic [5:0] addr, input logic [15:0] data);
    return {1'b1, addr, data};
  endfunction

  function automatic logic [22:0] rd(input logic [5:0] addr);
    return {1'b0, addr, 16'd0};
  endfunction

  // Shifts cmd in, first bit first, and reads the previous response from rsp_bit on the first 16
  // shifts. With go_last, go rises together with the last bit and stays high after the task.
  task automatic shift_cmd(input logic [22:0] cmd, input logic go_last, output logic [15:0] prev);
    prev = '0;
    for (int i = 22; i >= 0; i--) begin
      bit_in = cmd[i];
      shift = 1'b1;
      if (i == 0 && go_last) go = 1'b1;
      if (i >= 7) prev[i - 7] = rsp_bit;
      @(posedge clk);
      #1;
    end
    shift = 1'b0;
    bit_in = 1'b0;
  endtask

  // Waits for busy to fall and returns the number of cycles it stayed high after the call.
  task automatic wait_idle(input string what, output int cycles);
    cycles = 0;
    while (busy === 1'b1 && cycles < TIMEOUT) begin
      @(posedge clk);
      #1;
      cycles++;
    end
    if (busy !== 1'b0) $fatal(1, "FAIL %s: timeout waiting for busy to fall", what);
  endtask

  // Shifts a command in while checking the previous response, starts it, and waits for the
  // response. want_busy > 0 checks the exact number of busy cycles.
  task automatic transact(input string what, input logic [22:0] cmd, input logic go_last,
                          input logic [15:0] want_prev, input int want_busy);
    logic [15:0] prev;
    int          n_before;
    int          cycles;

    n_before = accepts;
    shift_cmd(cmd, go_last, prev);
    if (prev !== want_prev) begin
      $display("FAIL %s: shifted-out response %h want %h", what, prev, want_prev);
      errors++;
    end
    if (!go_last) begin
      go = 1'b1;
      idle_cycles(1);
    end
    go = 1'b0;
    if (busy !== 1'b1 || f_req_valid !== 1'b1) begin
      $display("FAIL %s: busy=%b req_valid=%b after the go edge", what, busy, f_req_valid);
      errors++;
    end
    wait_idle(what, cycles);
    if (want_busy > 0 && cycles != want_busy) begin
      $display("FAIL %s: busy for %0d cycles want %0d", what, cycles, want_busy);
      errors++;
    end
    if (accepts != n_before + 1 || last_cmd !== cmd) begin
      $display("FAIL %s: %0d requests, last %h want one of %h", what, accepts - n_before,
               last_cmd, cmd);
      errors++;
    end
    if (rsp_bit !== expect_rsp[15]) begin
      $display("FAIL %s: rsp_bit %b want response MSB %b", what, rsp_bit, expect_rsp[15]);
      errors++;
    end
  endtask

  // ---------------------------------------------------------------------------------------------
  initial begin
    logic [15:0] prev;
    logic [15:0] want;
    logic [15:0] held_rsp;
    logic [22:0] cmd;
    int          n_before;
    int          cycles;

    // Reset, with the fabric inputs active: everything stays quiet.
    shift = 1'b1;
    bit_in = 1'b1;
    go = 1'b1;
    idle_cycles(1);
    go = 1'b0;
    idle_cycles(1);
    go = 1'b1;
    idle_cycles(1);
    if (busy !== 1'b0 || rsp_bit !== 1'b0 || f_req_valid !== 1'b0 || req_valid !== 4'b0) begin
      $display("FAIL outputs during reset");
      errors++;
    end
    go = 1'b0;
    shift = 1'b0;
    bit_in = 1'b0;
    rst_n = 1'b1;
    idle_cycles(2);
    if (busy !== 1'b0 || accepts != 0) begin
      $display("FAIL activity after reset");
      errors++;
    end

    for (int i = 0; i < 64; i++) sram_access(1'b1, 6'(i), 16'(16'hA500 ^ (i * 16'h0107)), want);

    // Uncontended write then read-back: busy for exactly three cycles each.
    transact("write", wr(6'd5, 16'h1234), 1'b0, 16'h0000, 3);
    want = expect_rsp;
    if (want !== 16'h1234) begin
      $display("FAIL write response %h is not the written word", want);
      errors++;
    end
    sram_check("write", 6'd5, 16'h1234);
    transact("read", rd(6'd5), 1'b0, want, 3);
    if (expect_rsp !== 16'h1234) begin
      $display("FAIL read response %h want 1234", expect_rsp);
      errors++;
    end
    // Shifting out alone does not start a request.
    n_before = accepts;
    shift_cmd(rd(6'd0), 1'b0, prev);
    idle_cycles(3);
    if (prev !== 16'h1234 || accepts != n_before) begin
      $display("FAIL read-back shift-out %h want 1234, %0d requests", prev, accepts - n_before);
      errors++;
    end

    // go rising with the last command bit uses the full command.
    transact("go with last bit", wr(6'd6, 16'hBEEF), 1'b1, 16'h0000, 3);
    transact("read after go with last bit", rd(6'd6), 1'b1, expect_rsp, 3);
    if (expect_rsp !== 16'hBEEF) begin
      $display("FAIL go with last bit read %h want BEEF", expect_rsp);
      errors++;
    end

    // Random traffic with contention from clients 1 and 2.
    bg_enable = 1'b1;
    stall_count = 0;
    for (int i = 0; i < 60; i++) begin
      cmd = {lfsr[3], lfsr[13:8], lfsr ^ 16'(i * 16'h3C5)};
      transact($sformatf("random %0d", i), cmd, lfsr[5], expect_rsp, 0);
    end
    if (stall_count == 0) begin
      $display("FAIL random: the arbiter never stalled the client");
      errors++;
    end
    bg_enable = 1'b0;
    idle_cycles(2);

    // go held high issues exactly once, even across new shifts while idle.
    want = expect_rsp;
    n_before = accepts;
    shift_cmd(wr(6'd7, 16'h5A5A), 1'b0, prev);
    if (prev !== want) begin
      $display("FAIL held go: shifted-out response %h want %h", prev, want);
      errors++;
    end
    go = 1'b1;
    idle_cycles(1);
    wait_idle("held go", cycles);
    idle_cycles(10);
    shift_cmd(wr(6'd8, 16'hC3C3), 1'b0, prev);
    idle_cycles(10);
    if (accepts != n_before + 1 || last_cmd !== wr(6'd7, 16'h5A5A) || busy !== 1'b0) begin
      $display("FAIL held go reissued: %0d requests, last %h", accepts - n_before, last_cmd);
      errors++;
    end
    sram_check("held go", 6'd7, 16'h5A5A);
    go = 1'b0;
    idle_cycles(1);
    go = 1'b1;
    idle_cycles(1);
    go = 1'b0;
    wait_idle("held go, new edge", cycles);
    if (accepts != n_before + 2 || last_cmd !== wr(6'd8, 16'hC3C3)) begin
      $display("FAIL new go edge after held go: %0d requests, last %h", accepts - n_before,
               last_cmd);
      errors++;
    end
    sram_check("held go, new edge", 6'd8, 16'hC3C3);

    // go edges and shifts while busy are ignored, without and with contention. A second go with no
    // shifts repeats the frozen command.
    for (int pass = 0; pass < 2; pass++) begin
      bg_enable = (pass == 1);
      bg_force = (pass == 1);
      idle_cycles(3);
      cmd = (pass == 0) ? rd(6'd5) : wr(6'd9, 16'h0F0F);
      shift_cmd(cmd, 1'b0, prev);
      // With contention, go is sampled on the edge that grants client 1, so client 2 is next in
      // the round robin and client 3 stalls for at least one cycle.
      while (pass == 1 && req_ready[1] !== 1'b1) idle_cycles(1);
      n_before = accepts;
      go = 1'b1;
      idle_cycles(1);
      held_rsp = {rsp_bit, 15'd0};
      cycles = 0;
      while (busy === 1'b1 && cycles < TIMEOUT) begin
        if (rsp_bit !== held_rsp[15]) begin
          $display("FAIL busy pass %0d: rsp_bit moved while busy", pass);
          errors++;
        end
        // go toggles every busy cycle: the second busy edge samples a rising edge.
        go = ~go;
        shift = 1'b1;
        bit_in = lfsr[0] ^ 1'(cycles);
        idle_cycles(1);
        cycles++;
      end
      shift = 1'b0;
      bit_in = 1'b0;
      if (cycles < 3 || (pass == 1 && cycles < 4)) begin
        $display("FAIL busy pass %0d: busy for only %0d cycles", pass, cycles);
        errors++;
      end
      // Whatever go is now, it was already sampled while busy, so holding it starts nothing.
      idle_cycles(5);
      go = 1'b0;
      idle_cycles(2);
      if (accepts != n_before + 1 || last_cmd !== cmd || busy !== 1'b0) begin
        $display("FAIL busy pass %0d: %0d requests, last %h", pass, accepts - n_before, last_cmd);
        errors++;
      end
      want = expect_rsp;
      // Repeat without shifting.
      go = 1'b1;
      idle_cycles(1);
      go = 1'b0;
      wait_idle("repeat", cycles);
      if (accepts != n_before + 2 || last_cmd !== cmd) begin
        $display("FAIL busy pass %0d: repeat issued %h, cmd_q was not frozen", pass, last_cmd);
        errors++;
      end
      shift_cmd(rd(6'd0), 1'b0, prev);
      // A repeated read returns the same word; a repeated write returns the word it wrote.
      if (prev !== expect_rsp || (pass == 0 && prev !== want) ||
          (pass == 1 && prev !== 16'h0F0F)) begin
        $display("FAIL busy pass %0d: responses %h then %h", pass, want, prev);
        errors++;
      end
    end
    bg_force = 1'b0;
    bg_enable = 1'b0;

    // Reset before a contended write is granted returns to idle, drops the write, and clears cmd_q
    // and rsp_q.
    shift_cmd(wr(6'd10, 16'hFFFF), 1'b0, prev);
    bg_enable = 1'b1;
    bg_force = 1'b1;
    c0_valid = 1'b1;
    c0_addr = 6'd20;
    idle_cycles(1);
    n_before = accepts;
    go = 1'b1;
    idle_cycles(1);
    go = 1'b0;
    if (busy !== 1'b1 || f_req_valid !== 1'b1) begin
      $display("FAIL mid-request reset setup: busy=%b req_valid=%b", busy, f_req_valid);
      errors++;
    end
    rst_n = 1'b0;
    #1;
    if (f_req_valid !== 1'b0) begin
      $display("FAIL req_valid high with reset asserted");
      errors++;
    end
    idle_cycles(1);
    if (busy !== 1'b0 || rsp_bit !== 1'b0 || f_req_valid !== 1'b0 || accepts != n_before) begin
      $display("FAIL outputs after mid-request reset");
      errors++;
    end
    c0_valid = 1'b0;
    bg_force = 1'b0;
    bg_enable = 1'b0;
    rst_n = 1'b1;
    idle_cycles(5);
    if (busy !== 1'b0 || accepts != n_before) begin
      $display("FAIL activity after mid-request reset");
      errors++;
    end
    sram_check("mid-request reset", 6'd10, model[10]);
    // cmd_q is clear: a go without shifts reads address 0, and the response shifts out.
    go = 1'b1;
    idle_cycles(1);
    go = 1'b0;
    wait_idle("after reset", cycles);
    if (accepts != n_before + 1 || last_cmd !== 23'd0) begin
      $display("FAIL after reset: issued %h want a read of address 0", last_cmd);
      errors++;
    end
    transact("after reset", rd(6'd5), 1'b0, model[0], 3);

    if (responses != accepts) begin
      $display("FAIL %0d requests but %0d responses", accepts, responses);
      errors++;
    end
    if (errors == 0) $display("PASS");
    else $fatal(1, "FAIL: %0d errors", errors);
    $finish;
  end
endmodule
