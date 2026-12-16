// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps
// One deterministic single-brick program, compiled against RTL and generated Veryl SV.
module tb_brick_equivalence;
  localparam int CFG_BITS = 176;
  localparam int CYCLE_LIMIT = 600;
  localparam int IMEM_WORDS = 64;

  logic clk = 0;
  logic rst_n = 0;
  logic [7:0] pins_in = 0, pins_out;
  logic [5:0] pc, trap_pc;
  logic [15:0] trap_word;
  logic trap;
  logic imem_we = 0;
  logic [5:0] imem_addr = 0;
  logic [15:0] imem_data = 0;
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q;
  logic shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out;
  wire [7:0] links = {carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q,
                      shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};
  logic [31:0] ext_in = 0;
  logic [3:0][7:0] ext_out;
  logic [3:0] cfg_shift = 0, cfg_in = 0, cfg_update = 0;
  logic [3:0] etpu_busy, etpu_done;

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  br_brick dut (
    .clk, .rst_n, .pins_in, .pins_out, .pc, .imem_we, .imem_addr, .imem_data,
    .trap, .trap_pc, .trap_word,
    .cascade_advance(1'b1), .cascade_ready(unused_cascade_ready_0), .cascade_trap_pending(unused_cascade_trap_pending_0),
    .cascade_trap_pc(unused_cascade_trap_pc_0), .cascade_trap_word(unused_cascade_trap_word_0),
    .carry_lo_in(1'b0), .carry_hi_out, .zero_lo_in(1'b1), .zero_hi_out,
    .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0), .shl_hi_out_f, .shl_hi_out_q,
    .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0), .shr_lo_out_f, .shr_lo_out_q,
    .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0), .flag_c_lo_out, .flag_z_lo_out,
    .ext_in, .ext_out, .cfg_shift, .cfg_in, .cfg_update, .etpu_busy, .etpu_done
  );
  always #5 clk = ~clk;

  int cycle = 0, trace_fd = 0, output_count = 0, done_count = 0, busy_cycles = 0;

  string trace_path;
  logic [7:0] output_values [4];
  logic [7:0] last_output = 0;

  task automatic finish_trace;
    $fdisplay(trace_fd, "END");
    $fclose(trace_fd);
  endtask

  task automatic check(input bit ok, input string message);
    if (!ok) begin
      if (trace_fd != 0) finish_trace();
      $fatal(1, "FAIL: cycle %0d: %s", cycle, message);
    end
  endtask

  always @(posedge clk) begin
    if (rst_n) begin
      if (etpu_done[0]) done_count++;
      if (etpu_busy[0]) busy_cycles++;
      if (pins_out !== last_output) begin
        if (output_count < 4) output_values[output_count] = pins_out;
        output_count++;
        last_output = pins_out;
      end
    end
  end

  always @(posedge clk) begin
    #1;
    cycle++;
    if (cycle > CYCLE_LIMIT) $fatal(1, "cycle watchdog");
    $fdisplay(trace_fd, "%0d %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b",
      cycle, rst_n, pins_in, imem_we, imem_addr, imem_data, ext_in,
      cfg_shift, cfg_in, cfg_update, pins_out, pc, trap, trap_pc, trap_word,
      links, ext_out, etpu_busy, etpu_done);
    check((^{pins_out, pc, trap, trap_pc, trap_word, ext_out, etpu_busy, etpu_done}) !== 1'bx,
          "unknown reset-defined output");
    if (cycle > 75) check((^links) !== 1'bx, "unknown CPU link output after initialization");
  end

  task automatic tick;
    @(posedge clk);
    #2;
  endtask

  function automatic logic [15:0] prog_word(input int i);
    case (i)
      0: prog_word = 16'hC25A; // ldi r1, 5A
      1: prog_word = 16'hF900; // st r1, CPU word 0
      2: prog_word = 16'hF100; // ld r1, CPU word 0
      3: prog_word = 16'h9200; // out r1
      4: prog_word = 16'hC4C3; // ldi r2, C3
      5: prog_word = 16'hFA01; // st r2, CPU word 1
      6: prog_word = 16'hF201; // ld r2, CPU word 1
      7: prog_word = 16'h9400; // out r2
      8: prog_word = 16'hC202; // eTPU weight at SRAM word 0
      9: prog_word = 16'hF900;
      10: prog_word = 16'hC403; // eTPU activation at SRAM word 2
      11: prog_word = 16'hFA01;
      12: prog_word = 16'hCC77;
      13: prog_word = 16'h9C00; // setup marker
      14: prog_word = 16'hB800; // wait for start pin
      15: prog_word = 16'hF702; // read result at CPU word 2 (SRAM words 4-5)
      16: prog_word = 16'h9E00;
      17: prog_word = 16'h8011; // hold at the result output
      default: prog_word = 16'hE000;
    endcase
  endfunction

  task automatic load_config(input logic [CFG_BITS-1:0] config_word);
    cfg_shift[0] = 1;
    for (int i = CFG_BITS - 1; i >= 0; i--) begin
      cfg_in[0] = config_word[i];
      tick();
    end
    cfg_shift[0] = 0;
    cfg_update[0] = 1;
    tick();
    cfg_update[0] = 0;
  endtask

  initial begin : main
    logic [CFG_BITS-1:0] config_word;
    check($value$plusargs("TRACE=%s", trace_path), "missing +TRACE");
    trace_fd = $fopen(trace_path, "w");
    check(trace_fd != 0, "cannot open trace");

    repeat (2) tick();
    for (int i = 0; i < IMEM_WORDS; i++) begin
      imem_we = 1;
      imem_addr = 6'(i);
      imem_data = prog_word(i);
      tick();
    end
    imem_we = 0;
    rst_n = 1;

    config_word = '0;
    config_word[132] = 1; // eFPGA ext_out[0] selects ext_in[0]
    load_config(config_word);
    check(ext_out[0] === 8'h00, "unasserted eFPGA input did not drive zero");
    repeat (60) tick();
    check(pins_out === 8'h77, "CPU did not reach eTPU setup marker");
    check(output_count == 3 && output_values[0] === 8'h5A &&
          output_values[1] === 8'hC3 && output_values[2] === 8'h77,
          "CPU shared-SRAM load/store sequence mismatch");
    check(etpu_busy === 4'd0 && etpu_done === 4'd0, "eTPU started before eFPGA stimulus");

    ext_in[0] = 1;
    tick();
    check(ext_out[0][0] === 1'b1, "eFPGA did not route start input");
    repeat (99) tick();
    check(done_count == 1 && busy_cycles > 0, "eTPU did not complete one job");
    pins_in[0] = 1;
    repeat (70) tick();
    check(pins_out === 8'h06, "CPU did not read eTPU result from shared SRAM");
    repeat (20) tick();
    check(done_count == 1, "held-high eFPGA output retriggered eTPU");
    check(output_count == 4 && output_values[3] === 8'h06,
          "CPU output sequence must be 5A C3 77 06");
    check(!trap, "CPU trapped");

    finish_trace();
    $display("COVER cycles=%0d outputs=%0d busy=%0d done=%0d result=%02h",
      cycle, output_count, busy_cycles, done_count, pins_out);

    $display("PASS");
    $finish;
  end
endmodule
