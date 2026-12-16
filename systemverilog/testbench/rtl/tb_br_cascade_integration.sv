// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Two real br_brick pairs run the same images: one uses the edge adapters and
// the other is directly wired. Only public brick and edge ports are observed.
module tb_br_cascade_integration;
  import pe_pkg::*;

  localparam int RUN_CYCLES = 160;

  logic clk;
  logic rst_n;
  logic imem_we;
  logic [5:0] imem_addr;
  logic [15:0] imem_data;
  logic [1:0][1:0][7:0] pins_out;
  logic [1:0][1:0][5:0] pc;
  logic [1:0][1:0] trap;
  logic [1:0][1:0][5:0] trap_pc;
  logic [1:0][1:0][15:0] trap_word;
  logic [1:0][1:0][3:0][7:0] ext_out;
  logic [1:0][1:0][3:0] etpu_busy;
  logic [1:0][1:0][3:0] etpu_done;
  logic [1:0][1:0][3:0] brick_up;
  logic [1:0][1:0][3:0] brick_down;
  logic [1:0][1:0][3:0] brick_lo_in;
  logic [1:0][1:0][3:0] brick_hi_in;
  logic [1:0][3:0] edge_lo_rx;
  logic [1:0][3:0] edge_lo_tx;
  logic [1:0][3:0] edge_hi_rx;
  logic [1:0][3:0] edge_hi_tx;
  logic [3:0] seen_up;
  logic [3:0] seen_down;
  logic [15:0] program_words [0:IMEM_WORDS-1];
  logic [15:0] expected_out [0:1];
  int next_word;
  int expected_count;

  wire _unused = &{1'b0, ext_out, etpu_busy, etpu_done};

  initial begin
    clk = 1'b0;
    forever #5 clk = ~clk;
  end

  for (genvar topology = 0; topology < 2; topology++) begin : g_topology
    for (genvar rank = 0; rank < 2; rank++) begin : g_rank
      wire unused_cascade_ready_0;
      wire unused_cascade_trap_pending_0;
      wire [5:0] unused_cascade_trap_pc_0;
      wire [15:0] unused_cascade_trap_word_0;
      br_brick #(
          .HAS_LO(rank == 1),
          .HAS_HI(rank == 0)
      ) brick (
          .clk,
          .rst_n,
          .pins_in       (8'b0),
          .pins_out      (pins_out[topology][rank]),
          .pc            (pc[topology][rank]),
          .imem_we,
          .imem_addr,
          .imem_data,
          .trap          (trap[topology][rank]),
          .trap_pc       (trap_pc[topology][rank]),
          .trap_word     (trap_word[topology][rank]),
          .cascade_advance(1'b1),
          .cascade_ready(unused_cascade_ready_0),
          .cascade_trap_pending(unused_cascade_trap_pending_0),
          .cascade_trap_pc(unused_cascade_trap_pc_0),
          .cascade_trap_word(unused_cascade_trap_word_0),
          .carry_lo_in   (brick_lo_in[topology][rank][0]),
          .carry_hi_out  (brick_up[topology][rank][0]),
          .zero_lo_in    (brick_lo_in[topology][rank][1]),
          .zero_hi_out   (brick_up[topology][rank][1]),
          .shl_lo_in_f   (brick_lo_in[topology][rank][2]),
          .shl_lo_in_q   (brick_lo_in[topology][rank][3]),
          .shl_hi_out_f  (brick_up[topology][rank][2]),
          .shl_hi_out_q  (brick_up[topology][rank][3]),
          .shr_hi_in_f   (brick_hi_in[topology][rank][0]),
          .shr_hi_in_q   (brick_hi_in[topology][rank][1]),
          .shr_lo_out_f  (brick_down[topology][rank][0]),
          .shr_lo_out_q  (brick_down[topology][rank][1]),
          .flag_c_hi_in  (brick_hi_in[topology][rank][2]),
          .flag_z_hi_in  (brick_hi_in[topology][rank][3]),
          .flag_c_lo_out (brick_down[topology][rank][2]),
          .flag_z_lo_out (brick_down[topology][rank][3]),
          .ext_in        ('0),
          .ext_out       (ext_out[topology][rank]),
          .cfg_shift     ('0),
          .cfg_in        ('0),
          .cfg_update    ('0),
          .etpu_busy     (etpu_busy[topology][rank]),
          .etpu_done     (etpu_done[topology][rank])
      );
    end
  end

  // Topology 0 is the original direct connection; topology 1 inserts two edges.
  assign brick_lo_in[0][0] = 4'b0010;
  assign brick_lo_in[0][1] = brick_up[0][0];
  assign brick_hi_in[0][0] = brick_down[0][1];
  assign brick_hi_in[0][1] = 4'b0000;

  for (genvar rank = 0; rank < 2; rank++) begin : g_edge
    br_cascade_edge #(
        .HAS_LO(rank == 1),
        .HAS_HI(rank == 0)
    ) edge_adapter (
        .carry_hi_out (brick_up[1][rank][0]),
        .zero_hi_out  (brick_up[1][rank][1]),
        .shl_hi_out_f (brick_up[1][rank][2]),
        .shl_hi_out_q (brick_up[1][rank][3]),
        .shr_lo_out_f (brick_down[1][rank][0]),
        .shr_lo_out_q (brick_down[1][rank][1]),
        .flag_c_lo_out(brick_down[1][rank][2]),
        .flag_z_lo_out(brick_down[1][rank][3]),
        .carry_lo_in  (brick_lo_in[1][rank][0]),
        .zero_lo_in   (brick_lo_in[1][rank][1]),
        .shl_lo_in_f  (brick_lo_in[1][rank][2]),
        .shl_lo_in_q  (brick_lo_in[1][rank][3]),
        .shr_hi_in_f  (brick_hi_in[1][rank][0]),
        .shr_hi_in_q  (brick_hi_in[1][rank][1]),
        .flag_c_hi_in (brick_hi_in[1][rank][2]),
        .flag_z_hi_in (brick_hi_in[1][rank][3]),
        .lo_rx        (edge_lo_rx[rank]),
        .lo_tx        (edge_lo_tx[rank]),
        .hi_rx        (edge_hi_rx[rank]),
        .hi_tx        (edge_hi_tx[rank])
    );
  end

  assign edge_lo_rx[0] = 4'bx1z0;
  assign edge_hi_rx[1] = 4'b0zx1;
  assign edge_lo_rx[1] = edge_hi_tx[0];
  assign edge_hi_rx[0] = edge_lo_tx[1];

  task automatic check_endpoints();
    if (brick_lo_in[1][0] !== 4'b0010 || brick_hi_in[1][1] !== 4'b0000)
      $fatal(1, "FAIL: absent-side CPU inputs must use the cascade endpoint values");
    if (edge_lo_tx[0] !== 4'b0000 || edge_hi_tx[1] !== 4'b0000)
      $fatal(1, "FAIL: absent-side transmit vectors must be low");
    if (edge_hi_tx[0] !== brick_up[1][0] || edge_lo_rx[1] !== brick_up[1][0])
      $fatal(1, "FAIL: upward edge direction or bit order changed");
    if (edge_lo_tx[1] !== brick_down[1][1] || edge_hi_rx[0] !== brick_down[1][1])
      $fatal(1, "FAIL: downward edge direction or bit order changed");
  endtask

  task automatic check_reset();
    if (pc !== '0 || pins_out !== '0 || trap !== '0)
      $fatal(1, "FAIL: reset must clear every brick's PC, output pins, and trap");
    check_endpoints();
  endtask

  task automatic check_brick(input string name, input int cycle, input int topology,
                             input int rank, input logic brick_trap,
                             input logic [5:0] brick_pc, input logic [7:0] brick_pins,
                             input logic [5:0] fault_pc, input logic [15:0] fault_word);
    if (brick_trap !== 1'b0)
      $fatal(1, "FAIL: %s cycle %0d brick %0d/%0d trapped at %h: %h", name, cycle,
             topology, rank, fault_pc, fault_word);
    if ((^brick_pc !== 1'b0) && (^brick_pc !== 1'b1))
      $fatal(1, "FAIL: %s cycle %0d has an unknown PC", name, cycle);
    if ((^brick_pins !== 1'b0) && (^brick_pins !== 1'b1))
      $fatal(1, "FAIL: %s cycle %0d has unknown output pins", name, cycle);
  endtask

  task automatic check_running(input string name, input int cycle);
    check_brick(name, cycle, 0, 0, trap[0][0], pc[0][0], pins_out[0][0],
                trap_pc[0][0], trap_word[0][0]);
    check_brick(name, cycle, 0, 1, trap[0][1], pc[0][1], pins_out[0][1],
                trap_pc[0][1], trap_word[0][1]);
    check_brick(name, cycle, 1, 0, trap[1][0], pc[1][0], pins_out[1][0],
                trap_pc[1][0], trap_word[1][0]);
    check_brick(name, cycle, 1, 1, trap[1][1], pc[1][1], pins_out[1][1],
                trap_pc[1][1], trap_word[1][1]);
    if (pc[0][0] !== pc[0][1] || pc[1][0] !== pc[1][1])
      $fatal(1, "FAIL: %s cycle %0d bricks left lockstep", name, cycle);
    if (pc[0] !== pc[1] || pins_out[0] !== pins_out[1])
      $fatal(1, "FAIL: %s cycle %0d edge and direct-wired traces differ", name, cycle);
    check_endpoints();
    for (int bit_index = 0; bit_index < 4; bit_index++) begin
      if (edge_hi_tx[0][bit_index] === 1'b1) seen_up[bit_index] = 1'b1;
      if (edge_lo_tx[1][bit_index] === 1'b1) seen_down[bit_index] = 1'b1;
    end
  endtask

  task automatic begin_program();
    next_word = 0;
    for (int word_index = 0; word_index < IMEM_WORDS; word_index++)
      program_words[word_index] = NOP_WORD;
  endtask

  task automatic emit(input logic [15:0] word_value);
    if (next_word >= IMEM_WORDS) $fatal(1, "FAIL: program exceeds instruction memory");
    program_words[next_word] = word_value;
    next_word++;
  endtask

  task automatic load_and_start();
    @(negedge clk);
    rst_n = 1'b0;
    imem_we = 1'b0;
    @(posedge clk);
    #1;
    check_reset();
    for (int word_index = 0; word_index < IMEM_WORDS; word_index++) begin
      @(negedge clk);
      imem_we = 1'b1;
      imem_addr = 6'(word_index);
      imem_data = program_words[word_index];
    end
    @(negedge clk);
    imem_we = 1'b0;
    rst_n = 1'b1;
  endtask

  task automatic reset_and_restart();
    @(negedge clk);
    rst_n = 1'b0;
    repeat (2) begin
      @(posedge clk);
      #1;
      check_reset();
    end
    @(negedge clk);
    rst_n = 1'b1;
  endtask

  task automatic run_prefix(input string name, input int cycles);
    for (int cycle = 0; cycle < cycles; cycle++) begin
      @(posedge clk);
      #1;
      check_running(name, cycle);
    end
  endtask

  task automatic run_and_check(input string name);
    logic [15:0] previous;
    logic [15:0] current;
    int seen;
    previous = '0;
    seen = 0;
    for (int cycle = 0; cycle < RUN_CYCLES; cycle++) begin
      @(posedge clk);
      #1;
      check_running(name, cycle);
      current = {pins_out[1][1], pins_out[1][0]};
      if (current !== previous) begin
        if (seen >= expected_count)
          $fatal(1, "FAIL: %s has unexpected output %h", name, current);
        if (current !== expected_out[seen])
          $fatal(1, "FAIL: %s output %0d is %h, expected %h", name, seen, current,
                 expected_out[seen]);
        previous = current;
        seen++;
      end
    end
    if (seen != expected_count)
      $fatal(1, "FAIL: %s produced %0d outputs, expected %0d", name, seen, expected_count);
  endtask

  initial begin : main
    rst_n = 1'b0;
    imem_we = 1'b0;
    imem_addr = '0;
    imem_data = '0;
    seen_up = '0;
    seen_down = '0;
    expected_out[0] = '0;
    expected_out[1] = '0;
    expected_count = 0;

    // All-ones + 1 must give 64-bit zero with C=1; both branches use the returned flags.
    begin_program();
    emit(16'hC401);  // ldi r2, 1
    emit(16'h2682);  // sub zb, ram, r0, r2
    emit(16'hC201);  // ldi r1, 1
    emit(16'h0291);  // add ab, ram, r2, r1
    emit(16'h8208);  // jz 8
    emit(16'hC611);  // failure: Z was clear
    emit(16'h9600);
    emit(16'h8010);
    emit(16'h860C);  // jc 12
    emit(16'hC622);  // failure: C was clear
    emit(16'h9600);
    emit(16'h8010);
    emit(16'hC6A5);
    emit(16'h9600);
    emit(16'h8010);
    emit(NOP_WORD);
    emit(16'h8010);
    expected_count = 1;
    expected_out[0] = 16'h00A5;
    load_and_start();
    run_and_check("carry and zero flags");

    // The upper result is zero, but a nonzero lower result must clear the global Z flag.
    begin_program();
    emit(16'hC201);
    emit(16'h0248);
    emit(16'h8206);  // jz 6: failure
    emit(16'hC655);
    emit(16'h9600);
    emit(16'h8008);
    emit(16'hC6EE);
    emit(16'h9600);
    emit(16'h8008);
    expected_count = 1;
    expected_out[0] = 16'h0055;
    load_and_start();
    run_and_check("nonzero lower word");

    // A carry from low FFFFFFFF + 1 must produce high 1, low 0, and Z=0.
    begin_program();
    emit(16'hC401);
    emit(16'h2682);
    repeat (32) emit(16'h08D2);  // shr r2
    emit(16'hC201);
    emit(16'h0291);
    emit(16'h8228);  // jz 40: failure
    emit(16'h8628);  // jc 40: failure
    emit(16'h9200);  // out r1
    emit(16'h802B);
    emit(16'hC6EE);
    emit(16'h9600);
    emit(16'h802B);
    emit(16'h802B);
    expected_count = 1;
    expected_out[0] = 16'h0100;
    load_and_start();
    run_and_check("carry into high word");

    // F crosses up to bit 32 and then down to bit 31; OUT exposes the bytes after each leg.
    begin_program();
    emit(16'hC280);
    repeat (25) emit(16'h0909);  // shl r1
    emit(16'h0248);              // test r1 against zero
    emit(16'h8238);              // jz 56: failure
    emit(16'h9200);
    repeat (25) emit(16'h08C9);  // shr r1
    emit(16'h9200);
    emit(16'h803B);
    emit(16'hC6EE);
    emit(16'h9600);
    emit(16'h803B);
    emit(16'h803B);
    expected_count = 2;
    expected_out[0] = 16'h0100;
    expected_out[1] = 16'h0080;
    load_and_start();
    run_prefix("F shift before reset", 43);
    if ({pins_out[1][1], pins_out[1][0]} !== 16'h0100)
      $fatal(1, "FAIL: reset test must interrupt the running shift after its first output");
    reset_and_restart();
    run_and_check("F shifts after reset");

    // F stays zero while Q crosses both directions, then Q is copied to a public OUT register.
    begin_program();
    emit(16'hC280);
    emit(16'h0808);              // q = r1
    repeat (25) emit(16'h0907);  // shl q, with F = r0 = 0
    emit(16'h0482);              // r2 = q
    emit(16'h9400);
    repeat (25) emit(16'h08C7);  // shr q, with F = r0 = 0
    emit(16'h0482);
    emit(16'h9400);
    emit(16'h8038);
    expected_count = 2;
    expected_out[0] = 16'h0100;
    expected_out[1] = 16'h0080;
    load_and_start();
    run_and_check("Q shifts");

    if (seen_up !== 4'hF || seen_down !== 4'hF)
      $fatal(1, "FAIL: real programs did not exercise every edge signal: up=%h down=%h",
             seen_up, seen_down);
    $display("PASS");
    $finish;
  end
endmodule
