// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

module pe_instruction_memory (
    input  logic        clk,
    input  logic        write_enable,
    input  logic [5:0]  write_address,
    input  logic [15:0] write_data,
    input  logic [5:0]  read_address,
    output logic [15:0] read_data
);
  localparam int BANK_WORDS = 8;
  localparam int BANK_COUNT = pe_pkg::IMEM_WORDS / BANK_WORDS;
  localparam int BANK_ADDRESS_BITS = $clog2(BANK_WORDS);
  localparam int BANK_SELECT_BITS = $clog2(BANK_COUNT);

  logic [BANK_COUNT-1:0][15:0] bank_data;

  for (genvar bank = 0; bank < BANK_COUNT; bank++) begin : g_bank
    pe_instruction_memory_bank #(
        .WORDS(BANK_WORDS)
    ) storage (
        .clk,
        .write_enable(write_enable &&
                      (write_address[BANK_ADDRESS_BITS+:BANK_SELECT_BITS] == BANK_SELECT_BITS'(bank))),
        .write_address(write_address[BANK_ADDRESS_BITS-1:0]),
        .write_data,
        .read_address(read_address[BANK_ADDRESS_BITS-1:0]),
        .read_data(bank_data[bank])
    );
  end

  assign read_data = bank_data[read_address[BANK_ADDRESS_BITS+:BANK_SELECT_BITS]];
endmodule
