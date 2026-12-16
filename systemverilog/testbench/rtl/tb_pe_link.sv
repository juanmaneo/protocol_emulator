// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Bench for two pe_cpu32 bricks chained by the brick link (systemverilog/rtl/protocol_emulator.sv, "Brick link"):
// one 64-bit CPU. The bottom brick `lo` holds bits 31:0 and the top brick `hi` holds bits 63:32.
// Both share the instruction write port, so they hold the same program and step in lock-step. The
// pins and the trace are the bottom brick's.
//
// Self-check (no +HEX): runs programs whose results cross the brick edge: carries, SHL and SHR
// bits, the zero flag over 64 bits, ADC and the branches on the 64-bit flags. It compares the
// 64-bit registers as {hi, lo}, the Z and C of both bricks, and the bottom brick's pins. It also
// checks every cycle that both bricks have the same PC and trap. It prints exactly PASS when every
// check holds.
//
// Trace (+HEX=<program>): prints `<cycle> <pc> <pins_out>` for each cycle, from the bottom brick,
// in the Rust CLI format. The Rust CLI stops at 8 slices (`protocol_emulator --slices 8`), so the
// trace matches it only where the top brick does not change the bottom brick's visible behaviour.
// On an illegal instruction it prints the Rust CLI diagnostic to stderr and stops, with no trace
// line for the trap cycle.
//
// Plusargs: +HEX=<program> (one word per line, comments removed)
//           +CYCLES=<n>    (default 200)
//           +PINS=<hex>    (constant pins_in, default 00)
//
// Inputs change 1 time unit after a rising edge, and the checks sample at that point. The memory
// port is idle: requests are always ready and no response comes back.
module tb_pe_link;
  import pe_pkg::*;

  localparam int STDERR = 32'h8000_0002;
  // Cycles a program runs before its state is checked. Every self-check program is shorter than
  // the instruction memory and ends in a self-loop, so its state holds well before this.
  localparam int SETTLE = 200;

  logic        clk;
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
  logic        hi_trap;
  logic [5:0]  hi_pc;

  // Brick link. Each wire runs from the brick named first to the brick named second.
  logic link_carry;   // lo.carry_hi_out -> hi.carry_lo_in
  logic link_zero;    // lo.zero_hi_out  -> hi.zero_lo_in
  logic link_shl_f;   // lo.shl_hi_out_f -> hi.shl_lo_in_f
  logic link_shl_q;   // lo.shl_hi_out_q -> hi.shl_lo_in_q
  logic link_shr_f;   // hi.shr_lo_out_f -> lo.shr_hi_in_f
  logic link_shr_q;   // hi.shr_lo_out_q -> lo.shr_hi_in_q
  logic link_flag_c;  // hi.flag_c_lo_out -> lo.flag_c_hi_in
  logic link_flag_z;  // hi.flag_z_lo_out -> lo.flag_z_hi_in

  // Outputs the 64-bit CPU does not use: the link edges that leave the chain, the top brick's
  // pins and the memory port (idle in this bench).
  logic        nc_lo_shr_f;
  logic        nc_lo_shr_q;
  logic        nc_lo_flag_c;
  logic        nc_lo_flag_z;
  logic        nc_hi_carry;
  logic        nc_hi_zero;
  logic        nc_hi_shl_f;
  logic        nc_hi_shl_q;
  logic [7:0]  nc_hi_pins;
  logic [5:0]  nc_hi_trap_pc;
  logic [15:0] nc_hi_trap_word;
  logic        nc_lo_mem_req_valid;
  logic        nc_lo_mem_req_write;
  logic [6:0]  nc_lo_mem_req_addr;
  logic [31:0] nc_lo_mem_req_wdata;
  logic        nc_hi_mem_req_valid;
  logic        nc_hi_mem_req_write;
  logic [6:0]  nc_hi_mem_req_addr;
  logic [31:0] nc_hi_mem_req_wdata;
  wire _unused = &{1'b0, nc_lo_shr_f, nc_lo_shr_q, nc_lo_flag_c, nc_lo_flag_z, nc_hi_carry,
                   nc_hi_zero, nc_hi_shl_f, nc_hi_shl_q, nc_hi_pins, nc_lo_mem_req_valid,
                   nc_lo_mem_req_write, nc_lo_mem_req_addr, nc_lo_mem_req_wdata,
                   nc_hi_mem_req_valid, nc_hi_mem_req_write, nc_hi_mem_req_addr,
                   nc_hi_mem_req_wdata, nc_hi_trap_pc, nc_hi_trap_word};

  initial clk = 1'b0;
  always #5 clk = ~clk;

  // Bottom brick: bits 31:0. Its carry in and shift in at the bottom are tied to the single-CPU
  // values, and its shift out and flag outputs go nowhere.
  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  pe_cpu32 #(
      .HAS_LO(1'b0),
      .HAS_HI(1'b1)
  ) lo (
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
      .mem_req_valid (nc_lo_mem_req_valid),
      .mem_req_write (nc_lo_mem_req_write),
      .mem_req_addr  (nc_lo_mem_req_addr),
      .mem_req_wdata (nc_lo_mem_req_wdata),
      .mem_req_ready (1'b1),
      .mem_rsp_valid (1'b0),
      .mem_rsp_data  (32'd0),
      .carry_lo_in   (1'b0),
      .carry_hi_out  (link_carry),
      .zero_lo_in    (1'b1),
      .zero_hi_out   (link_zero),
      .shl_lo_in_f   (1'b0),
      .shl_lo_in_q   (1'b0),
      .shl_hi_out_f  (link_shl_f),
      .shl_hi_out_q  (link_shl_q),
      .shr_hi_in_f   (link_shr_f),
      .shr_hi_in_q   (link_shr_q),
      .shr_lo_out_f  (nc_lo_shr_f),
      .shr_lo_out_q  (nc_lo_shr_q),
      .flag_c_hi_in  (link_flag_c),
      .flag_z_hi_in  (link_flag_z),
      .flag_c_lo_out (nc_lo_flag_c),
      .flag_z_lo_out (nc_lo_flag_z)
  );

  // Top brick: bits 63:32. Its shift in from above and its flags from above are tied to zero,
  // because it is the top of the chain. Its own carry and zero are the chain's C and Z.
  wire unused_cascade_ready_1;
  wire unused_cascade_trap_pending_1;
  wire [5:0] unused_cascade_trap_pc_1;
  wire [15:0] unused_cascade_trap_word_1;
  pe_cpu32 #(
      .HAS_LO(1'b1),
      .HAS_HI(1'b0)
  ) hi (
      .clk      (clk),
      .rst_n    (rst_n),
      .pins_in  (pins_in),
      .pins_out (nc_hi_pins),
      .pc       (hi_pc),
      .imem_we  (imem_we),
      .imem_addr(imem_addr),
      .imem_data(imem_data),
      .trap     (hi_trap),
      .trap_pc  (nc_hi_trap_pc),
      .trap_word(nc_hi_trap_word),
      .cascade_advance(1'b1),
      .cascade_ready(unused_cascade_ready_1),
      .cascade_trap_pending(unused_cascade_trap_pending_1),
      .cascade_trap_pc(unused_cascade_trap_pc_1),
      .cascade_trap_word(unused_cascade_trap_word_1),
      .mem_req_valid (nc_hi_mem_req_valid),
      .mem_req_write (nc_hi_mem_req_write),
      .mem_req_addr  (nc_hi_mem_req_addr),
      .mem_req_wdata (nc_hi_mem_req_wdata),
      .mem_req_ready (1'b1),
      .mem_rsp_valid (1'b0),
      .mem_rsp_data  (32'd0),
      .carry_lo_in   (link_carry),
      .carry_hi_out  (nc_hi_carry),
      .zero_lo_in    (link_zero),
      .zero_hi_out   (nc_hi_zero),
      .shl_lo_in_f   (link_shl_f),
      .shl_lo_in_q   (link_shl_q),
      .shl_hi_out_f  (nc_hi_shl_f),
      .shl_hi_out_q  (nc_hi_shl_q),
      .shr_hi_in_f   (1'b0),
      .shr_hi_in_q   (1'b0),
      .shr_lo_out_f  (link_shr_f),
      .shr_lo_out_q  (link_shr_q),
      .flag_c_hi_in  (1'b0),
      .flag_z_hi_in  (1'b0),
      .flag_c_lo_out (link_flag_c),
      .flag_z_lo_out (link_flag_z)
  );


  // One uppercase hex digit as an ASCII byte. iverilog's %X prints lower case, and the trace must
  // match the Rust CLI byte for byte.
  function automatic logic [7:0] hex_digit(input logic [3:0] n);
    hex_digit = (n < 4'd10) ? (8'h30 + {4'b0, n}) : (8'h37 + {4'b0, n});
  endfunction

  logic [15:0] prog [0:IMEM_WORDS-1];
  int          at = 0;
  int          errors = 0;
  int          lockstep_errors;
  string       program_name = "";

  // The two bricks run one program, so their PCs and traps agree on every cycle.
  always @(posedge clk) begin
    #1;
    if (pc !== hi_pc || trap !== hi_trap) begin
      if (lockstep_errors == 0)
        $fdisplay(STDERR, "tb_pe_link: the bricks are out of step at %0t", $time);
      lockstep_errors <= lockstep_errors + 1;
    end
  end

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
  // releases reset. Both bricks take the image from the same write port.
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

  // The 64-bit value of register index, {top brick, bottom brick}.
  task automatic expect_reg(input int index, input logic [63:0] want);
    logic [63:0] got;
    got = {hi.u_core.regs[index], lo.u_core.regs[index]};
    if (got !== want) fail($sformatf("R%0d is %h, want %h", index, got, want));
  endtask

  // Both bricks hold the chain's flags, so each one is checked.
  task automatic expect_flags(input logic want_z, input logic want_c);
    if (lo.u_core.zf !== want_z || lo.u_core.cf !== want_c)
      fail($sformatf("bottom brick Z=%b C=%b, want Z=%b C=%b", lo.u_core.zf, lo.u_core.cf,
                     want_z, want_c));
    if (hi.u_core.zf !== want_z || hi.u_core.cf !== want_c)
      fail($sformatf("top brick Z=%b C=%b, want Z=%b C=%b", hi.u_core.zf, hi.u_core.cf,
                     want_z, want_c));
  endtask

  task automatic expect_pins(input logic [7:0] want);
    if (pins_out !== want) fail($sformatf("pins_out is %h, want %h", pins_out, want));
  endtask

  task automatic self_check();
    // ldi r2, 1; sub R2 = 0 - 1 = 2^64 - 1, all 64 bits set across both bricks. ldi r1, 2 and
    // R1 <- R2 + R1 = 2^64 + 1, which is 1 mod 2^64. The low words carry out of the bottom brick
    // into the top brick, which adds that carry to 0xFFFF_FFFF and gets 0 with a carry out. C is
    // set, Z is clear, JZ falls through, JC is taken and OUT shows 0x33.
    begin_program("carry_64");
    emit(16'hC401);  // ldi r2, 1
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'hC202);  // ldi r1, 2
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
    run_program(8'h00);
    expect_reg(1, 64'h0000_0000_0000_0001);
    expect_reg(2, 64'hFFFF_FFFF_FFFF_FFFF);
    expect_reg(3, 64'h0000_0000_0000_0033);
    expect_flags(0, 1);
    expect_pins(8'h33);

    // 2^64 - 1 + 1 wraps to 0 in both bricks. The carry leaves the top brick and Z needs all 64
    // result bits to be zero: the low brick's zero reaches the top brick through the chain.
    begin_program("carry_wrap_64");
    emit(16'hC401);  // ldi r2, 1
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'hC201);  // ldi r1, 1
    emit(16'h0291);  // add ab, ram, r2, r1
    halt();
    run_program(8'h00);
    expect_reg(1, 64'h0000_0000_0000_0000);
    expect_reg(2, 64'hFFFF_FFFF_FFFF_FFFF);
    expect_flags(1, 1);

    // ADC across the edge: R3 = 2^64 - 1, R4 = 0 and C = 1 from the previous add. The carry-in
    // enters the bottom brick and the carry-out leaves the top brick: R3 + R4 + C = 0 with C and Z
    // set.
    begin_program("adc_64");
    emit(16'hC401);  // ldi r2, 1
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'hC600);  // ldi r3, 0
    emit(16'h0293);  // add ab, ram, r2, r3
    emit(16'hC201);  // ldi r1, 1
    emit(16'h0291);  // add ab, ram, r2, r1
    emit(16'hC800);  // ldi r4, 0
    emit(16'h129C);  // adc ab, ram, r3, r4
    halt();
    run_program(8'h00);
    expect_reg(3, 64'hFFFF_FFFF_FFFF_FFFF);
    expect_reg(4, 64'h0000_0000_0000_0000);
    expect_flags(1, 1);

    // 1 shifted left 32 places crosses the brick edge into bit 0 of the top brick. The low brick is
    // zero but the top brick is not, so Z is clear.
    begin_program("shl_across");
    emit(16'hC201);              // ldi r1, 1
    repeat (32) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h0248);              // add ab, nop, r1, r0
    halt();
    run_program(8'h00);
    expect_reg(1, 64'h0000_0001_0000_0000);
    expect_flags(0, 0);

    // 2^32 shifted right once: bit 0 of the top brick enters bit 31 of the bottom brick. The top
    // word is then zero, and Z is still clear because the low word is nonzero.
    begin_program("shr_across");
    emit(16'hC201);              // ldi r1, 1
    repeat (32) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h08C9);              // add za, shr, r1, r1
    emit(16'h0248);              // add ab, nop, r1, r0
    halt();
    run_program(8'h00);
    expect_reg(1, 64'h0000_0000_8000_0000);
    expect_flags(0, 0);

    // 2^32 - 1 from R1 - R2 with R1 = 2^32 and R2 = 1: the borrow from the bottom brick reaches the
    // top brick, and the result is {0, 0xFFFF_FFFF} with no borrow out, so C is set.
    begin_program("sub_across");
    emit(16'hC201);              // ldi r1, 1
    repeat (32) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'hC401);              // ldi r2, 1
    emit(16'h228A);              // sub ab, ram, r1, r2
    halt();
    run_program(8'h00);
    expect_reg(2, 64'h0000_0000_FFFF_FFFF);
    expect_flags(0, 1);

    // Q takes the shifts too, and its bits cross the brick edge like the written value's. Q = 1,
    // then 32 SHLs give Q = 2^32, and R4 reads it back through a Q source. One SHR then gives
    // Q = 2^31, which needs bit 0 of the top brick's Q to enter bit 31 of the bottom brick's Q.
    begin_program("q_shift_64");
    emit(16'hC201);              // ldi r1, 1
    emit(16'h0601);              // add zb, q, r0, r1 ; Q <- R1 = 1
    repeat (32) emit(16'h0909);  // add za, shl, r1, r1
    emit(16'h0484);              // add zq, ram, r0, r4 ; R4 <- Q = 2^32
    emit(16'h08C9);              // add za, shr, r1, r1
    emit(16'h0485);              // add zq, ram, r0, r5 ; R5 <- Q = 2^31
    halt();
    run_program(8'h00);
    expect_reg(1, 64'h0000_0000_8000_0000);
    expect_reg(4, 64'h0000_0001_0000_0000);
    expect_reg(5, 64'h0000_0000_8000_0000);
    expect_flags(0, 0);

    if (lockstep_errors != 0) fail($sformatf("%0d cycles out of step", lockstep_errors));
    if (errors == 0) $display("PASS");
    else $fatal(1, "FAIL: %0d errors", errors);
  endtask

  // Trace mode: loads the program and prints one trace line per cycle, with constant pins_in.
  task automatic trace_program(input reg [8*256-1:0] hex_path);
    integer cycles;
    integer cyc;
    reg [7:0] pins;

    if (!$value$plusargs("CYCLES=%d", cycles)) cycles = 200;
    if ($value$plusargs("PINS=%h", pins)) pins_in = pins;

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

    lockstep_errors = 0;
    if ($value$plusargs("HEX=%s", hex_path)) trace_program(hex_path);
    else self_check();
    $finish(0);
  end
endmodule
