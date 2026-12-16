// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module arty_a7_qdf_uart_tx #(
    parameter int CLKS_PER_BIT = 868
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       send,
    input  logic [7:0] data,
    output logic       ready,
    output logic       tx
);
  logic [9:0] shift;
  logic [3:0] remaining;
  logic [$clog2(CLKS_PER_BIT)-1:0] count;
  assign ready = remaining == 0;
  assign tx = ready || shift[0];
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      shift <= '1;
      remaining <= 0;
      count <= 0;
    end else if (ready) begin
      if (send) begin
        shift <= {1'b1, data, 1'b0};
        remaining <= 10;
        count <= 0;
      end
    end else if (count == $clog2(CLKS_PER_BIT)'(CLKS_PER_BIT-1)) begin
      count <= 0;
      remaining <= remaining - 1'b1;
      shift <= {1'b1, shift[9:1]};
    end else count <= count + 1'b1;
  end
endmodule
