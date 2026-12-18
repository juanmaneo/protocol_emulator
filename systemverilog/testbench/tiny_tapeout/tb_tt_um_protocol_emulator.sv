// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Bench for the Tiny Tapeout top (one br_brick behind the command loader, see
// docs/info.md). Two modes:
//
// Trace mode (default). Loads a program with the IMEM command (header 00, then high byte and low
// byte of each word, one byte per clock) and prints the trace in the Rust CLI format:
// <cycle> <pc> <pins_out>. Cycle 1 is the first clock after load falls, with ui_in = PINS. The
// trace stops at the trap cycle, as the Rust CLI does, or after CYCLES cycles.
//   Plusargs: +HEX=<program> (one word per line, comments removed)
//             +CYCLES=<n>    (default 200)
//             +PINS=<hex>    (constant ui_in after loading, default 00)
//
// Self-test mode (+SELFTEST). Checks the loader's other commands through uo_out: the single eFPGA
// configuration and output routing, configuration retention across loads, ignored legacy lanes,
// an aborted configuration, output selection, a no-op header, and the trap_pc/trap_word views.
// Prints PASS, or FAIL lines. No other plusarg is read.
//
// Inputs change 1 time unit after a rising edge, and the checks sample at that point.
module tb_tt_um_protocol_emulator;
  localparam int IMEM_WORDS = 64;
  localparam int CFG_BITS = 176;
  localparam int CFG_BYTES = CFG_BITS / 8;
  // External output j of br_efpga is the 4-bit field at bit EXT_OUT_BASE + 4j (systemverilog/rtl/br_efpga.sv).
  localparam int EXT_OUT_BASE = 4 * 33;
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
  int          errors = 0;

  task automatic tick();
    @(posedge clk);
    #1;
  endtask

  task automatic send(input logic [7:0] b);
    ui_in = b;
    tick();
  endtask

  // IMEM command: header 00, then words 0 to 63 of prog, high byte first.
  task automatic send_imem();
    send(8'h00);
    for (int i = 0; i < IMEM_WORDS; i++) begin
      send(prog[i][15:8]);
      send(prog[i][7:0]);
    end
  endtask

  // eFPGA command for lane b: header 1b, then 22 bytes of c, bit 175 first, each held 8 clocks.
  // Only lane 0 is connected in the one-brick design; nbytes < CFG_BYTES aborts the chain.
  task automatic send_cfg(input logic [1:0] b, input logic [CFG_BITS-1:0] c, input int nbytes);
    send({6'b0001_00, b});
    for (int k = 0; k < nbytes; k++) begin
      repeat (8) send(c[CFG_BITS-1-8*k -: 8]);
    end
  endtask

  task automatic check(input bit ok, input string what);
    if (!ok) begin
      $fatal(1, "FAIL: %s", what);
    end
  endtask

  // Starts a load, sends out_sel = s, drops load with ui_in = pins.
  task automatic select(input logic [3:0] s, input logic [7:0] pins);
    uio_in[0] = 1'b1;
    send({4'h2, s});
    uio_in[0] = 1'b0;
    ui_in = pins;
  endtask

  // Steps the clock until trap or n cycles. ok is 0 on timeout.
  task automatic run_to_trap(input int n, output bit ok);
    ok = 1'b0;
    for (int i = 0; i < n && !ok; i++) begin
      tick();
      ok = uio_out[1];
    end
  endtask

  // eFPGA configuration routing external output j to external input e = map[4j +: 4], that is
  // to bus line e + 1.
  function automatic logic [CFG_BITS-1:0] route(input logic [31:0] map);
    route = '0;
    for (int j = 0; j < 8; j++) route[EXT_OUT_BASE + 4 * j +: 4] = map[4 * j +: 4] + 4'd1;
  endfunction

  function automatic logic [7:0] route_value(input logic [CFG_BITS-1:0] config_word,
                                                input logic [7:0] pins);
    route_value = '0;
    for (int j = 0; j < 8; j++) begin
      route_value[j] = pins[config_word[EXT_OUT_BASE + 4 * j +: 4] - 4'd1];
    end
  endfunction

  task automatic self_test();
    logic [CFG_BITS-1:0] straight;
    logic [CFG_BITS-1:0] reversed;
    bit                  ok;

    straight = route(32'h7654_3210);
    reversed = route(32'h0123_4567);
    check(straight == {48'h00_08_76_54_32_10, 128'd0}, "straight configuration differs from info.md");

    // Program: ldi r1, 5A; out r1; jmp 2.
    for (int i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
    prog[0] = 16'hC25A;
    prog[1] = 16'h9200;
    prog[2] = 16'h8002;

    // Configure the one physical eFPGA, select its output view, and check external routing.
    uio_in[0] = 1'b1;
    send_imem();
    send(8'hFF);
    send_cfg(2'd0, straight, CFG_BYTES);
    send(8'h21);
    check(uo_out == 8'h00, $sformatf("eFPGA output %h during load, want 00", uo_out));
    uio_in[0] = 1'b0;
    ui_in = 8'h01;
    tick();
    check(uo_out == route_value(straight, 8'h01),
          $sformatf("eFPGA output %h for 01, want %h", uo_out, route_value(straight, 8'h01)));
    // The eFPGA sees ui_in through one register, so a new input shows on the next clock.
    ui_in = 8'h35;
    #1;
    check(uo_out == route_value(straight, 8'h01),
          $sformatf("eFPGA output %h before the clock, want %h", uo_out, route_value(straight, 8'h01)));
    tick();
    check(uo_out == route_value(straight, 8'h35),
          $sformatf("eFPGA output %h for 35, want %h", uo_out, route_value(straight, 8'h35)));

    // Selecting lane 1 is retained by the legacy loader, but no second fabric exists.
    uio_in[0] = 1'b1;
    send_cfg(2'd1, reversed, CFG_BYTES);
    send(8'h21);
    uio_in[0] = 1'b0;
    ui_in = 8'hC3;
    tick();
    check(uo_out == route_value(straight, 8'hC3),
          $sformatf("legacy lane changed the single eFPGA output to %h", uo_out));

    // Views 2-4 are the reserved legacy eFPGA outputs; the only fabric is view 1.
    select(4'd2, 8'hFF);
    tick();
    check(uo_out == 8'h00, $sformatf("reserved eFPGA view 2 is %h, want 00", uo_out));
    select(4'd3, 8'hFF);
    tick();
    check(uo_out == 8'h00, $sformatf("reserved eFPGA view 3 is %h, want 00", uo_out));
    select(4'd4, 8'hFF);
    tick();
    check(uo_out == 8'h00, $sformatf("reserved eFPGA view 4 is %h, want 00", uo_out));
    select(4'd5, 8'h00);
    repeat (20) tick();
    check(uo_out == 8'h00, $sformatf("eTPU busy/done %h, want 00", uo_out));

    // Select 0 shows pins_out: the program drives 5A and loops.
    select(4'd0, 8'h00);
    repeat (20) tick();
    check(uo_out == 8'h5A, $sformatf("pins_out %h, want 5A", uo_out));
    check(!uio_out[1], "the CPU trapped");

    // An aborted lane-0 configuration clears the active configuration after reset is released.
    uio_in[0] = 1'b1;
    send(8'h20);
    send_cfg(2'd0, reversed, 5);
    send(8'h21);
    uio_in[0] = 1'b0;
    ui_in = 8'h01;
    tick();
    check(uo_out == 8'h00, $sformatf("eFPGA output %h after aborted configuration, want 00", uo_out));

    // Trap views: examples/trap.hex (ldi r3, 5; out r3; nop; nop; illegal 8E00 at pc 04).
    for (int i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
    prog[0] = 16'hC605;
    prog[1] = 16'h9600;
    prog[4] = 16'h8E00;
    uio_in[0] = 1'b1;
    send_imem();
    send(8'h26);
    uio_in[0] = 1'b0;
    ui_in = 8'h00;
    run_to_trap(50, ok);
    check(ok, "no trap");
    check(uo_out == 8'h04, $sformatf("trap_pc %h, want 04", uo_out));
    select(4'd7, 8'h00);
    run_to_trap(50, ok);
    check(ok && uo_out == 8'h8E, $sformatf("trap_word[15:8] %h, want 8E", uo_out));
    select(4'd8, 8'h00);
    run_to_trap(50, ok);
    check(ok && uo_out == 8'h00, $sformatf("trap_word[7:0] %h, want 00", uo_out));
    select(4'd0, 8'h00);
    run_to_trap(50, ok);
    check(ok && uo_out == 8'h05, $sformatf("pins_out %h at the trap, want 05", uo_out));
    select(4'd9, 8'h00);
    check(uo_out == 8'h00, $sformatf("out_sel 9 drives %h, want 00", uo_out));

    if (errors == 0) $display("PASS");
  endtask

  initial begin : run
    reg [8*256-1:0] hex_path;
    integer         cycles;
    integer         cyc;
    integer         i;
    integer         pins;
    logic     [5:0] pc;

    // Reset for one cycle; the load starts on the next one.
    tick();
    rst_n = 1'b1;

    if ($test$plusargs("SELFTEST")) begin
      self_test();
      $finish(0);
    end

    if (!$value$plusargs("HEX=%s", hex_path)) begin
      $fatal(1, "FAIL: missing +HEX=<program>");
    end
    if (!$value$plusargs("CYCLES=%d", cycles)) cycles = 200;
    if (!$value$plusargs("PINS=%h", pins)) pins = 0;

    for (i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
    $readmemh(hex_path, prog);

    uio_in[0] = 1'b1;
    send_imem();

    // Stop loading and drive the pins. The CPU starts with the next edge.
    uio_in[0] = 1'b0;
    ui_in = pins[7:0];

    for (cyc = 1; cyc <= cycles; cyc++) begin
      tick();
      if (uio_out[1]) $finish(0);
      pc = uio_out[7:2];
      $display("%0d %c%c %c%c", cyc, hex_digit({2'b00, pc[5:4]}), hex_digit(pc[3:0]),
               hex_digit(uo_out[7:4]), hex_digit(uo_out[3:0]));
    end
    $finish(0);
  end
endmodule
