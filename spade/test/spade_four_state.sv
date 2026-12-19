// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module spade_four_state (
    input  logic       control,
    input  logic [1:0] select,
    input  logic [1:0] data_a,
    input  logic [1:0] data_b,
    output logic [1:0] ternary_value,
    output logic [1:0] if_value,
    output logic [1:0] case_value,
    output logic       direct_value
);
  assign ternary_value = control ? data_a : data_b;
  assign direct_value = control;

  always_comb begin
    if_value = data_b;
    if (control) if_value = data_a;
  end

  always_comb begin
    case (select)
      2'd0: case_value = data_a;
      2'd1: case_value = ~data_a;
      default: case_value = data_b;
    endcase
  end
endmodule
