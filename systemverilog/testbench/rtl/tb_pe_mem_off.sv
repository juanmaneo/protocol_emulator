// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The core with MEM_EN = 0, the configuration of the 8-bit Tiny Tapeout core: LD and ST are illegal
// words, so each traps like any other illegal word, and the memory port stays idle. The memory side
// is tied off: the request is always ready and no response ever comes. Prints the trap event in the
// format of tb_pe_mem, and prints exactly PASS on success.
module tb_pe_mem_off;
  import pe_pkg::*;

  // Cycles a program runs after reset. A trap stops the core within a few cycles.
  localparam int SETTLE = 12;

  logic        clk = 1'b0;
  logic        rst_n = 1'b0;
  logic [7:0]  pins_in = 8'h00;
  logic [7:0]  pins_out;
  logic [5:0]  pc;
  logic        imem_we = 1'b0;
  logic [5:0]  imem_addr = 6'd0;
  logic [15:0] imem_data = 16'h0000;
  logic        trap;
  logic [5:0]  trap_pc;
  logic [15:0] trap_word;

  logic        mem_req_valid;
  logic        mem_req_write;
  logic [6:0]  mem_req_addr;
  logic [31:0] mem_req_wdata;
  logic        mem_req_ready = 1'b1;
  logic        mem_rsp_valid = 1'b0;
  logic [31:0] mem_rsp_data = 32'h0000_0000;

  // Stand-alone core: no brick below or above, so the link takes its single-core values.
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q;
  logic flag_c_lo_out, flag_z_lo_out;
  wire  _unused_link = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f,
                         shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  protocol_emulator #(
      .MEM_EN(1'b0)
  ) dut (
      .clk,
      .rst_n,
      .pins_in,
      .pins_out,
      .pc,
      .imem_we,
      .imem_addr,
      .imem_data,
      .trap,
      .trap_pc,
      .trap_word,
      .cascade_advance(1'b1),
      .cascade_ready(unused_cascade_ready_0),
      .cascade_trap_pending(unused_cascade_trap_pending_0),
      .cascade_trap_pc(unused_cascade_trap_pc_0),
      .cascade_trap_word(unused_cascade_trap_word_0),
      .mem_req_valid,
      .mem_req_write,
      .mem_req_addr,
      .mem_req_wdata,
      .mem_req_ready,
      .mem_rsp_valid,
      .mem_rsp_data,
      .carry_lo_in (1'b0),
      .carry_hi_out,
      .zero_lo_in  (1'b1),
      .zero_hi_out,
      .shl_lo_in_f (1'b0),
      .shl_lo_in_q (1'b0),
      .shl_hi_out_f,
      .shl_hi_out_q,
      .shr_hi_in_f (1'b0),
      .shr_hi_in_q (1'b0),
      .shr_lo_out_f,
      .shr_lo_out_q,
      .flag_c_hi_in(1'b0),
      .flag_z_hi_in(1'b0),
      .flag_c_lo_out,
      .flag_z_lo_out
  );

  always #5 clk = ~clk;

  // One uppercase hex digit as an ASCII byte, and the low `digits` digits of v.
  function automatic logic [7:0] hex_digit(input logic [3:0] n);
    hex_digit = (n < 4'd10) ? (8'h30 + {4'b0, n}) : (8'h37 + {4'b0, n});
  endfunction

  function automatic string hex(input logic [31:0] v, input int digits);
    hex = "";
    for (int i = digits - 1; i >= 0; i--) hex = $sformatf("%s%c", hex, hex_digit(v[4*i +: 4]));
  endfunction

  int    errors = 0;
  int    idle_checks = 0;
  string program_name = "";
  string events[$];
  logic  trap_printed = 1'b0;

  task automatic fail(input string msg);
    $fatal(1, "FAIL %s: %s", program_name, msg);
  endtask

  // The trap event is printed on the first edge that shows the trap.
  always @(posedge clk) begin
    if (!rst_n) trap_printed <= 1'b0;
    else if (trap && !trap_printed) begin
      $display("trap %s %s", hex(32'(trap_pc), 2), hex(32'(trap_word), 4));
      events.push_back($sformatf("trap %s %s", hex(32'(trap_pc), 2), hex(32'(trap_word), 4)));
      trap_printed <= 1'b1;
    end
  end

  // With the memory side disabled, the request outputs are idle in every cycle after reset.
  always @(posedge clk) begin
    if (rst_n) begin
      idle_checks++;
      if (mem_req_valid !== 1'b0 || mem_req_write !== 1'b0 || mem_req_addr !== 7'd0 ||
          mem_req_wdata !== 32'd0)
        fail("memory request is not idle with MEM_EN = 0");
    end
  end

  // Runs a program of two words (the rest of the image is NOP) from reset. Its one event must be
  // the trap of the second word at pc 1.
  task automatic run_program(input string name, input logic [15:0] first, input logic [15:0] second,
                             input string want);
    program_name = name;
    events.delete();
    rst_n = 1'b0;
    for (int i = 0; i < IMEM_WORDS; i++) begin
      @(posedge clk);
      #1;
      imem_we   = 1'b1;
      imem_addr = 6'(i);
      imem_data = (i == 0) ? first : (i == 1) ? second : NOP_WORD;
    end
    @(posedge clk);
    #1;
    imem_we = 1'b0;
    rst_n   = 1'b1;
    repeat (SETTLE) @(posedge clk);
    #1;
    if (!trap) fail("no trap");
    if (events.size() != 1) fail($sformatf("%0d events, want 1", events.size()));
    else if (events[0] != want) fail($sformatf("event is '%s', want '%s'", events[0], want));
  endtask

  initial begin : main
    // LDI r1, 5; then LD r2, [0x00] (sub-opcode 7, bit 11 clear).
    run_program("ld_off", 16'hC205, 16'hF200, "trap 01 F200");
    // LDI r1, 5; then ST [0x10], r1 (sub-opcode 7, bit 11 set).
    run_program("st_off", 16'hC205, 16'hF910, "trap 01 F910");
    if (idle_checks == 0) begin
      $fatal(1, "FAIL: memory port never checked");
    end
    if (errors == 0) $display("PASS");
    else $fatal(1, "FAIL: %0d errors", errors);
    $finish(0);
  end
endmodule
