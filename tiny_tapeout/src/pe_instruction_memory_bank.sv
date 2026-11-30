// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

module pe_instruction_memory_bank #(
    parameter int WORDS
) (
    input  logic                     clk,
    input  logic                     write_enable,
    input  logic [$clog2(WORDS)-1:0] write_address,
    input  logic [15:0]              write_data,
    input  logic [$clog2(WORDS)-1:0] read_address,
    output logic [15:0]              read_data
);
  logic [WORDS-1:0][15:0] words;

  for (genvar address = 0; address < WORDS; address++) begin : g_word
    always_ff @(posedge clk) begin
      if (write_enable && write_address == $clog2(WORDS)'(address)) words[address] <= write_data;
    end
  end

  assign read_data = words[read_address];
endmodule
