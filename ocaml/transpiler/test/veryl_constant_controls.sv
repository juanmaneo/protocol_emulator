// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module veryl_constant_controls #(
    parameter int W = 8,
    parameter int REGISTERED = 0
) (
    input  logic         clk,
    input  logic [W-1:0] data,
    output logic         scalar,
    output logic [W-1:0] zero_word,
    output logic [W-1:0] ones_word,
    output logic [W-1:0] unknown_word,
    output logic [W-1:0] highz_word,
    output logic [W+3:0] extended,
    output logic [W-1:0] forwarded,
    output logic [W-1:0] initialized
);
  logic signed [W-1:0] signed_word;
  logic [W-1:0] child_data;
  wire [W-1:0] constant_wire = '1;

  if (REGISTERED) begin : g_registered
    always_ff @(posedge clk) begin
      scalar <= data[0];
      zero_word <= data;
      ones_word <= ~data;
      unknown_word <= data;
      highz_word <= data;
      signed_word <= data;
      child_data <= data;
    end
  end else begin : g_constant
    assign scalar = 1'b0;
    assign zero_word = '0;
    assign ones_word = '1;
    assign unknown_word = 'x;
    assign highz_word = 'z;
    assign signed_word = -2;
    assign child_data = '1;
  end
  assign extended = signed_word;
  assign initialized = constant_wire;
  veryl_prefix_leaf #(.W(W)) child (.d(child_data), .y(forwarded));
endmodule
