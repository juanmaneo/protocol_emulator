// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Bench for two br_brick bricks chained by the brick link (systemverilog/rtl/protocol_emulator.sv, "Brick link"):
// one 64-bit CPU. Each brick has its own instruction memory, cache hierarchy and eTPU fabric
// (systemverilog/rtl/br_brick.sv). The lo brick holds bits 31:0 (HAS_LO clear, HAS_HI set) and the hi brick holds
// bits 63:32 (HAS_LO set, HAS_HI clear). Both load the same image, so they step in lock-step.
//
// No program is split between the bricks: each brick runs the whole program on its own 32 bits, as
// the link requires ("Every brick runs the same program and PC"). The hardware splits the data. LDI
// and IN write their 8-bit value in the lo brick only, and the hi brick writes zero, so the chain
// holds the zero-extended value. OUT drives each brick's pins from bits 7:0 of its own word, so the
// lo pins show bits 7:0 of the 64-bit register and the hi pins show bits 39:32.
//
// The programs are examples/carry_64.asm and examples/shift_64.asm. The expected values come from
// the arithmetic, not from the examples' comments:
//   carry_64: R2 = 0 - 1 = 2^64 - 1. R1 = 2 + (2^64 - 1) = 2^64 + 1 = 1 (mod 2^64). The carry out of
//             the lo brick enters the hi brick, and the carry out of the hi brick is C = 1. The sum
//             is nonzero, so Z = 0. JZ falls through, JC is taken, and OUT shows 0x33.
//   shift_64: R1 = 1, then 32 SHLs give 2^1 .. 2^32. Bit 31 of the lo brick enters bit 0 of the hi
//             brick, so the value is 2^32 with the hi word equal to 1. Z = 0 because the 64-bit value
//             is nonzero. One SHR gives 2^31: bit 0 of the hi brick enters bit 31 of the lo brick.
//             Z = 0, C = 0, JZ is not taken, and OUT shows 0x11.
//
// Self-check, every cycle while a program runs:
//   - both bricks have the same PC and neither traps;
//   - every register write of the 64-bit chain is the next expected write, in program order;
//   - both bricks' pins hold the expected byte of the last OUT value, and an OUT is expected when
//     the pins change.
// After the run it checks the Z and C flags of both bricks. It prints exactly PASS when every check
// holds, and FAIL lines otherwise.
//
// Inputs change 1 time unit after a rising edge, and the checks sample at that point.
module tb_brick_pair;
  import pe_pkg::*;

  // Cycles a program runs before its final state is checked. Both programs end in a self-loop, so
  // their state holds well before this.
  localparam int SETTLE = 200;
  localparam int MAX_EVENTS = 64;
  // The first failures of a run are printed; the rest only count.
  localparam int MAX_ERRORS_SHOWN = 20;

  logic        clk;
  logic        rst_n;
  logic [7:0]  pins_in;
  logic        imem_we;
  logic [5:0]  imem_addr;
  logic [15:0] imem_data;

  logic [7:0]  lo_pins_out;
  logic [7:0]  hi_pins_out;
  logic [5:0]  lo_pc;
  logic [5:0]  hi_pc;
  logic        lo_trap;
  logic        hi_trap;
  logic [5:0]  lo_trap_pc;
  logic [5:0]  hi_trap_pc;
  logic [15:0] lo_trap_word;
  logic [15:0] hi_trap_word;

  // Brick link. Each wire runs from the brick named first to the brick named second.
  logic link_carry;   // lo.carry_hi_out -> hi.carry_lo_in
  logic link_zero;    // lo.zero_hi_out  -> hi.zero_lo_in
  logic link_shl_f;   // lo.shl_hi_out_f -> hi.shl_lo_in_f
  logic link_shl_q;   // lo.shl_hi_out_q -> hi.shl_lo_in_q
  logic link_shr_f;   // hi.shr_lo_out_f -> lo.shr_hi_in_f
  logic link_shr_q;   // hi.shr_lo_out_q -> lo.shr_hi_in_q
  logic link_flag_c;  // hi.flag_c_lo_out -> lo.flag_c_hi_in
  logic link_flag_z;  // hi.flag_z_lo_out -> lo.flag_z_hi_in

  // Outputs the bench does not use: the links that leave the chain at its ends, the chain's own
  // C and Z (read from the registers instead), and the eFPGA and eTPU pins, which stay idle.
  logic        nc_lo_shr_f;
  logic        nc_lo_shr_q;
  logic        nc_lo_flag_c;
  logic        nc_lo_flag_z;
  logic        nc_hi_carry;
  logic        nc_hi_zero;
  logic        nc_hi_shl_f;
  logic        nc_hi_shl_q;
  logic [3:0][7:0] nc_lo_ext_out;
  logic [3:0][7:0] nc_hi_ext_out;
  logic [3:0]  nc_lo_etpu_busy;
  logic [3:0]  nc_lo_etpu_done;
  logic [3:0]  nc_hi_etpu_busy;
  logic [3:0]  nc_hi_etpu_done;
  logic [15:0] unused_trap_word;
  wire _unused = &{1'b0, nc_lo_shr_f, nc_lo_shr_q, nc_lo_flag_c, nc_lo_flag_z, nc_hi_carry,
                   nc_hi_zero, nc_hi_shl_f, nc_hi_shl_q, nc_lo_ext_out, nc_hi_ext_out,
                   nc_lo_etpu_busy, nc_lo_etpu_done, nc_hi_etpu_busy, nc_hi_etpu_done,
                   lo_trap_pc, hi_trap_pc, lo_trap_word, hi_trap_word, unused_trap_word};

  always #5 clk = ~clk;

  // Bottom brick: bits 31:0. Its carry in, zero in and shift in are tied to the single-CPU values,
  // as the bottom brick of the link requires.
  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  br_brick #(
      .HAS_LO(1'b0),
      .HAS_HI(1'b1)
  ) lo (
      .clk,
      .rst_n,
      .pins_in,
      .pins_out    (lo_pins_out),
      .pc          (lo_pc),
      .imem_we,
      .imem_addr,
      .imem_data,
      .trap        (lo_trap),
      .trap_pc     (lo_trap_pc),
      .trap_word   (lo_trap_word),
      .cascade_advance(1'b1),
      .cascade_ready(unused_cascade_ready_0),
      .cascade_trap_pending(unused_cascade_trap_pending_0),
      .cascade_trap_pc(unused_cascade_trap_pc_0),
      .cascade_trap_word(unused_cascade_trap_word_0),
      .carry_lo_in (1'b0),
      .carry_hi_out(link_carry),
      .zero_lo_in  (1'b1),
      .zero_hi_out (link_zero),
      .shl_lo_in_f (1'b0),
      .shl_lo_in_q (1'b0),
      .shl_hi_out_f(link_shl_f),
      .shl_hi_out_q(link_shl_q),
      .shr_hi_in_f (link_shr_f),
      .shr_hi_in_q (link_shr_q),
      .shr_lo_out_f(nc_lo_shr_f),
      .shr_lo_out_q(nc_lo_shr_q),
      .flag_c_hi_in(link_flag_c),
      .flag_z_hi_in(link_flag_z),
      .flag_c_lo_out(nc_lo_flag_c),
      .flag_z_lo_out(nc_lo_flag_z),
      .ext_in      ('0),
      .ext_out     (nc_lo_ext_out),
      .cfg_shift   ('0),
      .cfg_in      ('0),
      .cfg_update  ('0),
      .etpu_busy   (nc_lo_etpu_busy),
      .etpu_done   (nc_lo_etpu_done)
  );

  // Top brick: bits 63:32. Its shift in from above and its flags from above are tied to zero, as
  // the top brick of the link requires. Its own carry and zero are the chain's C and Z.
  wire unused_cascade_ready_1;
  wire unused_cascade_trap_pending_1;
  wire [5:0] unused_cascade_trap_pc_1;
  wire [15:0] unused_cascade_trap_word_1;
  br_brick #(
      .HAS_LO(1'b1),
      .HAS_HI(1'b0)
  ) hi (
      .clk,
      .rst_n,
      .pins_in,
      .pins_out    (hi_pins_out),
      .pc          (hi_pc),
      .imem_we,
      .imem_addr,
      .imem_data,
      .trap        (hi_trap),
      .trap_pc     (hi_trap_pc),
      .trap_word   (hi_trap_word),
      .cascade_advance(1'b1),
      .cascade_ready(unused_cascade_ready_1),
      .cascade_trap_pending(unused_cascade_trap_pending_1),
      .cascade_trap_pc(unused_cascade_trap_pc_1),
      .cascade_trap_word(unused_cascade_trap_word_1),
      .carry_lo_in (link_carry),
      .carry_hi_out(nc_hi_carry),
      .zero_lo_in  (link_zero),
      .zero_hi_out (nc_hi_zero),
      .shl_lo_in_f (link_shl_f),
      .shl_lo_in_q (link_shl_q),
      .shl_hi_out_f(nc_hi_shl_f),
      .shl_hi_out_q(nc_hi_shl_q),
      .shr_hi_in_f (1'b0),
      .shr_hi_in_q (1'b0),
      .shr_lo_out_f(link_shr_f),
      .shr_lo_out_q(link_shr_q),
      .flag_c_hi_in(1'b0),
      .flag_z_hi_in(1'b0),
      .flag_c_lo_out(link_flag_c),
      .flag_z_lo_out(link_flag_z),
      .ext_in      ('0),
      .ext_out     (nc_hi_ext_out),
      .cfg_shift   ('0),
      .cfg_in      ('0),
      .cfg_update  ('0),
      .etpu_busy   (nc_hi_etpu_busy),
      .etpu_done   (nc_hi_etpu_done)
  );

  // The expected trace of the 64-bit chain, in program order: register writes and OUT values.
  int          write_reg [0:MAX_EVENTS-1];
  logic [63:0] write_val [0:MAX_EVENTS-1];
  logic [63:0] out_val   [0:MAX_EVENTS-1];
  int          n_writes;
  int          n_outs;
  int          writes_seen;
  int          outs_seen;

  // The state of the last sample, and the pins expected after the last OUT.
  logic [63:0] prev_reg [0:NUM_REGS-1];
  logic [7:0]  prev_lo_pins;
  logic [7:0]  prev_hi_pins;
  logic [7:0]  want_lo_pins;
  logic [7:0]  want_hi_pins;

  logic [15:0] prog [0:IMEM_WORDS-1];
  int          at;
  bit          watching;
  int          errors;
  string       program_name;

  // Records a failed check. The run then prints FAIL lines and no PASS line.
  task automatic fail(input string msg);
    if (errors < MAX_ERRORS_SHOWN) $fatal(1, "FAIL %s: %s", program_name, msg);
  endtask

  // Starts a program. Its image is all NOP until the words are emitted.
  task automatic begin_program(input string name);
    program_name = name;
    at = 0;
    n_writes = 0;
    n_outs = 0;
    for (int i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
  endtask

  task automatic emit(input logic [15:0] word);
    if (at < IMEM_WORDS) prog[at] = word;
    else fail("program longer than instruction memory");
    at++;
  endtask

  task automatic expect_write(input int r, input logic [63:0] v);
    if (n_writes < MAX_EVENTS) begin
      write_reg[n_writes] = r;
      write_val[n_writes] = v;
    end else begin
      fail("too many expected writes");
    end
    n_writes++;
  endtask

  task automatic expect_out(input logic [63:0] v);
    if (n_outs < MAX_EVENTS) out_val[n_outs] = v;
    else fail("too many expected OUT values");
    n_outs++;
  endtask

  // Holds reset while the image is written into the instruction memory of both bricks, one word
  // per cycle, then releases reset. The bricks share the write port, so each one gets every word.
  task automatic reset_and_load();
    watching = 1'b0;
    writes_seen = 0;
    outs_seen = 0;
    for (int r = 0; r < NUM_REGS; r++) prev_reg[r] = '0;
    prev_lo_pins = '0;
    prev_hi_pins = '0;
    want_lo_pins = '0;
    want_hi_pins = '0;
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

  // Records one register write of the chain, compared with the next expected write.
  task automatic record_write(input int r, input logic [63:0] v);
    if (writes_seen >= n_writes) begin
      fail($sformatf("unexpected write R%0d = %h", r, v));
    end else if (write_reg[writes_seen] != r || write_val[writes_seen] != v) begin
      fail($sformatf("write %0d is R%0d = %h, want R%0d = %h", writes_seen, r, v,
                     write_reg[writes_seen], write_val[writes_seen]));
    end
    writes_seen++;
  endtask

  // A register write changes the 64-bit value {top brick, bottom brick} of its register.
  task automatic sample_regs();
    logic [63:0] cur;
    for (int r = 0; r < NUM_REGS; r++) begin
      cur = {hi.cpu.u_core.regs[r], lo.cpu.u_core.regs[r]};
      if (cur !== prev_reg[r]) begin
        prev_reg[r] = cur;
        record_write(r, cur);
      end
    end
  endtask

  // A change of either brick's pins is an OUT. Both bricks' pins must then hold the expected byte
  // of the OUT value, and they must hold it until the next change.
  task automatic sample_pins();
    if (lo_pins_out !== prev_lo_pins || hi_pins_out !== prev_hi_pins) begin
      prev_lo_pins = lo_pins_out;
      prev_hi_pins = hi_pins_out;
      if (outs_seen >= n_outs) begin
        fail($sformatf("unexpected OUT, pins lo %h hi %h", lo_pins_out, hi_pins_out));
      end else begin
        want_lo_pins = out_val[outs_seen][7:0];
        want_hi_pins = out_val[outs_seen][39:32];
      end
      outs_seen++;
    end
    if (lo_pins_out !== want_lo_pins || hi_pins_out !== want_hi_pins) begin
      fail($sformatf("pins lo %h hi %h, want lo %h hi %h", lo_pins_out, hi_pins_out,
                     want_lo_pins, want_hi_pins));
    end
  endtask

  // Sampled every cycle after the rising edge, while a program runs.
  always @(posedge clk) begin
    #1;
    if (watching) begin
      if (lo_pc !== hi_pc || lo_trap !== hi_trap) fail("the bricks are out of step");
      sample_regs();
      sample_pins();
    end
  end

  // Runs the loaded program for SETTLE cycles, then checks the counts, the traps and the flags.
  task automatic run_program(input logic want_z, input logic want_c);
    reset_and_load();
    watching = 1'b1;
    repeat (SETTLE) @(posedge clk);
    #1;
    watching = 1'b0;
    if (writes_seen != n_writes)
      fail($sformatf("%0d register writes, want %0d", writes_seen, n_writes));
    if (outs_seen != n_outs) fail($sformatf("%0d OUT changes, want %0d", outs_seen, n_outs));
    if (lo_trap || hi_trap) fail($sformatf("trapped: lo %b hi %b", lo_trap, hi_trap));
    if (lo.cpu.u_core.zf !== want_z || lo.cpu.u_core.cf !== want_c)
      fail($sformatf("bottom brick Z=%b C=%b, want Z=%b C=%b", lo.cpu.u_core.zf,
                     lo.cpu.u_core.cf, want_z, want_c));
    if (hi.cpu.u_core.zf !== want_z || hi.cpu.u_core.cf !== want_c)
      fail($sformatf("top brick Z=%b C=%b, want Z=%b C=%b", hi.cpu.u_core.zf, hi.cpu.u_core.cf,
                     want_z, want_c));
  endtask

  initial begin : main
    clk = 1'b0;
    rst_n = 1'b0;
    pins_in = 8'h00;
    imem_we = 1'b0;
    imem_addr = 6'd0;
    imem_data = 16'h0000;
    errors = 0;
    watching = 1'b0;
    program_name = "";

    // examples/carry_64.asm, from examples/carry_64.hex.
    begin_program("carry_64");
    emit(16'hC401);  // ldi r2, 0x01
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'hC202);  // ldi r1, 0x02
    emit(16'h0291);  // add ab, ram, r2, r1
    emit(16'h820C);  // jz 12
    emit(16'h8609);  // jc 9
    emit(16'hC611);  // ldi r3, 0x11
    emit(16'h9600);  // out r3
    emit(16'h800E);  // jmp 14
    emit(16'hC633);  // ldi r3, 0x33
    emit(16'h9600);  // out r3
    emit(16'h800E);  // jmp 14
    emit(16'hC622);  // ldi r3, 0x22
    emit(16'h9600);  // out r3
    emit(16'h800E);  // jmp 14
    // R2 = 1, then 0 - 1 = 2^64 - 1. R1 = 2, then 2 + (2^64 - 1) = 1 (mod 2^64).
    expect_write(2, 64'h1);
    expect_write(2, 64'hFFFF_FFFF_FFFF_FFFF);
    expect_write(1, 64'h2);
    expect_write(1, 64'h1);
    // Z = 0 and C = 1, so the JZ at 4 falls through and the JC at 5 jumps to 9. The LDI at 6 is
    // squashed by the taken jump, so R3 is written once, with 0x33, and OUT shows 0x33.
    expect_write(3, 64'h33);
    expect_out(64'h33);
    run_program(1'b0, 1'b1);

    // examples/shift_64.asm, from examples/shift_64.hex.
    begin_program("shift_64");
    emit(16'hC201);  // ldi r1, 0x01
    for (int k = 0; k < 32; k++) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h0248);  // add ab, nop, r1, r0
    emit(16'h8229);  // jz 41
    emit(16'h08C9);  // add za, shr, r1, r1
    emit(16'h0248);  // add ab, nop, r1, r0
    emit(16'h8229);  // jz 41
    emit(16'hC611);  // ldi r3, 0x11
    emit(16'h9600);  // out r3
    emit(16'h802B);  // jmp 43
    emit(16'hC622);  // ldi r3, 0x22
    emit(16'h9600);  // out r3
    emit(16'h802B);  // jmp 43
    // R1 = 2^k for k = 0 .. 32, one value per instruction that writes it. Then SHR gives 2^31.
    for (int k = 0; k <= 32; k++) expect_write(1, 64'd1 << k);
    expect_write(1, 64'h8000_0000);
    // Z = 0 after both tests, so neither JZ is taken, and R3 is written once, with 0x11.
    expect_write(3, 64'h11);
    expect_out(64'h11);
    run_program(1'b0, 1'b0);

    if (errors == 0) begin
      $display("PASS");
    end else begin
      $fatal(1, "FAIL: %0d check(s) failed", errors);
    end
    $finish;
  end
endmodule
