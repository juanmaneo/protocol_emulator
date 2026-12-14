// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module spade_packed_ports (
    input  logic [7:0][3:0] data,
    input  logic [59:0]     wide_data,
    input  logic [0:0][0:0] single_bit,
    output logic [7:0]      joined_words,
    output logic           equal_words,
    output logic [11:0]     repeated_slice,
    output logic [7:0][3:0] whole,
    output logic [3:0]      low_word,
    output logic [3:0]      high_word,
    output logic [11:0]     middle_words,
    output logic [2:0]      nested_slice,
    output logic [7:0]      wide_high,
    output logic [51:0]     wide_low,
    output logic           single_result
);
  wire [7:0][3:0] lanes = data;

  assign joined_words = {lanes[1], lanes[0]};
  assign equal_words = lanes[1] == lanes[0];
  assign repeated_slice = {3{wide_data[3:0]}};
  assign whole = lanes;
  assign low_word = lanes[0];
  assign high_word = lanes[7];
  assign middle_words = lanes[5:3];
  assign nested_slice = lanes[4][3:1];
  assign wide_high = wide_data[59:52];
  assign wide_low = wide_data[51:0];
  assign single_result = single_bit[0][0];
endmodule
