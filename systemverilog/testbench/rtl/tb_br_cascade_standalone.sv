// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The standalone CPU with an edge adapter must match its original direct tie-offs.
module tb_br_cascade_standalone;
  import pe_pkg::*;

  logic clk;
  logic rst_n;
  logic imem_we;
  logic [5:0] imem_addr;
  logic [15:0] imem_data;
  logic [1:0][7:0] pins_out;
  logic [1:0][5:0] pc;
  logic [1:0] trap;
  logic [1:0][5:0] trap_pc;
  logic [1:0][15:0] trap_word;
  logic [1:0] mem_req_valid;
  logic [1:0] mem_req_write;
  logic [1:0][6:0] mem_req_addr;
  logic [1:0][31:0] mem_req_wdata;
  logic [1:0][3:0] brick_up;
  logic [1:0][3:0] brick_down;
  logic [1:0][3:0] brick_lo_in;
  logic [1:0][3:0] brick_hi_in;
  logic [3:0] lo_rx;
  logic [3:0] hi_rx;
  logic [3:0] lo_tx;
  logic [3:0] hi_tx;
  logic [15:0] program_words [0:IMEM_WORDS-1];
  int next_word;

  wire _unused = &{1'b0, mem_req_valid, mem_req_write, mem_req_addr, mem_req_wdata,
                   brick_up[0], brick_down[0]};

  initial begin
    clk = 1'b0;
    forever #5 clk = ~clk;
  end

  for (genvar index = 0; index < 2; index++) begin : g_cpu
    wire unused_cascade_ready_0;
    wire unused_cascade_trap_pending_0;
    wire [5:0] unused_cascade_trap_pc_0;
    wire [15:0] unused_cascade_trap_word_0;
    pe_cpu32 cpu (
        .clk,
        .rst_n,
        .pins_in       (8'b0),
        .pins_out      (pins_out[index]),
        .pc            (pc[index]),
        .imem_we,
        .imem_addr,
        .imem_data,
        .trap          (trap[index]),
        .trap_pc       (trap_pc[index]),
        .trap_word     (trap_word[index]),
        .cascade_advance(1'b1),
        .cascade_ready(unused_cascade_ready_0),
        .cascade_trap_pending(unused_cascade_trap_pending_0),
        .cascade_trap_pc(unused_cascade_trap_pc_0),
        .cascade_trap_word(unused_cascade_trap_word_0),
        .mem_req_valid (mem_req_valid[index]),
        .mem_req_write (mem_req_write[index]),
        .mem_req_addr  (mem_req_addr[index]),
        .mem_req_wdata (mem_req_wdata[index]),
        .mem_req_ready (1'b1),
        .mem_rsp_valid (1'b0),
        .mem_rsp_data  (32'b0),
        .carry_lo_in   (brick_lo_in[index][0]),
        .carry_hi_out  (brick_up[index][0]),
        .zero_lo_in    (brick_lo_in[index][1]),
        .zero_hi_out   (brick_up[index][1]),
        .shl_lo_in_f   (brick_lo_in[index][2]),
        .shl_lo_in_q   (brick_lo_in[index][3]),
        .shl_hi_out_f  (brick_up[index][2]),
        .shl_hi_out_q  (brick_up[index][3]),
        .shr_hi_in_f   (brick_hi_in[index][0]),
        .shr_hi_in_q   (brick_hi_in[index][1]),
        .shr_lo_out_f  (brick_down[index][0]),
        .shr_lo_out_q  (brick_down[index][1]),
        .flag_c_hi_in  (brick_hi_in[index][2]),
        .flag_z_hi_in  (brick_hi_in[index][3]),
        .flag_c_lo_out (brick_down[index][2]),
        .flag_z_lo_out (brick_down[index][3])
    );
  end

  assign brick_lo_in[0] = 4'b0010;
  assign brick_hi_in[0] = 4'b0000;

  br_cascade_edge edge_adapter (
      .carry_hi_out (brick_up[1][0]),
      .zero_hi_out  (brick_up[1][1]),
      .shl_hi_out_f (brick_up[1][2]),
      .shl_hi_out_q (brick_up[1][3]),
      .shr_lo_out_f (brick_down[1][0]),
      .shr_lo_out_q (brick_down[1][1]),
      .flag_c_lo_out(brick_down[1][2]),
      .flag_z_lo_out(brick_down[1][3]),
      .carry_lo_in  (brick_lo_in[1][0]),
      .zero_lo_in   (brick_lo_in[1][1]),
      .shl_lo_in_f  (brick_lo_in[1][2]),
      .shl_lo_in_q  (brick_lo_in[1][3]),
      .shr_hi_in_f  (brick_hi_in[1][0]),
      .shr_hi_in_q  (brick_hi_in[1][1]),
      .flag_c_hi_in (brick_hi_in[1][2]),
      .flag_z_hi_in (brick_hi_in[1][3]),
      .lo_rx,
      .lo_tx,
      .hi_rx,
      .hi_tx
  );

  task automatic check_ties();
    if (brick_lo_in[1] !== 4'b0010 || brick_hi_in[1] !== 4'b0000)
      $fatal(1, "FAIL: standalone CPU inputs must ignore both unused receive vectors");
    if (lo_tx !== 4'b0000 || hi_tx !== 4'b0000)
      $fatal(1, "FAIL: standalone edge transmit vectors must be low");
  endtask

  task automatic emit(input logic [15:0] word_value);
    if (next_word >= IMEM_WORDS) $fatal(1, "FAIL: program exceeds instruction memory");
    program_words[next_word] = word_value;
    next_word++;
  endtask

  task automatic check_reset();
    if (pc !== '0 || pins_out !== '0 || trap !== '0)
      $fatal(1, "FAIL: reset must clear both standalone CPUs");
    check_ties();
  endtask

  task automatic run_program();
    logic saw_success;
    saw_success = 1'b0;
    for (int cycle = 0; cycle < 160; cycle++) begin
      @(negedge clk);
      case (cycle % 4)
        0: begin lo_rx = 4'b1111; hi_rx = 4'b1111; end
        1: begin lo_rx = 4'b0000; hi_rx = 4'b0000; end
        2: begin lo_rx = 4'bxxxx; hi_rx = 4'bzzzz; end
        3: begin lo_rx = 4'bz1x0; hi_rx = 4'bx0z1; end
      endcase
      #1;
      check_ties();
      @(posedge clk);
      #1;
      check_ties();
      if (trap !== 2'b00)
        $fatal(1, "FAIL: standalone CPU trapped: pc=%h word=%h", trap_pc, trap_word);
      if (pc[0] !== pc[1] || pins_out[0] !== pins_out[1])
        $fatal(1, "FAIL: standalone adapter changed the trace at cycle %0d", cycle);
      if (pins_out[0] !== 8'h00 && pins_out[0] !== 8'h5A)
        $fatal(1, "FAIL: standalone shift/zero branch produced %h instead of 5a", pins_out[0]);
      if (pins_out[0] === 8'h5A) saw_success = 1'b1;
    end
    if (saw_success !== 1'b1)
      $fatal(1, "FAIL: standalone shift/zero branch did not reach its success output");
  endtask

  initial begin : main
    rst_n = 1'b0;
    imem_we = 1'b0;
    imem_addr = '0;
    imem_data = '0;
    lo_rx = 'x;
    hi_rx = 'z;
    next_word = 0;
    for (int word_index = 0; word_index < IMEM_WORDS; word_index++)
      program_words[word_index] = NOP_WORD;

    // A one shifted out of bit 31 is discarded in standalone mode.
    emit(16'hC280);
    repeat (25) emit(16'h0909);
    emit(16'h0248);
    emit(16'h8220);  // jz 32
    emit(16'hC6EE);
    emit(16'h9600);
    emit(16'h8022);
    emit(NOP_WORD);
    emit(16'hC65A);
    emit(16'h9600);
    emit(16'h8022);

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
    run_program();

    @(negedge clk);
    rst_n = 1'b0;
    @(posedge clk);
    #1;
    check_reset();
    @(negedge clk);
    rst_n = 1'b1;
    run_program();

    $display("PASS");
    $finish;
  end
endmodule
