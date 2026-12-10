// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Generic co-simulation of a freshly transpiled SRAM against the parameterized RTL.
// Controls/addresses are known bits; stored data includes X. No reset or initialization is added.
module tb_spade_sram #(
    parameter int WORDS = 64,
    parameter int WIDTH = 16,
    parameter int ADDR_WIDTH = $clog2(WORDS)
);
  logic clk = 1'b0;
  logic ce = 1'b0;
  logic we = 1'b0;
  logic [ADDR_WIDTH-1:0] addr = '0;
  logic [WIDTH-1:0] wdata = '0;
  wire [WIDTH-1:0] sv_rdata;
  wire [WIDTH-1:0] spade_rdata;

  sv_br_sram #(.WORDS(WORDS), .WIDTH(WIDTH)) reference (
      .clk(clk), .ce(ce), .we(we), .addr(addr), .wdata(wdata), .rdata(sv_rdata)
  );
  br_sram dut (
      .clk_i(clk), .ce_i(ce), .we_i(we), .addr_i(addr), .wdata_i(wdata),
      .output__(spade_rdata)
  );

  always #5 clk = ~clk;

  integer seed = 1;
  integer rng;
  integer cycles = 20000;
  integer plusarg_found;
  integer i;
  integer checks = 0;
  integer writes = 0;
  integer reads = 0;
  integer idles = 0;

  function automatic logic [WIDTH-1:0] pattern(input integer address);
    pattern = WIDTH'(address * 17 + 5);
  endfunction

  task automatic compare(input string phase);
    checks = checks + 1;
    if (sv_rdata !== spade_rdata)
      $fatal(1, "SRAM mismatch %s seed=%0d check=%0d ce=%b we=%b addr=%0d data=%h RTL=%h Spade=%h",
             phase, seed, checks, ce, we, addr, wdata, sv_rdata, spade_rdata);
  endtask

  task automatic expect_value(input logic [WIDTH-1:0] expected);
    if (sv_rdata !== expected || spade_rdata !== expected)
      $fatal(1, "SRAM expected=%h RTL=%h Spade=%h seed=%0d check=%0d",
             expected, sv_rdata, spade_rdata, seed, checks);
  endtask

  task automatic access_word(
      input logic access_ce, input logic access_we,
      input logic [ADDR_WIDTH-1:0] address, input logic [WIDTH-1:0] data
  );
    logic [WIDTH-1:0] previous;
    @(negedge clk);
    previous = sv_rdata;
    ce = access_ce;
    we = access_we;
    addr = address;
    wdata = data;
    #1;
    compare("before edge");
    expect_value(previous);  // rdata must not become an asynchronous read port.
    @(posedge clk);
    #1;
    compare("after edge");
    if (!ce) begin
      idles = idles + 1;
      expect_value(previous);
    end else if (we) begin
      writes = writes + 1;
      expect_value(data);  // Same-cycle write-through, not the previous word.
    end else reads = reads + 1;
  endtask

  initial begin
    plusarg_found = $value$plusargs("seed=%d", seed);
    plusarg_found = $value$plusargs("cycles=%d", cycles);
    if (WORDS < 2 || (WORDS & (WORDS - 1)) != 0 || WIDTH < 1 || WIDTH > 60 || cycles < 1)
      $fatal(1, "invalid SRAM bench dimensions or cycle count");
    rng = seed;
    #1;
    compare("initial output");
    expect_value('x);
    access_word(0, 1, '0, '1);
    expect_value('x);
    for (i = 0; i < WORDS; i = i + 1) begin
      access_word(1, 0, ADDR_WIDTH'(i), '0);
      expect_value('x);  // Includes address 0: the disabled write must not initialize it.
    end
    for (i = 0; i < WORDS; i = i + 1)
      access_word(1, 1, ADDR_WIDTH'(i), pattern(i));
    for (i = 0; i < WORDS; i = i + 1) begin
      access_word(0, 1, ADDR_WIDTH'(i), ~pattern(i));
      access_word(1, 0, ADDR_WIDTH'(i), '0);
      expect_value(pattern(i));
    end
    access_word(1, 1, ADDR_WIDTH'(WORDS - 1), 'x);
    access_word(0, 1, ADDR_WIDTH'(WORDS - 1), '0);
    expect_value('x);
    access_word(1, 0, ADDR_WIDTH'(WORDS - 1), '0);
    expect_value('x);
    access_word(1, 1, ADDR_WIDTH'(WORDS - 1), pattern(WORDS - 1));

    for (i = 0; i < cycles; i = i + 1)
      access_word(($random(rng) & 3) != 0, ($random(rng) & 1) != 0,
                  ADDR_WIDTH'($random(rng)), WIDTH'($random(rng)));

    if (writes == 0 || reads == 0 || idles == 0) $fatal(1, "missing SRAM access coverage");
    $display("SRAM checks=%0d writes=%0d reads=%0d idles=%0d random_cycles=%0d",
             checks, writes, reads, idles, cycles);
    $display("PASS: Spade SRAM WORDS=%0d WIDTH=%0d seed=%0d", WORDS, WIDTH, seed);
    $finish;
  end
endmodule
