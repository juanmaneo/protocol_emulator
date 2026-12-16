// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Runs one program on the core and prints the trace in the Rust CLI format:
//   <cycle> <pc> <pins_out>
// On an illegal instruction it prints the same diagnostic as the Rust CLI to stderr and
// stops, without a trace line for the trap cycle.
//
// Plusargs: +HEX=<program> (one word per line, comments removed)
//           +CYCLES=<n>    (default 200)
//           +PINS=<hex>    (constant pins_in, default 00)
module tb_protocol_emulator;
  import pe_pkg::*;

  localparam int SLICES = 2;
  localparam int STDERR = 32'h8000_0002;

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

  // Stand-alone core: no brick below or above, so the link takes its single-core values.
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q;
  logic flag_c_lo_out, flag_z_lo_out;
  wire  _unused_link = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f,
                         shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  // The Yosys netlist has no SLICES parameter, so NETLIST selects the instance without it.
`ifdef NETLIST
  protocol_emulator dut (
`else
  protocol_emulator #(
      .SLICES(SLICES)
  ) dut (
`endif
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

  // One uppercase hex digit as an ASCII byte. iverilog's %X prints lower case, and the
  // trace must match the Rust CLI byte for byte.
  function automatic logic [7:0] hex_digit(input logic [3:0] n);
    hex_digit = (n < 4'd10) ? (8'h30 + {4'b0, n}) : (8'h37 + {4'b0, n});
  endfunction

  logic [15:0] prog [0:IMEM_WORDS-1];

  initial begin : run
    reg [8*256-1:0] hex_path;
    integer         cycles;
    integer         cyc;
    integer         i;
    integer         pins;

    if (!$value$plusargs("HEX=%s", hex_path)) begin
      $fatal(1, "FAIL: missing +HEX=<program>");
    end
    if (!$value$plusargs("CYCLES=%d", cycles)) cycles = 200;
    if ($value$plusargs("PINS=%h", pins)) pins_in = pins[7:0];

    for (i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
    $readmemh(hex_path, prog);

    // Load instruction memory one word per cycle while reset is held. Inputs change one
    // time unit after the rising edge, as they do for the trace below.
    for (i = 0; i < IMEM_WORDS; i++) begin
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

    for (cyc = 1; cyc <= cycles; cyc++) begin
      @(posedge clk);
      #1;
      if (trap) begin
        $fdisplay(STDERR,
                  "protocol_emulator: illegal instruction 0x%c%c%c%c at pc 0x%c%c",
                  hex_digit(trap_word[15:12]), hex_digit(trap_word[11:8]),
                  hex_digit(trap_word[7:4]), hex_digit(trap_word[3:0]),
                  hex_digit({2'b00, trap_pc[5:4]}), hex_digit(trap_pc[3:0]));
        $display("PASS");
        $finish_and_return(0);
      end
      $display("%0d %c%c %c%c", cyc, hex_digit({2'b00, pc[5:4]}), hex_digit(pc[3:0]),
               hex_digit(pins_out[7:4]), hex_digit(pins_out[3:0]));
    end
    $display("PASS");
    $finish_and_return(0);
  end
endmodule
