// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// End-to-end simulation of one Matriochki brick with the PDK SRAM behavioral model.
// The CPU shares SRAM with the eTPU, which is started by eFPGA external output 0.
module tb_br_brick;
  localparam int CFG_BITS = 176;
  localparam int LIMIT = 5000;
  localparam int IMEM_WORDS = 64;

  logic clk;
  logic rst_n;
  logic [7:0] pins_in;
  logic [7:0] pins_out;
  logic [5:0] pc;
  logic imem_we;
  logic [5:0] imem_addr;
  logic [15:0] imem_data;
  logic trap;
  logic [5:0] trap_pc;
  logic [15:0] trap_word;
  logic carry_hi_out;
  logic zero_hi_out;
  logic shl_hi_out_f;
  logic shl_hi_out_q;
  logic shr_lo_out_f;
  logic shr_lo_out_q;
  logic flag_c_lo_out;
  logic flag_z_lo_out;
  logic [3:0][7:0] ext_in;
  logic [3:0][7:0] ext_out;
  logic [3:0] cfg_shift;
  logic [3:0] cfg_in;
  logic [3:0] cfg_update;
  logic [3:0] etpu_busy;
  logic [3:0] etpu_done;

  wire _unused = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q,
                   shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out,
                   pc, trap_pc, trap_word, 1'b0};

  always #5 clk = ~clk;

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  br_brick dut (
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
      .carry_lo_in(1'b0),
      .carry_hi_out,
      .zero_lo_in(1'b1),
      .zero_hi_out,
      .shl_lo_in_f(1'b0),
      .shl_lo_in_q(1'b0),
      .shl_hi_out_f,
      .shl_hi_out_q,
      .shr_hi_in_f(1'b0),
      .shr_hi_in_q(1'b0),
      .shr_lo_out_f,
      .shr_lo_out_q,
      .flag_c_hi_in(1'b0),
      .flag_z_hi_in(1'b0),
      .flag_c_lo_out,
      .flag_z_lo_out,
      .ext_in,
      .ext_out,
      .cfg_shift,
      .cfg_in,
      .cfg_update,
      .etpu_busy,
      .etpu_done
  );

  int errors;
  int output_count;
  int done_count;
  int busy_cycles;
  logic [7:0] output_values [0:3];
  logic [7:0] last_output;

  initial begin
    clk = 1'b0;
    rst_n = 1'b0;
    pins_in = '0;
    imem_we = 1'b0;
    imem_addr = '0;
    imem_data = '0;
    ext_in = '0;
    cfg_shift = '0;
    cfg_in = '0;
    cfg_update = '0;
    errors = 0;
    output_count = 0;
    done_count = 0;
    busy_cycles = 0;
    last_output = '0;
  end

  always @(posedge clk) begin
    if (rst_n) begin
      if (etpu_done[0]) done_count <= done_count + 1;
      if (etpu_busy[0]) busy_cycles <= busy_cycles + 1;
      if (pins_out != last_output) begin
        last_output <= pins_out;
        if (output_count < 4) output_values[output_count] <= pins_out;
        output_count <= output_count + 1;
      end
    end
  end

  function automatic logic [15:0] prog_word(input int index);
    case (index)
      0: prog_word = 16'hC25A; // ldi r1, 5A
      1: prog_word = 16'hF900; // st r1, 0
      2: prog_word = 16'hF100; // ld r1, 0
      3: prog_word = 16'h9200; // out r1
      4: prog_word = 16'hC4C3; // ldi r2, C3
      5: prog_word = 16'hFA01; // st r2, 1
      6: prog_word = 16'hF201; // ld r2, 1
      7: prog_word = 16'h9400; // out r2
      8: prog_word = 16'hC202; // ldi r1, 2 (eTPU weight)
      9: prog_word = 16'hF900; // st r1, 0
      10: prog_word = 16'hC403; // ldi r2, 3 (eTPU stream)
      11: prog_word = 16'hFA01; // st r2, 1
      12: prog_word = 16'hCC77; // ldi r6, 77
      13: prog_word = 16'h9C00; // out r6
      14: prog_word = 16'hB800; // wait high, pin 0
      15: prog_word = 16'hF702; // ld r7, 2 (eTPU result)
      16: prog_word = 16'h9E00; // out r7
      17: prog_word = 16'h8011; // jmp 17
      default: prog_word = 16'hE000;
    endcase
  endfunction

  task automatic check(input bit ok, input string message);
    if (!ok) $fatal(1, "FAIL: %s", message);
  endtask

  task automatic reset_and_load;
    rst_n = 1'b0;
    for (int i = 0; i < IMEM_WORDS; i++) begin
      @(posedge clk);
      #1;
      imem_we = 1'b1;
      imem_addr = 6'(i);
      imem_data = prog_word(i);
    end
    @(posedge clk);
    #1;
    imem_we = 1'b0;
    rst_n = 1'b1;
  endtask

  task automatic load_config(input logic [CFG_BITS-1:0] config_word);
    cfg_shift[0] = 1'b1;
    for (int i = CFG_BITS - 1; i >= 0; i--) begin
      cfg_in[0] = config_word[i];
      @(posedge clk);
      #1;
    end
    cfg_shift[0] = 1'b0;
    cfg_update[0] = 1'b1;
    @(posedge clk);
    #1;
    cfg_update[0] = 1'b0;
  endtask

  task automatic wait_pins(input logic [7:0] value, output bit ok);
    ok = 1'b0;
    for (int i = 0; i < LIMIT && !ok; i++) begin
      @(posedge clk);
      #1;
      ok = pins_out == value;
    end
  endtask

  initial begin : main
    logic [CFG_BITS-1:0] config_word;
    bit ok;
    int cycles;

    config_word = '0;
    config_word[132] = 1'b1; // ext_out[0] selects ext_in[0]
    reset_and_load();
    load_config(config_word);
    check(ext_out[0] == 8'h00, "unasserted eFPGA input did not drive zero");

    wait_pins(8'h77, ok);
    check(ok, "CPU did not reach the eTPU setup marker");
    check(pins_out == 8'h77, "CPU marker output mismatch");

    ext_in[0][0] = 1'b1;
    #1;
    check(ext_out[0][0], "eFPGA did not route its input to the eTPU start output");
    cycles = 0;
    while (done_count == 0 && cycles < LIMIT) begin
      @(posedge clk);
      #1;
      cycles++;
    end
    check(done_count == 1, "eTPU did not complete exactly one job");
    check(busy_cycles > 0, "eTPU was never busy");

    pins_in[0] = 1'b1;
    wait_pins(8'h06, ok);
    check(ok, "CPU did not read the eTPU result back from shared SRAM");
    repeat (20) begin
      @(posedge clk);
      #1;
    end
    check(done_count == 1, "held eFPGA start output retriggered the eTPU");
    check(output_count == 4 && output_values[0] == 8'h5A && output_values[1] == 8'hC3 &&
          output_values[2] == 8'h77 && output_values[3] == 8'h06,
          $sformatf("CPU output sequence count=%0d, want 5A C3 77 06", output_count));
    check(!trap, "CPU trapped");

    if (errors == 0) begin
      $display("PASS");
    end else begin
      $fatal(1, "FAIL: %0d check(s) failed", errors);
    end
    $finish;
  end
endmodule
