// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Arty A7 top level: the protocol core demonstrates an SPI exchange on JC while the SSD1331 on JD
// displays the captured CS#, SCK, MOSI and MISO waveforms. OLED initialization remains independent
// of the core, so the protocol demo cannot interfere with the display's Mode-3 control bus.
module arty_a7_top #(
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
    input  logic       btn0,
    input  logic [3:0] sw,
    output logic [3:0] led,
    output logic [7:0] jd,
    output logic [3:0] jc,
    output logic [2:0] led0,
    output logic [2:0] led1,
    output logic [2:0] led2,
    output logic [2:0] led3
);
  localparam int DEBUG_PHASE_BIT = 26;

  // Hold reset through configuration and keep this CDC synchronizer out of SRL extraction.
  (* async_reg = "true", init = 4'b1111, keep = "true" *) logic [3:0] reset_pipe = '1;
  logic reset;
  logic [DEBUG_PHASE_BIT:0] debug_count;
  logic [6:0] load_count;
  logic loading;
  logic core_running;
  logic [15:0] rom_word;
  logic [7:0] pins_out;
  logic [7:0] spi_pins_in;
  logic [7:0] core_pins_in;
  logic [5:0] oled_init_pins;
  logic oled_init_done;
  logic [5:0] oled_demo_pins;
  logic [5:0] oled_pins;
  logic oled_demo_started;
  logic [927:0] trace_bus;
  logic trace_valid;
  logic [5:0] pc;
  logic trap;
  logic [5:0] trap_pc;
  logic [15:0] trap_word;

  // The demo has no memory (MEM_EN 0), and the core is stand-alone: its link takes the single-core
  // values, so the memory port and link outputs go to unused wires.
  logic        mem_req_valid;
  logic        mem_req_write;
  logic [6:0]  mem_req_addr;
  logic [31:0] mem_req_wdata;
  logic        carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q;
  logic        flag_c_lo_out, flag_z_lo_out;
  wire  _unused_core = &{mem_req_valid, mem_req_write, mem_req_addr, mem_req_wdata, carry_hi_out,
                         zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q,
                         flag_c_lo_out, flag_z_lo_out};

  always_ff @(posedge clk100) reset_pipe <= {reset_pipe[2:0], btn0};
  assign reset = reset_pipe[3];
  assign loading = !load_count[6];
  assign core_running = !reset && !loading && oled_init_done;
  assign core_pins_in = {spi_pins_in[7], 3'b000, sw};

  // The slow phase lets the four user LEDs show all six trap address bits without color decoding.
  always_ff @(posedge clk100) begin
    if (reset) debug_count <= '0;
    else debug_count <= debug_count + 1'b1;
  end

  // A held button keeps the count at zero, so releasing it loads the whole program again.
  always_ff @(posedge clk100) begin
    if (reset) load_count <= '0;
    else if (loading) load_count <= load_count + 7'd1;
  end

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

  spi_master_rom rom (
      .addr(load_count[5:0]),
      .word(rom_word)
  );

  protocol_emulator #(
      .SLICES(2),
      .MEM_EN(1'b0)
  ) core (
      .clk      (clk100),
      .rst_n    (core_running),
      .pins_in  (core_pins_in),
      .pins_out (pins_out),
      .pc       (pc),
      .imem_we  (loading),
      .imem_addr(load_count[5:0]),
      .imem_data(rom_word),
      .trap     (trap),
      .trap_pc  (trap_pc),
      .trap_word(trap_word),
      .mem_req_valid,
      .mem_req_write,
      .mem_req_addr,
      .mem_req_wdata,
      .mem_req_ready (1'b0),
      .mem_rsp_valid (1'b0),
      .mem_rsp_data  (32'd0),
      .carry_lo_in   (1'b0),
      .carry_hi_out,
      .zero_lo_in    (1'b1),
      .zero_hi_out,
      .shl_lo_in_f   (1'b0),
      .shl_lo_in_q   (1'b0),
      .shl_hi_out_f,
      .shl_hi_out_q,
      .shr_hi_in_f   (1'b0),
      .shr_hi_in_q   (1'b0),
      .shr_lo_out_f,
      .shr_lo_out_q,
      .flag_c_hi_in  (1'b0),
      .flag_z_hi_in  (1'b0),
      .flag_c_lo_out,
      .flag_z_lo_out
  );

  arty_a7_spi_monitor spi_monitor (
      .clk       (clk100),
      .rst_n     (!reset),
      .enable    (core_running),
      .spi_out   (pins_out[2:0]),
      .spi_in    (spi_pins_in),
      .jc        (jc),
      .trace_bus (trace_bus),
      .trace_valid(trace_valid)
  );

  arty_a7_oled_spi_demo #(
      .HALF_PERIOD_CYCLES(DEMO_SPI_HALF_PERIOD_CYCLES),
      .REFRESH_WAIT_CYCLES(DEMO_REFRESH_WAIT_CYCLES)
  ) oled_demo (
      .clk      (clk100),
      .rst_n    (!reset),
      .start    (trace_valid),
      .trace_bus(trace_bus),
      .started  (oled_demo_started),
      .pins     (oled_demo_pins)
  );

  // JD pin 3 remains a core debug probe until the core traps.
  assign oled_pins = oled_demo_started ? oled_demo_pins : oled_init_pins;
  assign jd[0] = oled_pins[2];  // pin 1: CS#
  assign jd[1] = oled_pins[0];  // pin 2: MOSI
  assign jd[2] = trap ? trap_word[0] : pc[0];  // pin 3: fetch-PC bit, then trapped-word bit
  assign jd[3] = oled_pins[1];  // pin 4: SCK
  assign jd[4] = oled_pins[3];  // pin 7: D/C#
  assign jd[5] = oled_pins[4];  // pin 8: RES#
  assign jd[6] = oled_pins[5];  // pin 9: VCCEN
  // PMODEN stays enabled, as in the verified OLED startup path.
  assign jd[7] = 1'b1;           // pin 10: PMODEN

  // LD4 is a clock heartbeat and LD5 marks the start of the OLED waveform stream. On a trap,
  // LD4 instead marks the address half and LD7..LD5 show its bits.
  assign led = !trap ? {2'b00, oled_demo_started, debug_count[DEBUG_PHASE_BIT]}
                     : debug_count[DEBUG_PHASE_BIT] ? {trap_pc[5:3], 1'b0}
                                                    : {trap_pc[2:0], 1'b1};

  // The RGB channels lit when driven high on the board, so zero keeps them off.
  assign led0 = '0;
  assign led1 = '0;
  assign led2 = '0;
  assign led3 = '0;

  wire _unused = &{pc, pins_out[7:3], spi_pins_in[6:0], trap_word, 1'b0};
endmodule
