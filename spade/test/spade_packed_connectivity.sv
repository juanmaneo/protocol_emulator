// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module spade_packed_connectivity (
    input  logic [11:0]       data,
    input  logic [3:0]        salt,
    output logic [2:0][3:0]   words,
    output logic [7:0]        upper,
    output logic [5:0]        joined,
    output logic [11:0]       repeated,
    output logic              same,
    output logic [0:0][3:0]   single,
    output logic [1:0][3:0]   fills,
    output logic [59:0]       boundary,
    output logic              edge_bit,
    output logic [2:0]        selected
);
    localparam int SLICE_WIDTH = 3;
    wire [1:0][3:0] lanes;

    assign words[0] = data[0+:4];
    assign words[2] = words[1] ^ salt;
    assign words[1] = words[0] | salt;
    assign upper = words[2-:2];
    assign joined = {data[0+:SLICE_WIDTH], data[11-:SLICE_WIDTH]};
    assign repeated = {4{data[0+:SLICE_WIDTH]}};
    assign same = data[0+:SLICE_WIDTH] == data[2+:SLICE_WIDTH];
    assign single[0] = '1;
    assign lanes[0] = '0;
    assign lanes[1] = '1;
    assign fills = lanes;
    assign boundary = {5{data}};
    assign edge_bit = boundary[59-:1];
    assign selected = words[2][3-:SLICE_WIDTH];
endmodule
