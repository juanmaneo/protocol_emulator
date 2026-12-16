// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Bench for pe_cpu32, the 32-bit CPU: protocol_emulator at eight slices, with one shared fetch
// block and four 8-bit tiny-CPU datapaths. It has two modes.
//
// Self-check (no +HEX): runs nineteen programs, each written out as its instruction words, with
// the assembly in the comments. They cover carries and shifts across the byte links at bits 7/8,
// 15/16 and 23/24, the zero flag over all 32 bits, the upper bytes of IN and LDI, and OUT on bits
// 7:0. Once each program settles the bench checks the registers, Q, the flags and the pins, and it
// prints exactly PASS when every check holds.
//
// Trace (+HEX=<program>): prints `<cycle> <pc> <pins_out>` for each cycle, in the Rust CLI format,
// so the output compares with `protocol_emulator --slices 8`. On an illegal instruction it prints
// the Rust CLI diagnostic to stderr and stops, with no trace line for the trap cycle.
//
// Plusargs: +HEX=<program> (one word per line, comments removed)
//           +CYCLES=<n>    (default 200)
//           +PINS=<hex>    (constant pins_in, default 00)
//
// The ports are 8 bits wide, so the self-check reads the 32-bit state through dut.u_core. Inputs
// change 1 time unit after a rising edge, and the checks sample at that point.
module tb_pe_cpu32;
  import pe_pkg::*;

  localparam int STDERR = 32'h8000_0002;
  // Cycles a program runs before its state is checked. Every self-check program is shorter than
  // the instruction memory and ends in a self-loop, so its state holds well before this.
  localparam int SETTLE = 200;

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

  // Stand-alone CPU: no brick below or above, so the link takes its single-CPU values.
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q;
  logic flag_c_lo_out, flag_z_lo_out;
  wire  _unused_link = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f,
                         shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  pe_cpu32 dut (
      .clk      (clk),
      .rst_n    (rst_n),
      .pins_in  (pins_in),
      .pins_out (pins_out),
      .pc       (pc),
      .imem_we  (imem_we),
      .imem_addr(imem_addr),
      .imem_data(imem_data),
      .trap     (trap),
      .trap_pc  (trap_pc),
      .trap_word(trap_word),
      .cascade_advance(1'b1),
      .cascade_ready(unused_cascade_ready_0),
      .cascade_trap_pending(unused_cascade_trap_pending_0),
      .cascade_trap_pc(unused_cascade_trap_pc_0),
      .cascade_trap_word(unused_cascade_trap_word_0),
      .mem_req_ready(1'b0),
      .mem_rsp_valid(1'b0),
      .mem_rsp_data(32'd0),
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

  // One uppercase hex digit as an ASCII byte. iverilog's %X prints lower case, and the trace must
  // match the Rust CLI byte for byte.
  function automatic logic [7:0] hex_digit(input logic [3:0] n);
    hex_digit = (n < 4'd10) ? (8'h30 + {4'b0, n}) : (8'h37 + {4'b0, n});
  endfunction

  logic [15:0] prog [0:IMEM_WORDS-1];
  int          at = 0;
  int          errors = 0;
  string       program_name = "";

  task automatic fail(input string msg);
    $fatal(1, "FAIL %s: %s", program_name, msg);
  endtask

  // Starts a program. Its image is all NOP until the words are emitted.
  task automatic begin_program(input string name);
    program_name = name;
    at = 0;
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

  task automatic run_program(input logic [7:0] pins);
    pins_in = pins;
    reset_and_load();
    repeat (SETTLE) @(posedge clk);
    #1;
    if (trap) fail($sformatf("trapped at pc %0d", trap_pc));
  endtask

  task automatic expect_reg(input int index, input logic [31:0] want);
    if (dut.u_core.regs[index] !== want)
      fail($sformatf("R%0d is %h, want %h", index, dut.u_core.regs[index], want));
  endtask

  task automatic expect_q(input logic [31:0] want);
    if (dut.u_core.q !== want) fail($sformatf("Q is %h, want %h", dut.u_core.q, want));
  endtask

  task automatic expect_flags(input logic want_z, input logic want_c);
    if (dut.u_core.zf !== want_z || dut.u_core.cf !== want_c)
      fail($sformatf("Z=%b C=%b, want Z=%b C=%b", dut.u_core.zf, dut.u_core.cf, want_z, want_c));
  endtask

  task automatic expect_pins(input logic [7:0] want);
    if (pins_out !== want) fail($sformatf("pins_out is %h, want %h", pins_out, want));
  endtask

  task automatic self_check();
    // ldi r2, 1; sub R2 = 0 - 1 = 0xFFFF_FFFF; shifting R2 right 8 times leaves 0x00FF_FFFF.
    // R1 = R2 + 1 = 0x0100_0000, so the carry crosses bits 7/8, 15/16 and 23/24.
    begin_program("carry_24");
    emit(16'hC401);             // ldi r2, 1
    emit(16'h2682);             // sub zb, ram, r0, r2
    repeat (8) emit(16'h08D2);  // add za, shr, r2, r2
    emit(16'hC201);             // ldi r1, 1
    emit(16'h0291);             // add ab, ram, r2, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0100_0000);
    expect_flags(0, 0);

    // 0xFFFF_FFFF + 1 wraps to 0, with C and Z set.
    begin_program("carry_32");
    emit(16'hC401);  // ldi r2, 1
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'hC201);  // ldi r1, 1
    emit(16'h0291);  // add ab, ram, r2, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0000_0000);
    expect_flags(1, 1);

    // 0x80 + 0x80: the carry out of bit 7 enters bit 8, so R1 = 0x100 and C is clear.
    begin_program("single_bit_0");
    emit(16'hC280);  // ldi r1, 0x80
    emit(16'h0289);  // add ab, ram, r1, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0000_0100);
    expect_flags(0, 0);

    // 0x80 moved up 8 places to bit 15, then doubled: the carry leaves bit 15 and enters bit 16.
    begin_program("single_bit_8");
    emit(16'hC280);             // ldi r1, 0x80
    repeat (8) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h0289);             // add ab, ram, r1, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0001_0000);
    expect_flags(0, 0);

    // Moved up 16 places to bit 23, then doubled: the carry crosses bit 23/24.
    begin_program("single_bit_16");
    emit(16'hC280);              // ldi r1, 0x80
    repeat (16) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h0289);              // add ab, ram, r1, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0100_0000);
    expect_flags(0, 0);

    // Moved up 24 places to bit 31, then doubled: the bit leaves the word, so R1 = 0 with C and Z.
    begin_program("single_bit_24");
    emit(16'hC280);              // ldi r1, 0x80
    repeat (24) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h0289);              // add ab, ram, r1, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0000_0000);
    expect_flags(1, 1);

    // R2 = 0x00FF_FFFF and R1 = 0x0100_0000, so R2 - R1 borrows through all three links.
    begin_program("sub_borrow");
    emit(16'hC401);             // ldi r2, 1
    emit(16'h2682);             // sub zb, ram, r0, r2
    repeat (8) emit(16'h08D2);  // add za, shr, r2, r2
    emit(16'hC201);             // ldi r1, 1
    emit(16'h0291);             // add ab, ram, r2, r1
    emit(16'h2291);             // sub ab, ram, r2, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'hFFFF_FFFF);
    expect_flags(0, 0);

    // R1 - R2 = 1 with no borrow, so C is set.
    begin_program("sub_no_borrow");
    emit(16'hC401);             // ldi r2, 1
    emit(16'h2682);             // sub zb, ram, r0, r2
    repeat (8) emit(16'h08D2);  // add za, shr, r2, r2
    emit(16'hC201);             // ldi r1, 1
    emit(16'h0291);             // add ab, ram, r2, r1
    emit(16'h228A);             // sub ab, ram, r1, r2
    halt();
    run_program(8'h00);
    expect_reg(2, 32'h0000_0001);
    expect_flags(0, 1);

    // 1 shifted left 32 times is 0, and every slice boundary is crossed on the way.
    begin_program("shl_32");
    emit(16'hC201);              // ldi r1, 1
    repeat (32) emit(16'h0909);  // add za, shl, r1, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0000_0000);
    expect_flags(0, 0);

    // 0x80 moved up 24 places to bit 31, then shifted right 31 places: R1 = 1.
    begin_program("shr_31");
    emit(16'hC280);              // ldi r1, 0x80
    repeat (24) emit(16'h0909);  // add za, shl, r1, r1
    repeat (31) emit(16'h08C9);  // add za, shr, r1, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0000_0001);
    expect_flags(0, 0);

    // Q takes 0x80 and moves up 17 places to bit 24, shifting in zeros from S = R0. One place back
    // down leaves Q = 0x0080_0000, and R7 holds the zeros written by the shifts.
    begin_program("q_shift");
    emit(16'hC280);              // ldi r1, 0x80
    emit(16'h0808);              // add za, q, r1, r0
    repeat (17) emit(16'h0907);  // add za, shl, r0, r7
    emit(16'h08C7);              // add za, shr, r0, r7
    halt();
    run_program(8'h00);
    expect_q(32'h0080_0000);
    expect_reg(7, 32'h0000_0000);

    // 0 + 0 sets Z and clears C.
    begin_program("zero_all");
    emit(16'h0240);  // add ab, nop, r0, r0
    halt();
    run_program(8'h00);
    expect_flags(1, 0);

    // R1 = 2^24 has three zero low bytes, but its top byte is nonzero, so Z stays clear.
    begin_program("zero_top");
    emit(16'hC201);              // ldi r1, 1
    repeat (24) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h0248);              // add ab, nop, r1, r0
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0100_0000);
    expect_flags(0, 0);

    // 0x80 + 0x80 = 0x100 has a zero low byte but is not zero, so JZ falls through and OUT shows
    // 0x11.
    begin_program("branch_jz");
    emit(16'hC280);  // ldi r1, 0x80
    emit(16'h0289);  // add ab, ram, r1, r1
    emit(16'h8206);  // jz 6
    emit(16'hC611);  // ldi r3, 0x11
    emit(16'h9600);  // out r3
    emit(16'h8008);  // jmp 8
    emit(16'hC622);  // ldi r3, 0x22
    emit(16'h9600);  // out r3
    emit(16'h8008);  // jmp 8
    run_program(8'h00);
    expect_pins(8'h11);

    // 0xFFFF_FFFF + 1 carries out, so JC is taken and OUT shows 0x22.
    begin_program("branch_jc");
    emit(16'hC401);  // ldi r2, 1
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'hC201);  // ldi r1, 1
    emit(16'h0291);  // add ab, ram, r2, r1
    emit(16'h8608);  // jc 8
    emit(16'hC611);  // ldi r3, 0x11
    emit(16'h9600);  // out r3
    emit(16'h800A);  // jmp 10
    emit(16'hC622);  // ldi r3, 0x22
    emit(16'h9600);  // out r3
    emit(16'h800A);  // jmp 10
    run_program(8'h00);
    expect_pins(8'h22);

    // (R2:R1) + (R3:R4) = 0x0000_0000_FFFF_FFFF + 1. The carry out of the low words reaches the
    // high word through ADC, so R3:R4 = 0x0000_0001_0000_0000.
    begin_program("multi_word");
    emit(16'hC201);  // ldi r1, 1
    emit(16'h2681);  // sub zb, ram, r0, r1
    emit(16'hC400);  // ldi r2, 0
    emit(16'hC600);  // ldi r3, 0
    emit(16'hC801);  // ldi r4, 1
    emit(16'h028C);  // add ab, ram, r1, r4
    emit(16'h1293);  // adc ab, ram, r2, r3
    halt();
    run_program(8'h00);
    expect_reg(3, 32'h0000_0001);
    expect_reg(4, 32'h0000_0000);
    expect_flags(0, 0);

    // With the pins at 0xA5, IN writes R1 = 0x0000_00A5, so the upper bytes are cleared. LDI
    // writes R2 = 0x0000_005A the same way.
    begin_program("in_ldi");
    emit(16'hC401);  // ldi r2, 1
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'h0891);  // add za, ram, r2, r1
    emit(16'hA200);  // in r1
    emit(16'hC45A);  // ldi r2, 0x5A
    halt();
    run_program(8'hA5);
    expect_reg(1, 32'h0000_00A5);
    expect_reg(2, 32'h0000_005A);

    // R2 = 0xFFFF_FF01, but OUT drives only bits 7:0 of it, so the pins show 0x01.
    begin_program("out_low");
    emit(16'hC201);  // ldi r1, 1
    emit(16'h2681);  // sub zb, ram, r0, r1
    emit(16'hC4FE);  // ldi r2, 0xFE
    emit(16'h228A);  // sub ab, ram, r1, r2
    emit(16'h9400);  // out r2
    halt();
    run_program(8'h00);
    expect_reg(2, 32'hFFFF_FF01);
    expect_pins(8'h01);

    // R1 = 0x100 has bit 8 set, which OUT does not drive, so the pins show 0x00.
    begin_program("out_bit8");
    emit(16'hC280);  // ldi r1, 0x80
    emit(16'h0289);  // add ab, ram, r1, r1
    emit(16'h9200);  // out r1
    halt();
    run_program(8'h00);
    expect_reg(1, 32'h0000_0100);
    expect_pins(8'h00);

    if (errors == 0) $display("PASS");
    else $fatal(1, "FAIL: %0d errors", errors);
  endtask

  // Trace mode: loads the program and prints one trace line per cycle, with constant pins_in.
  task automatic trace_program(input reg [8*256-1:0] hex_path);
    integer cycles;
    integer cyc;
    integer pins;

    if (!$value$plusargs("CYCLES=%d", cycles)) cycles = 200;
    if ($value$plusargs("PINS=%h", pins)) pins_in = pins[7:0];

    begin_program("trace");
    // The caller strips the # comments of the examples, so the file holds one word per line.
    $readmemh(hex_path, prog);
    reset_and_load();

    for (cyc = 1; cyc <= cycles; cyc++) begin
      @(posedge clk);
      #1;
      if (trap) begin
        $fdisplay(STDERR,
                  "protocol_emulator: illegal instruction 0x%c%c%c%c at pc 0x%c%c",
                  hex_digit(trap_word[15:12]), hex_digit(trap_word[11:8]),
                  hex_digit(trap_word[7:4]), hex_digit(trap_word[3:0]),
                  hex_digit({2'b00, trap_pc[5:4]}), hex_digit(trap_pc[3:0]));
        $finish(0);
      end else begin
        $display("%0d %c%c %c%c", cyc, hex_digit({2'b00, pc[5:4]}), hex_digit(pc[3:0]),
                 hex_digit(pins_out[7:4]), hex_digit(pins_out[3:0]));
      end
    end
  endtask

  initial begin : main
    reg [8*256-1:0] hex_path;

    if ($value$plusargs("HEX=%s", hex_path)) trace_program(hex_path);
    else self_check();
    $finish(0);
  end
endmodule
