// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for the 32-bit CPU memory port: pe_cpu32 on pe_cache_hier and four real
// br_bridge instances (eFPGA unconfigured and idle), simulated with the PDK behavioural macro model
// (-DFUNCTIONAL). Clients 1 and 2 of every bridge are idle. Inputs change 1 time unit after a rising
// edge, and the checks sample at that point. Prints exactly PASS on success.
//
// Each program runs from reset. The memory contents are unspecified at power-up, so every program
// writes before it reads. Every program checks its registers, pins and trap state, the number of
// requests the cache accepted, and its event lines. Events are printed one per line in program
// order, and the bench checks them against the expected lines:
//   out XX            OUT wrote pins_out (XX is the pin byte)
//   ld AA VVVVVVVV    LD completed: address, and the 32-bit word the memory returned
//   st AA VVVVVVVV    ST completed: address, and the 32-bit zero-extended Rn that was written
//   trap PP WWWW      an illegal word trapped: pc, then the word
// Once an LD or ST has stalled for three cycles, pc, pins_out and the registers must not change
// (see the stall monitor).
module tb_pe_mem;
  import pe_pkg::*;

  // Cycles a program runs before its state is checked. Each memory access takes some tens of
  // cycles through the cache hierarchy and the bridges.
  localparam int SETTLE = 400;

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
  logic        mem_req_ready;
  logic        mem_rsp_valid;
  logic [31:0] mem_rsp_data;

  logic [3:0]       br_req_valid;
  logic [3:0]       br_req_write;
  logic [3:0][5:0]  br_req_addr;
  logic [3:0][15:0] br_req_wdata;
  logic [3:0][2:0]  bridge_ready;
  logic [3:0][3:0]  bridge_rsp_valid;
  logic [3:0]       br_req_ready;
  logic [3:0]       br_rsp_valid;
  logic [3:0][15:0] br_rsp_data;
  logic [3:0]       snoop_valid;
  logic [3:0][5:0]  snoop_addr;
  logic [3:0][1:0]  snoop_client;

  always #5 clk = ~clk;

  // Stand-alone CPU: no brick below or above, so the link takes its single-CPU values.
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q;
  logic flag_c_lo_out, flag_z_lo_out;
  wire  _unused_link = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f,
                         shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  pe_cpu32 cpu (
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

  pe_cache_hier cache (
      .clk,
      .rst_n,
      .req_valid (mem_req_valid),
      .req_write (mem_req_write),
      .req_addr  (mem_req_addr),
      .req_wdata (mem_req_wdata),
      .req_ready (mem_req_ready),
      .rsp_valid (mem_rsp_valid),
      .rsp_data  (mem_rsp_data),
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
        .req_valid   ({2'b00, br_req_valid[b]}),
        .req_write   ({2'b00, br_req_write[b]}),
        .req_addr    ({6'd0, 6'd0, br_req_addr[b]}),
        .req_wdata   ({32'd0, br_req_wdata[b]}),
        .req_ready   (bridge_ready[b]),
        .rsp_valid   (bridge_rsp_valid[b]),
        .rsp_data    (br_rsp_data[b]),
        .snoop_valid (snoop_valid[b]),
        .snoop_addr  (snoop_addr[b]),
        .snoop_client(snoop_client[b])
    );

    assign br_req_ready[b] = bridge_ready[b][0];
    assign br_rsp_valid[b] = bridge_rsp_valid[b][0];
  end

  // One uppercase hex digit as an ASCII byte. iverilog's %X prints lower case, and the events must
  // match the other traces byte for byte.
  function automatic logic [7:0] hex_digit(input logic [3:0] n);
    hex_digit = (n < 4'd10) ? (8'h30 + {4'b0, n}) : (8'h37 + {4'b0, n});
  endfunction

  // The low `digits` hex digits of v, most significant first.
  function automatic string hex(input logic [31:0] v, input int digits);
    hex = "";
    for (int i = digits - 1; i >= 0; i--) hex = $sformatf("%s%c", hex, hex_digit(v[4*i +: 4]));
  endfunction

  logic [15:0] prog [0:IMEM_WORDS-1];
  int          at = 0;
  int          errors = 0;
  string       program_name = "";
  string       ev_log[$];
  // Requests accepted by the cache, and cycles the CPU stalled, in the current program.
  int          accepts = 0;
  int          stall_cycles = 0;
  int          hold_checks = 0;

  task automatic fail(input string msg);
    $fatal(1, "FAIL %s: %s", program_name, msg);
  endtask

  task automatic event_line(input string line);
    $display("%s", line);
    ev_log.push_back(line);
  endtask

  // Accepted request, recorded for the event line of its completion.
  logic [6:0]  acc_addr;
  logic [31:0] acc_wdata;

  // Event monitor, sampled just before each edge. OUT is older than an LD or ST in MEM-EX order,
  // so its line comes first.
  always @(posedge clk) begin
    if (rst_n && !trap) begin
      if (cpu.u_core.exmem_out_v) event_line($sformatf("out %s", hex(32'(cpu.u_core.exmem_out), 2)));
      if (mem_req_valid && mem_req_ready) begin
        accepts++;
        acc_addr  <= mem_req_addr;
        acc_wdata <= mem_req_wdata;
      end
      if (cpu.u_core.mem_done) begin
        if (cpu.u_core.mem_st)
          event_line($sformatf("st %s %s", hex(32'(acc_addr), 2), hex(acc_wdata, 8)));
        else event_line($sformatf("ld %s %s", hex(32'(acc_addr), 2), hex(mem_rsp_data, 8)));
      end
      if (cpu.u_core.idex_v && cpu.u_core.illegal)
        event_line($sformatf("trap %s %s", hex(32'(cpu.u_core.idex_pc), 2),
                             hex(32'(cpu.u_core.idex_word), 4)));
    end
  end

  // Stall monitor. A stalled op must not change pc, pins_out or the registers. An instruction that
  // was in MEM when the stall began still completes, as it does for WAIT: its OUT writes pins_out
  // at the first stalled edge, and its register write lands one cycle later. So a transition is
  // checked only once the stall has lasted three cycles. stall_hist holds the stall flag of the
  // three previous cycles, newest in bit 0.
  logic [2:0]                 stall_hist = 3'b000;
  logic [5:0]                 hold_pc;
  logic [7:0]                 hold_pins;
  logic [NUM_REGS-1:0][31:0]  hold_regs;

  always @(posedge clk) begin
    if (rst_n && !trap) begin
      if (&stall_hist) begin
        if (pc !== hold_pc || pins_out !== hold_pins || cpu.u_core.regs !== hold_regs)
          fail("state changed while the memory op was stalled");
        hold_checks++;
      end
      if (cpu.u_core.stall) stall_cycles++;
      stall_hist <= {stall_hist[1:0], cpu.u_core.stall};
      hold_pc    <= pc;
      hold_pins  <= pins_out;
      hold_regs  <= cpu.u_core.regs;
    end else begin
      stall_hist <= 3'b000;
    end
  end

  // Starts a program. Its image is all NOP until the words are emitted.
  task automatic begin_program(input string name);
    program_name = name;
    at = 0;
    accepts = 0;
    stall_cycles = 0;
    hold_checks = 0;
    ev_log.delete();
    for (int i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
  endtask

  task automatic emit(input logic [15:0] word);
    if (at < IMEM_WORDS) prog[at] = word;
    else fail("program longer than instruction memory");
    at++;
  endtask

  // Ends a program with a self-loop, so its final state holds.
  task automatic halt();
    emit(16'h8000 | 16'(at));
  endtask

  // Holds reset while the image is written into instruction memory, one word per cycle, then
  // releases reset.
  task automatic reset_and_load();
    rst_n = 1'b0;
    for (int i = 0; i < IMEM_WORDS; i++) begin
      @(posedge clk);
      #1;
      imem_we   = 1'b1;
      imem_addr = 6'(i);
      imem_data = prog[i];
    end
    @(posedge clk);
    #1;
    imem_we = 1'b0;
    rst_n   = 1'b1;
  endtask

  task automatic run_program();
    reset_and_load();
    repeat (SETTLE) @(posedge clk);
    #1;
  endtask

  task automatic expect_reg(input int index, input logic [31:0] want);
    if (cpu.u_core.regs[index] !== want)
      fail($sformatf("R%0d is %h, want %h", index, cpu.u_core.regs[index], want));
  endtask

  task automatic expect_flags(input logic want_z, input logic want_c);
    if (cpu.u_core.zf !== want_z || cpu.u_core.cf !== want_c)
      fail($sformatf("Z=%b C=%b, want Z=%b C=%b", cpu.u_core.zf, cpu.u_core.cf, want_z, want_c));
  endtask

  task automatic expect_pins(input logic [7:0] want);
    if (pins_out !== want) fail($sformatf("pins_out is %h, want %h", pins_out, want));
  endtask

  task automatic expect_trap(input logic [5:0] want_pc, input logic [15:0] want_word);
    if (!trap) fail("no trap");
    else if (trap_pc !== want_pc || trap_word !== want_word)
      fail($sformatf("trap at pc %h word %h, want pc %h word %h", trap_pc, trap_word, want_pc,
                     want_word));
  endtask

  task automatic expect_accepts(input int want);
    if (accepts != want) fail($sformatf("%0d requests accepted, want %0d", accepts, want));
  endtask

  task automatic expect_event(input int index, input string want);
    if (index >= ev_log.size()) fail($sformatf("event %0d missing, want '%s'", index, want));
    else if (ev_log[index] != want)
      fail($sformatf("event %0d is '%s', want '%s'", index, ev_log[index], want));
  endtask

  task automatic expect_event_count(input int want);
    if (ev_log.size() != want) fail($sformatf("%0d events, want %0d", ev_log.size(), want));
  endtask

  task automatic self_check();
    // Stores to two bridges (0x10 on bridge 0, 0x20 on bridge 1), a load back, an ALU op on the
    // loaded value, OUT, a load followed at once by a dependent ALU op, and a store of a loaded
    // value. R3 = 0xA5 + 0xA5. The flags are not changed by memory ops, so the last ALU op sets them.
    begin_program("round_trip");
    emit(16'hC2A5);  // ldi r1, 0xA5
    emit(16'hC43C);  // ldi r2, 0x3C
    emit(16'hF910);  // st [0x10], r1
    emit(16'hFA20);  // st [0x20], r2
    emit(16'hF310);  // ld r3, [0x10]
    emit(16'h029B);  // add ab, ram, r3, r3
    emit(16'h9600);  // out r3
    emit(16'hF420);  // ld r4, [0x20]
    emit(16'hFC60);  // st [0x60], r4 (bridge 3)
    halt();
    run_program();
    expect_reg(1, 32'h0000_00A5);
    expect_reg(2, 32'h0000_003C);
    expect_reg(3, 32'h0000_014A);
    expect_reg(4, 32'h0000_003C);
    expect_flags(0, 0);
    expect_pins(8'h4A);
    expect_accepts(5);
    if (cpu.u_core.mem_inflight) fail("a request is still in flight");
    if (stall_cycles < 3) fail($sformatf("%0d stalled cycles, want at least 3", stall_cycles));
    if (hold_checks < 3) fail($sformatf("%0d held cycles checked, want at least 3", hold_checks));
    expect_event_count(6);
    expect_event(0, "st 10 000000A5");
    expect_event(1, "st 20 0000003C");
    expect_event(2, "ld 10 000000A5");
    expect_event(3, "out 4A");
    expect_event(4, "ld 20 0000003C");
    expect_event(5, "st 60 0000003C");

    // Bit 7 set in a memory word is illegal. The word is LD r3, [0x10] with bit 7 set.
    begin_program("trap_bit7");
    emit(16'hC201);  // ldi r1, 1
    emit(16'hF390);  // bit 7 set: illegal
    halt();
    run_program();
    expect_trap(6'd1, 16'hF390);
    expect_accepts(0);
    expect_event_count(1);
    expect_event(0, "trap 01 F390");

    // ST with bit 7 set: illegal before it reaches the cache.
    begin_program("trap_st_bit7");
    emit(16'hF990);  // st [0x10] with bit 7 set: illegal
    halt();
    run_program();
    expect_trap(6'd0, 16'hF990);
    expect_accepts(0);
    expect_event_count(1);
    expect_event(0, "trap 00 F990");

    if (errors == 0) $display("PASS");
    else $fatal(1, "FAIL: %0d errors", errors);
  endtask

  initial begin : main
    self_check();
    $finish(0);
  end
endmodule
