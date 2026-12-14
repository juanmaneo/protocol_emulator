// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_veryl_prefix;
  logic [3:0] d;
  logic [2:0] index;
  integer state;
  integer selected;
  integer digit;
  integer remaining;

  for (genvar n = 1; n <= 5; n = n + 2) begin : g_size
    wire [3:0] ref_row;
    wire [3:0] ref_inverted;
    wire [1:0] ref_combined;
    wire [7:0] ref_echoed;
    wire [3:0] dut_row;
    wire [3:0] dut_inverted;
    wire [1:0] dut_combined;
    wire [7:0] dut_echoed;
    wire [7:0] ref_mixed_echoed;
    wire [7:0] dut_mixed_echoed;
    wire [7:0] ref_fixed;
    wire [7:0] dut_fixed;
    wire [3:0] ref_parameter_bits;
    wire [3:0] dut_parameter_bits;
    wire signed [7:0] ref_widened;
    wire signed [7:0] dut_widened;
    wire [3:0] ref_hierarchy_value;
    wire [3:0] dut_hierarchy_value;
    wire [3:0] ref_probe;
    wire [3:0] dut_probe;
    wire signed [7:0] sign_extended = {{4{d[3]}}, d};
    wire [3:0] expected_row = (int'(index) <= n) ? d ^ 4'(index) : 4'bxxxx;
    wire [3:0] expected_inverted = (int'(index) <= n) ? ~d ^ 4'(index) : 4'bxxxx;
    wire [1:0] expected_combined = {&d[1:0], |d[1:0]};

    reference_prefix #(.N(n)) reference_dut (
        .d(d), .index(index), .row(ref_row), .inverted(ref_inverted),
        .combined(ref_combined), .echoed(ref_echoed), .fixed(ref_fixed),
        .mixed_echoed(ref_mixed_echoed),
        .parameter_bits(ref_parameter_bits), .widened(ref_widened),
        .hierarchy_value(ref_hierarchy_value)
    );
    veryl_prefix #(.N(n)) generated_dut (
        .d(d), .index(index), .row(dut_row), .inverted(dut_inverted),
        .combined(dut_combined), .echoed(dut_echoed), .fixed(dut_fixed),
        .mixed_echoed(dut_mixed_echoed),
        .parameter_bits(dut_parameter_bits), .widened(dut_widened),
        .hierarchy_value(dut_hierarchy_value)
    );
    if (n == 1) begin : g_one
      assign ref_probe = reference_dut.g_one.probe;
      assign dut_probe = generated_dut.g_one.probe;
    end else if (n == 3) begin : g_three
      assign ref_probe = reference_dut.g_three.probe;
      assign dut_probe = generated_dut.g_three.probe;
    end else begin : g_five
      assign ref_probe = reference_dut.g_wrapper.g_five.probe;
      assign dut_probe = generated_dut.g_wrapper.g_five.probe;
    end
    always @(d or index) begin
      #1;
      if ({dut_row, dut_inverted, dut_combined, dut_echoed} !==
          {ref_row, ref_inverted, ref_combined, ref_echoed})
        $fatal(1, "FAIL: Veryl/reference prefix N=%0d d=%b index=%0d", n, d, index);
      if ({dut_row, dut_inverted, dut_combined, dut_echoed} !==
          {expected_row, expected_inverted, expected_combined, d, d})
        $fatal(1, "FAIL: independent prefix expectation N=%0d d=%b index=%0d", n, d, index);
      if ({dut_mixed_echoed, ref_mixed_echoed} !== {4{d}})
        $fatal(1, "FAIL: mixed instance and continuous drivers N=%0d d=%b", n, d);
      if ({dut_fixed, dut_parameter_bits, dut_widened} !==
          {ref_fixed, ref_parameter_bits, ref_widened})
        $fatal(1, "FAIL: continuous value translation N=%0d d=%b", n, d);
      if ({dut_fixed, dut_parameter_bits, dut_widened} !==
          {8'b10xz01zx, 4'(n), (sign_extended >>> 1)})
        $fatal(1, "FAIL: constants or signed assignment context N=%0d d=%b", n, d);
      if ({dut_probe, ref_probe, dut_hierarchy_value, ref_hierarchy_value} !== {4{d}})
        $fatal(1, "FAIL: named branch hierarchy N=%0d d=%b", n, d);
    end
  end

  initial begin
    for (state = 0; state < 256; state = state + 1) begin
      remaining = state;
      for (digit = 0; digit < 4; digit = digit + 1) begin
        case (remaining % 4)
          0: d[digit] = 1'b0;
          1: d[digit] = 1'b1;
          2: d[digit] = 1'bx;
          3: d[digit] = 1'bz;
        endcase
        remaining = remaining / 4;
      end
      for (selected = 0; selected < 8; selected = selected + 1) begin
        index = 3'(selected);
        #2;
      end
    end
    $display("PASS: 6144 indexed-array and packed-prefix checks including X/Z and out-of-range reads");
    $display("PASS");
    $finish;
  end
endmodule
