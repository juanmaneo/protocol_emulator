// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module veryl_prefix #(
    parameter int N = 3
) (
    input  logic [3:0] d,
    input  logic [2:0] index,
    output logic [3:0] row,
    output logic [3:0] inverted,
    output logic [1:0] combined,
    output logic [7:0] echoed,
    output logic [7:0] fixed,
    output logic [7:0] mixed_echoed,
    output logic [3:0] parameter_bits,
    output logic signed [7:0] widened,
    output logic [3:0] hierarchy_value
);
  wire [3:0] rows [N:0][2];
  logic [7:0] prefix;
  for (genvar i = 0; i <= N; i++) begin : g_row
    assign rows[i][0] = d ^ 4'(i);
    assign rows[i][1] = ~d ^ 4'(i);
  end
  assign row = rows[index][0];
  assign inverted = rows[index][1];
  assign prefix[0 +: 2] = d[1:0];
  for (genvar level = 0; level < 3; level++) begin : g_prefix
    assign prefix[(level+1)*2] = prefix[level*2] | prefix[level*2+1];
    assign prefix[(level+1)*2+1] = prefix[level*2] & prefix[level*2+1];
  end
  wire [1:0] result;
  assign result[0 +: 2] = prefix[6 +: 2];
  assign combined = result;
  wire [7:0] link;
  assign link[0 +: 4] = d;
  assign link[4 +: 4] = d;
  veryl_prefix_leaf u_leaf (.d(link), .y(echoed));
  wire [7:0] mixed_link;
  assign mixed_link[3:0] = d;
  veryl_prefix_leaf #(.W(4)) u_slice (.d(d), .y(mixed_link[7:4]));
  veryl_prefix_leaf u_mixed (.d(mixed_link), .y(mixed_echoed));
  wire [7:0] constant_link = 8'b10xz01zx;
  veryl_prefix_leaf u_constant (.d(constant_link), .y(fixed));
  assign parameter_bits = 4'(N);
  assign widened = $signed(d) >>> 1;
  if (N == 1) begin : g_one
    wire [3:0] probe = d;
    assign hierarchy_value = probe;
  end else if (N == 3) begin : g_three
    wire [3:0] probe = d;
    assign hierarchy_value = probe;
  end else begin : g_wrapper
    if (N == 5) begin : g_five
      wire [3:0] probe = d;
      assign hierarchy_value = probe;
    end else begin : g_other
      assign hierarchy_value = ~d;
    end
  end
endmodule
