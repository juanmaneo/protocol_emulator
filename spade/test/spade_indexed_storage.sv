// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module spade_indexed_storage (
    input  logic       clk,
    input  logic       write_enable,
    input  logic [1:0] address,
    input  logic [7:0] data,
    output logic [7:0] word_value,
    output logic [3:0] selected,
    output logic       selected_bit
);
    logic [7:0] cells [4];

    always_ff @(posedge clk)
        if (write_enable) cells[address] <= data;

    assign word_value = cells[address];
    assign selected = cells[address][7-:4];
    assign selected_bit = cells[address][0+:1];
endmodule
