// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// A word-bank co-simulation, not a full instruction-memory or brick test.
// Compare asynchronous reads before an edge, after a write, and on an address change without an edge.
module tb_spade_imem #(
    parameter int WORDS = 8,
    parameter int ADDR_WIDTH = $clog2(WORDS)
);
  logic clk = 1'b0;
  logic write_enable = 1'b0;
  logic [ADDR_WIDTH-1:0] write_address = '0;
  logic [15:0] write_data = '0;
  logic [ADDR_WIDTH-1:0] read_address = '0;
  wire [15:0] sv_read_data;
  wire [15:0] spade_read_data;

  sv_pe_instruction_memory_bank #(.WORDS(WORDS)) reference (
      .clk(clk), .write_enable(write_enable), .write_address(write_address),
      .write_data(write_data), .read_address(read_address), .read_data(sv_read_data)
  );
  pe_instruction_memory_bank dut (
      .clk_i(clk), .write_enable_i(write_enable), .write_address_i(write_address),
      .write_data_i(write_data), .read_address_i(read_address), .output__(spade_read_data)
  );

  always #5 clk = ~clk;

  integer seed = 1;
  integer rng;
  integer cycles = 10000;
  integer plusarg_found;
  integer i;
  integer checks = 0;
  integer writes = 0;
  integer holds = 0;
  logic random_write;
  logic [ADDR_WIDTH-1:0] random_address;
  logic [ADDR_WIDTH-1:0] random_read;
  logic [15:0] random_data;

  function automatic logic [15:0] pattern(input integer address);
    pattern = 16'(address * 257 + 19);
  endfunction

  task automatic compare(input string phase);
    checks = checks + 1;
    if (sv_read_data !== spade_read_data)
      $fatal(1, "imem mismatch %s seed=%0d check=%0d we=%b wa=%0d ra=%0d data=%h RTL=%h Spade=%h",
             phase, seed, checks, write_enable, write_address, read_address, write_data,
             sv_read_data, spade_read_data);
  endtask

  task automatic expect_value(input logic [15:0] expected);
    if (sv_read_data !== expected || spade_read_data !== expected)
      $fatal(1, "imem expected=%h RTL=%h Spade=%h seed=%0d check=%0d",
             expected, sv_read_data, spade_read_data, seed, checks);
  endtask

  task automatic select_word(input logic [ADDR_WIDTH-1:0] address);
    read_address = address;
    #1;
    compare("read address changed");
  endtask

  task automatic access_word(
      input logic enable, input logic [ADDR_WIDTH-1:0] address,
      input logic [15:0] data, input logic [ADDR_WIDTH-1:0] read_at
  );
    @(negedge clk);
    write_enable = enable;
    write_address = address;
    write_data = data;
    select_word(read_at);
    @(posedge clk);
    #1;
    compare("after edge");
    if (enable) begin
      writes = writes + 1;
      if (read_at == address) expect_value(data);
    end else holds = holds + 1;
    // There is no rising edge between these two reads, including the one-word-address-bit case.
    select_word(read_at ^ ADDR_WIDTH'(1));
  endtask

  initial begin
    plusarg_found = $value$plusargs("seed=%d", seed);
    plusarg_found = $value$plusargs("cycles=%d", cycles);
    if (WORDS < 2 || (WORDS & (WORDS - 1)) != 0 || cycles < 1)
      $fatal(1, "invalid imem bench dimensions or cycle count");
    rng = seed;
    #1;
    compare("initial read");
    expect_value('x);
    access_word(0, '0, '1, '0);
    for (i = 0; i < WORDS; i = i + 1) begin
      select_word(ADDR_WIDTH'(i));
      expect_value('x);
    end
    for (i = 0; i < WORDS; i = i + 1)
      access_word(1, ADDR_WIDTH'(i), pattern(i), ADDR_WIDTH'(i));
    for (i = 0; i < WORDS; i = i + 1) begin
      access_word(0, ADDR_WIDTH'(i), ~pattern(i), ADDR_WIDTH'(i));
      select_word(ADDR_WIDTH'(i));
      expect_value(pattern(i));
    end
    access_word(1, ADDR_WIDTH'(WORDS - 1), 'x, ADDR_WIDTH'(WORDS - 1));
    access_word(0, ADDR_WIDTH'(WORDS - 1), '0, ADDR_WIDTH'(WORDS - 1));
    select_word(ADDR_WIDTH'(WORDS - 1));
    expect_value('x);
    access_word(1, ADDR_WIDTH'(WORDS - 1), pattern(WORDS - 1), ADDR_WIDTH'(WORDS - 1));

    for (i = 0; i < cycles; i = i + 1) begin
      random_write = ($random(rng) & 1) != 0;
      random_address = ADDR_WIDTH'($random(rng));
      random_data = 16'($random(rng));
      if (i % 2 == 0) random_read = random_address;
      else random_read = ADDR_WIDTH'($random(rng));
      access_word(random_write, random_address, random_data, random_read);
    end

    if (writes == 0 || holds == 0) $fatal(1, "missing imem access coverage");
    $display("imem checks=%0d writes=%0d holds=%0d random_cycles=%0d", checks, writes, holds, cycles);
    $display("PASS: Spade imem WORDS=%0d seed=%0d", WORDS, seed);
    $finish;
  end
endmodule
