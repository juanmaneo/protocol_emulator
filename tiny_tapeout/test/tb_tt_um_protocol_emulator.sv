// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Loads a program through the Tiny Tapeout loader (ui_in and uio_in[0], two cycles per word)
// and prints the trace in the Rust CLI format: <cycle> <pc> <pins_out>. The trace stops at
// the trap cycle, as the Rust CLI does, and stderr is not checked here.
//
// Plusargs: +HEX=<program> (one word per line, comments removed)
//           +CYCLES=<n>    (default 200)
//           +PINS=<hex>    (constant ui_in after loading, default 00)
module tb_tt_um_protocol_emulator;
  localparam int IMEM_WORDS = 64;
  localparam logic [15:0] NOP_WORD = 16'hE000;

  logic       clk = 1'b0;
  logic       rst_n = 1'b0;
  logic       ena = 1'b1;
  logic [7:0] ui_in = 8'h00;
  logic [7:0] uo_out;
  logic [7:0] uio_in = 8'h00;
  logic [7:0] uio_out;
  logic [7:0] uio_oe;

  tt_um_protocol_emulator dut (
      .clk    (clk),
      .rst_n  (rst_n),
      .ena    (ena),
      .ui_in  (ui_in),
      .uo_out (uo_out),
      .uio_in (uio_in),
      .uio_out(uio_out),
      .uio_oe (uio_oe)
  );

  always #5 clk = ~clk;

  // One uppercase hex digit as an ASCII byte, matching the Rust CLI.
  function automatic logic [7:0] hex_digit(input logic [3:0] n);
    hex_digit = (n < 4'd10) ? (8'h30 + {4'b0, n}) : (8'h37 + {4'b0, n});
  endfunction

  logic [15:0] prog[0:IMEM_WORDS-1];

  initial begin : run
    reg [8*256-1:0] hex_path;
    integer         cycles;
    integer         cyc;
    integer         i;
    integer         pins;
    logic     [5:0] pc;

    if (!$value$plusargs("HEX=%s", hex_path)) begin
      $display("tb_tt_um_protocol_emulator: missing +HEX=<program>");
      $finish(0);
    end
    if (!$value$plusargs("CYCLES=%d", cycles)) cycles = 200;
    if (!$value$plusargs("PINS=%h", pins)) pins = 0;

    for (i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
    $readmemh(hex_path, prog);

    // Reset for two cycles, then load: high byte, low byte, for each word.
    @(posedge clk);
    #1;
    rst_n = 1'b1;
    uio_in[0] = 1'b1;
    for (i = 0; i < IMEM_WORDS; i++) begin
      ui_in = prog[i][15:8];
      @(posedge clk);
      #1;
      ui_in = prog[i][7:0];
      @(posedge clk);
      #1;
    end

    // Stop loading and drive the pins. The core starts with the next edge.
    uio_in[0] = 1'b0;
    ui_in = pins[7:0];

    for (cyc = 1; cyc <= cycles; cyc++) begin
      @(posedge clk);
      #1;
      if (uio_out[1]) $finish(0);
      pc = uio_out[7:2];
      $display("%0d %c%c %c%c", cyc, hex_digit({2'b00, pc[5:4]}), hex_digit(pc[3:0]),
               hex_digit(uo_out[7:4]), hex_digit(uo_out[3:0]));
    end
    $finish(0);
  end
endmodule
