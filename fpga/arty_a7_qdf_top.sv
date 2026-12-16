// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Dedicated external-TT host image, not the internal-Brick/OLED demo.
module arty_a7_qdf_top (
    input  logic       clk100,
    input  logic       btn0,
    input  logic       uart_txd_in,
    output logic       uart_rxd_out,
    output logic [7:0] ja,
    inout  wire [7:0]  jb,
    output logic [1:0] jc
);
  // Configuration-time reset is intentional: a physical button is not required
  // to put the external device into reset before enabling any shared pin driver.
  /* verilator lint_off PROCASSINIT */
  (* ASYNC_REG = "TRUE" *) logic [3:0] reset_pipe = 4'b1111;
  /* verilator lint_on PROCASSINIT */
  logic tt_load;
  logic host_drive;
  logic host_select;
  logic host_step;
  logic host_mosi;
  always_ff @(posedge clk100) reset_pipe <= {reset_pipe[2:0], btn0};
  wire [7:0] jb_input;
  wire [7:0] jb_output = {3'b0, host_mosi, host_step, host_select, 1'b0, tt_load};
  wire [7:0] jb_disable = {3'b111, {3{!host_drive}}, 1'b1, 1'b0};
  for (genvar pin_index = 0; pin_index < 8; pin_index++) begin : host_pins
    IOBUF buffer_cell (.I(jb_output[pin_index]), .T(jb_disable[pin_index]),
                       .O(jb_input[pin_index]), .IO(jb[pin_index]));
  end
  arty_a7_qdf_bridge bridge (
      .clk(clk100), .rst_n(!(|reset_pipe)),
      .uart_rx(uart_txd_in), .uart_tx(uart_rxd_out),
      .tt_clk(jc[0]), .tt_rst_n(jc[1]), .tt_ui(ja), .tt_load,
      .host_drive, .host_select, .host_step, .host_mosi,
      .host_done(jb_input[5]), .host_miso(jb_input[6])
  );
  wire _unused = &{jb_input[7], jb_input[4:0], 1'b0};
endmodule
