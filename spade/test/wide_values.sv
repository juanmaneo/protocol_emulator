// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module wide_values (
    input  logic [127:0] data,
    input  logic         bit_value,
    input  logic [1:0]   select_value,
    output logic [127:0] result,
    output logic [127:0] filled,
    output logic [127:0] repeated,
    output logic [255:0] joined,
    output logic         all_set,
    output logic         equal_zero,
    output logic [15:0]  selected,
    output logic [4:0]   extended,
    output logic [1:0]   narrowed,
    output logic         single,
    output logic [4095:0] limit_value
);
  wire [1:0][3:0][15:0] ranked = data;
  always_comb begin
    result = data;
    case (select_value)
      2'd0: result = '0;
      2'd1: result = '1;
      2'd2: result = ~result;
      default: result = result ^ {128{bit_value}};
    endcase
  end
  assign filled = bit_value ? '1 : '0;
  assign repeated = {128{bit_value}};
  assign joined = {ranked, data};
  assign all_set = &data;
  assign equal_zero = data == '0;
  assign selected = ranked[1][2];
  assign extended = 5'(data[3:0]);
  assign narrowed = 2'(data[3:0]);
  assign single = 1'(data[3:0]);
  assign limit_value = bit_value ? '1 : '0;
endmodule
