// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps
// File-driven extension of the canonical Veryl/RTL trace schema. Inputs are
// installed before an edge; outputs are captured after NBA settling at edge+1.
module tb_hardcaml_brick_trace;
  logic clk = 0;
  logic rst_n;
  logic [7:0] pins_in, pins_out;
  logic imem_we;
  logic [5:0] imem_addr, pc, trap_pc;
  logic [15:0] imem_data, trap_word;
  logic trap;
  logic [31:0] ext_in, ext_out;
  logic [3:0] cfg_shift, cfg_in, cfg_update, etpu_busy, etpu_done;
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q;
  logic shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out;
  wire [7:0] links = {carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q,
                      shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};

  br_brick dut (
    .clk, .rst_n, .pins_in, .pins_out, .pc, .imem_we, .imem_addr, .imem_data,
    .trap, .trap_pc, .trap_word,
    .carry_lo_in(1'b0), .carry_hi_out, .zero_lo_in(1'b1), .zero_hi_out,
    .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0), .shl_hi_out_f, .shl_hi_out_q,
    .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0), .shr_lo_out_f, .shr_lo_out_q,
    .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0), .flag_c_lo_out, .flag_z_lo_out,
    .ext_in, .ext_out, .cfg_shift, .cfg_in, .cfg_update, .etpu_busy, .etpu_done
  );
  always #5 clk = ~clk;

  initial begin : run
    string stimulus_path, trace_path;
    integer stimulus_fd, trace_fd, count, cycle;
    if (!$value$plusargs("STIMULUS=%s", stimulus_path) ||
        !$value$plusargs("TRACE=%s", trace_path))
      $fatal(1, "FAIL: need +STIMULUS and +TRACE");
    stimulus_fd = $fopen(stimulus_path, "r");
    trace_fd = $fopen(trace_path, "w");
    if (stimulus_fd == 0 || trace_fd == 0) $fatal(1, "FAIL: cannot open files");
    cycle = 0;
    count = $fscanf(stimulus_fd, "%b %b %b %b %b %b %b %b %b\n",
                    rst_n, pins_in, imem_we, imem_addr, imem_data,
                    ext_in, cfg_shift, cfg_in, cfg_update);
    while (count == 9) begin
      @(posedge clk);
      #1;
      cycle++;
      $fdisplay(trace_fd, "%0d %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b",
                cycle, rst_n, pins_in, imem_we, imem_addr, imem_data,
                ext_in, cfg_shift, cfg_in, cfg_update, pins_out, pc,
                trap, trap_pc, trap_word, links, ext_out, etpu_busy, etpu_done);
      @(negedge clk);
      count = $fscanf(stimulus_fd, "%b %b %b %b %b %b %b %b %b\n",
                      rst_n, pins_in, imem_we, imem_addr, imem_data,
                      ext_in, cfg_shift, cfg_in, cfg_update);
    end
    if (!$feof(stimulus_fd) || cycle == 0) $fatal(1, "FAIL: malformed or empty stimulus");
    $fdisplay(trace_fd, "END");
    $fclose(trace_fd);
    $fclose(stimulus_fd);
    $display("PASS");
    $finish;
  end
endmodule
