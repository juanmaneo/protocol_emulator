// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// 8N1 UART receiver for the brick loader: one start bit, eight data bits LSB first, one stop bit,
// no parity and no flow control. valid pulses for one clock, with data, when a byte ends with a
// high stop bit. Each bit is sampled near its middle. The synchroniser and the start-edge check add
// about three clocks, so the sample lands a few clocks after the middle of the bit. That is why the
// testbench uses at least 16 clocks per bit. At 100 MHz and 115200 baud, CLKS_PER_BIT is 868.
module arty_a7_uart_rx #(
    parameter int unsigned CLKS_PER_BIT = 868
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       rx,
    output logic       valid,
    output logic [7:0] data
);
  localparam int unsigned HALF_BIT = CLKS_PER_BIT / 2;
  localparam int unsigned COUNT_WIDTH = $clog2(CLKS_PER_BIT);

  typedef enum logic [1:0] {IDLE, START, DATA, STOP} state_t;

  state_t state;
  logic [1:0] rx_pipe;
  logic rx_sync;
  logic [COUNT_WIDTH-1:0] clk_count;
  logic [2:0] bit_index;
  logic [7:0] shift;

  assign rx_sync = rx_pipe[1];

  always_ff @(posedge clk) rx_pipe <= {rx_pipe[0], rx};

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state <= IDLE;
      clk_count <= '0;
      bit_index <= '0;
      valid <= 1'b0;
      data <= '0;
    end else begin
      valid <= 1'b0;
      case (state)
        IDLE: begin
          clk_count <= '0;
          bit_index <= '0;
          if (!rx_sync) state <= START;
        end
        START: begin
          if (clk_count == COUNT_WIDTH'(HALF_BIT - 1)) begin
            clk_count <= '0;
            if (rx_sync) state <= IDLE;
            else state <= DATA;
          end else begin
            clk_count <= clk_count + 1'b1;
          end
        end
        DATA: begin
          if (clk_count == COUNT_WIDTH'(CLKS_PER_BIT - 1)) begin
            clk_count <= '0;
            shift <= {rx_sync, shift[7:1]};
            bit_index <= bit_index + 1'b1;
            if (bit_index == 3'd7) state <= STOP;
          end else begin
            clk_count <= clk_count + 1'b1;
          end
        end
        STOP: begin
          if (clk_count == COUNT_WIDTH'(CLKS_PER_BIT - 1)) begin
            valid <= rx_sync;
            data <= shift;
            state <= IDLE;
          end else begin
            clk_count <= clk_count + 1'b1;
          end
        end
      endcase
    end
  end
endmodule
