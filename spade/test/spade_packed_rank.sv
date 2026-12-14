// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module spade_packed_rank (
    input  logic       clk,
    input  logic       write_enable,
    input  logic       address,
    input  logic [0:0] data,
    output logic       scalar_word,
    output logic       vector_bit,
    output logic       vector_slice,
    output logic       array_bit,
    output logic       array_slice
);
  logic scalar_cells [2];
  logic [0:0] vector_cells [2];

  always_ff @(posedge clk) begin
    if (write_enable) begin
      scalar_cells[address] <= data;
      vector_cells[address] <= data;
    end
  end

  assign scalar_word = scalar_cells[address];
  assign vector_bit = data[0];
  assign vector_slice = data[0:0];
  assign array_bit = vector_cells[address][0];
  assign array_slice = vector_cells[address][0:0];
endmodule
