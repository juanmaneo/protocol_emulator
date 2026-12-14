// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module veryl_prefix_leaf #(
    parameter int W = 8
) (
    input  logic [W-1:0] d,
    output logic [W-1:0] y
);
  assign y = d;
endmodule
