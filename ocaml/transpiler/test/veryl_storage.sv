// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module veryl_storage #(
    parameter int DEPTH = 4
) (
    input  logic       clk,
    input  logic       write_enable,
    input  logic [1:0] address,
    input  logic [7:0] data,
    output logic [7:0] ascending,
    output logic [7:0] descending,
    output logic [7:0] ascending_old,
    output logic [7:0] descending_old
);
  logic [7:0] up [0:DEPTH-1];
  logic [7:0] down [DEPTH-1:0];
  always_ff @(posedge clk) begin
    if (write_enable) begin
      up[address] <= data;
      down[address] <= data;
      ascending_old <= up[address];
      descending_old <= down[address];
    end
  end
  assign ascending = up[address];
  assign descending = down[address];
endmodule
