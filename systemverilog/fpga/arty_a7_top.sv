// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Arty A7 top level for one Matriochki brick (systemverilog/rtl/br_brick.sv). The command protocol and the output
// views are those of the Tiny Tapeout top (tiny_tapeout/src/tt_um_protocol_emulator.sv). Its byte
// stream arrives on USB-UART, and the brick's pins and outputs use the board's switches, buttons,
// LEDs and Pmod headers. The brick runs the program in IMEM. Its SPI demo drives JC, and the OLED
// shows that bus through arty_a7_spi_monitor and arty_a7_oled_spi_demo.
module arty_a7_top #(
    parameter int unsigned UART_CLKS_PER_BIT = 868,
    parameter int unsigned POWER_WAIT_CYCLES = 2_000_000,
    parameter int unsigned RESET_CYCLES = 300,
    parameter int unsigned RESET_RECOVERY_CYCLES = 300,
    parameter int unsigned CLEAR_WAIT_CYCLES = 500_000,
    parameter int unsigned VCC_WAIT_CYCLES = 2_500_000,
    parameter int unsigned DISPLAY_WAIT_CYCLES = 10_000_000,
    parameter int unsigned DEMO_SPI_HALF_PERIOD_CYCLES = 8,
    parameter int unsigned DEMO_REFRESH_WAIT_CYCLES = 8_000_000
) (
    input  logic       clk100,
    input  logic [3:0] btn,
    input  logic [3:0] sw,
    input  logic       uart_txd_in,
    output logic       uart_rxd_out,
    output logic [3:0] led,
    output logic [7:0] ja,
    output logic [7:0] jb,
    output logic [7:0] jd,
    output logic [3:0] jc,
    output logic [2:0] led0,
    output logic [2:0] led1,
    output logic [2:0] led2,
    output logic [2:0] led3
);
  localparam int DEBUG_PHASE_BIT = 26;

  // btn[0] goes through four flops. The power-up value holds reset after configuration, so a cold
  // start initialises without a button press. The attributes keep the synchroniser out of SRL
  // extraction. The power-up value is a declaration initial value on purpose, so it is not a reset.
  /* verilator lint_off PROCASSINIT */
  (* async_reg = "true", keep = "true" *) logic [3:0] reset_pipe = '1;
  /* verilator lint_on PROCASSINIT */
  logic reset;

  // {sw[3], btn[3:1], sw[2:0]} through two flops. sw[3] is the load switch.
  logic [6:0] inputs_meta;
  logic [6:0] inputs_sync;
  logic       load;
  logic       brick_rst_n;
  logic       monitor_enable;
  logic       program_loaded;
  logic [DEBUG_PHASE_BIT:0] debug_count;

  logic       uart_valid;
  logic [7:0] uart_data;
  logic       imem_we;
  logic [5:0] imem_addr;
  logic [15:0] imem_data;
  logic [3:0] cfg_shift;
  logic       cfg_bit;
  logic [3:0] cfg_update;
  logic [3:0] out_sel;

  logic [7:0] pins_in;
  logic [7:0] pins_out;
  logic [5:0] pc;
  logic       trap;
  logic [5:0] trap_pc;
  logic [15:0] trap_word;
  logic [3:0][7:0] ext_out;
  logic [3:0] etpu_busy;
  logic [3:0] etpu_done;
  logic [15:0][7:0] view;

  logic [7:0] spi_in;
  logic [927:0] trace_bus;
  logic       trace_valid;

  logic       oled_init_done;
  logic [5:0] oled_init_pins;
  logic       oled_demo_started;
  logic [5:0] oled_demo_pins;
  logic [5:0] oled_pins;

  // Link ports of the single brick are unused: the link inputs take their single-CPU values.
  logic        carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q;
  logic        flag_c_lo_out, flag_z_lo_out;
  wire  _unused_link = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f,
                         shr_lo_out_q, flag_c_lo_out, flag_z_lo_out, 1'b0};

  always_ff @(posedge clk100) reset_pipe <= {reset_pipe[2:0], btn[0]};
  assign reset = reset_pipe[3];

  always_ff @(posedge clk100) begin
    inputs_meta <= {sw[3], btn[3:1], sw[2:0]};
    inputs_sync <= inputs_meta;
  end
  assign load = inputs_sync[6];

  // While load is high the brick is in reset and takes its program. It also stays in reset until a
  // complete current IMEM image has been loaded, because docs/isa.md requires all 64 words before
  // a hardware brick runs. An aborted replacement invalidates the old image. The SPI monitor and
  // the OLED stream follow the brick.
  assign brick_rst_n = !reset && !load && program_loaded;
  assign monitor_enable = brick_rst_n;

  always_ff @(posedge clk100) begin
    if (reset) debug_count <= '0;
    else debug_count <= debug_count + 1'b1;
  end

  arty_a7_uart_rx #(
      .CLKS_PER_BIT(UART_CLKS_PER_BIT)
  ) uart (
      .clk  (clk100),
      .rst_n(!reset),
      .rx   (uart_txd_in),
      .valid(uart_valid),
      .data (uart_data)
  );

  arty_a7_brick_loader loader (
      .clk         (clk100),
      .rst_n       (!reset),
      .load        (load),
      .byte_valid  (uart_valid),
      .byte_data   (uart_data),
      .imem_we,
      .imem_addr,
      .imem_data,
      .cfg_shift,
      .cfg_bit,
      .cfg_update,
      .out_sel,
      .program_loaded
  );

  // The pins are the switches and buttons, and the bit 7 MISO of the SPI demo's slave.
  assign pins_in = {spi_in[7], 1'b0, inputs_sync[5:0]};

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  br_brick brick (
      .clk      (clk100),
      .rst_n    (brick_rst_n),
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
      .carry_lo_in  (1'b0),
      .carry_hi_out,
      .zero_lo_in   (1'b1),
      .zero_hi_out,
      .shl_lo_in_f  (1'b0),
      .shl_lo_in_q  (1'b0),
      .shl_hi_out_f,
      .shl_hi_out_q,
      .shr_hi_in_f  (1'b0),
      .shr_hi_in_q  (1'b0),
      .shr_lo_out_f,
      .shr_lo_out_q,
      .flag_c_hi_in (1'b0),
      .flag_z_hi_in (1'b0),
      .flag_c_lo_out,
      .flag_z_lo_out,
      // Every eFPGA sees the pins. Only the chain that cfg_shift selects shifts, so cfg_in is shared.
      .ext_in       ({4{pins_in}}),
      .ext_out,
      .cfg_shift,
      .cfg_in       ({4{cfg_bit}}),
      .cfg_update,
      .etpu_busy,
      .etpu_done
  );

  // Output views, index = out_sel: 0 pins_out, 1-4 ext_out[0-3], 5 {etpu_busy, etpu_done},
  // 6 trap_pc, 7 trap_word[15:8], 8 trap_word[7:0], 9-15 zero. out_sel is 0 after reset.
  assign view = {{7{8'h00}}, trap_word[7:0], trap_word[15:8], {2'b00, trap_pc},
                 {etpu_busy, etpu_done}, ext_out, pins_out};

  arty_a7_spi_monitor spi_monitor (
      .clk        (clk100),
      .rst_n      (!reset),
      .enable     (monitor_enable),
      .spi_out    (pins_out[2:0]),
      .spi_in,
      .jc,
      .trace_bus,
      .trace_valid
  );

  arty_a7_oled_init #(
      .POWER_WAIT_CYCLES(POWER_WAIT_CYCLES),
      .RESET_CYCLES(RESET_CYCLES),
      .RESET_RECOVERY_CYCLES(RESET_RECOVERY_CYCLES),
      .CLEAR_WAIT_CYCLES(CLEAR_WAIT_CYCLES),
      .VCC_WAIT_CYCLES(VCC_WAIT_CYCLES),
      .DISPLAY_WAIT_CYCLES(DISPLAY_WAIT_CYCLES)
  ) oled_init (
      .clk  (clk100),
      .rst_n(!reset),
      .done (oled_init_done),
      .pins (oled_init_pins)
  );

  arty_a7_oled_spi_demo #(
      .HALF_PERIOD_CYCLES(DEMO_SPI_HALF_PERIOD_CYCLES),
      .REFRESH_WAIT_CYCLES(DEMO_REFRESH_WAIT_CYCLES)
  ) oled_demo (
      .clk      (clk100),
      .rst_n    (!reset),
      .start    (trace_valid && oled_init_done),
      .trace_bus(trace_bus),
      .started  (oled_demo_started),
      .pins     (oled_demo_pins)
  );

  assign oled_pins = oled_demo_started ? oled_demo_pins : oled_init_pins;
  assign jd[0] = oled_pins[2];  // pin 1: CS#
  assign jd[1] = oled_pins[0];  // pin 2: MOSI
  assign jd[2] = 1'b0;          // pin 3: unused
  assign jd[3] = oled_pins[1];  // pin 4: SCK
  assign jd[4] = oled_pins[3];  // pin 7: D/C#
  assign jd[5] = oled_pins[4];  // pin 8: RES#
  assign jd[6] = oled_pins[5];  // pin 9: VCCEN
  // PMODEN stays enabled, as in the verified OLED startup path.
  assign jd[7] = 1'b1;          // pin 10: PMODEN

  // JA shows the fetch PC and the trap flag, and JB shows the view selected by out_sel.
  assign ja = {1'b0, trap, pc};
  assign jb = view[out_sel];

  // LD4 is a clock heartbeat. LD5 says the OLED stream has started, LD6 that a program is loaded,
  // and LD7 that the brick has trapped.
  assign led = {trap, program_loaded, oled_demo_started, debug_count[DEBUG_PHASE_BIT]};

  // The UART is receive-only. Its idle level is high.
  assign uart_rxd_out = 1'b1;

  // The RGB channels lit when driven high on the board, so zero keeps them off.
  assign led0 = '0;
  assign led1 = '0;
  assign led2 = '0;
  assign led3 = '0;

  wire _unused = &{pins_out[7:3], spi_in[6:0], 1'b0};
endmodule
