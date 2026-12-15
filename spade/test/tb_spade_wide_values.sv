// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_wide_values;
  logic [127:0] data = 0;
  logic bit_value = 0;
  logic [1:0] select_value = 0;
  wire [4761:0] native_value, translated_value;
  logic [127:0] result;
  logic [4761:0] expected_value;
  integer rng = 32'h8764;
  integer i;
  reference_wide_values reference (
      .data, .bit_value, .select_value, .result(native_value[4761:4634]),
      .filled(native_value[4633:4506]), .repeated(native_value[4505:4378]),
      .joined(native_value[4377:4122]), .all_set(native_value[4121]),
      .equal_zero(native_value[4120]), .selected(native_value[4119:4104]),
      .extended(native_value[4103:4099]), .narrowed(native_value[4098:4097]),
      .single(native_value[4096]), .limit_value(native_value[4095:0])
  );
  wide_values dut (.data_i(data), .bit_value_i(bit_value),
      .select_value_i(select_value), .output__(translated_value));
  initial begin
    for (i = 0; i < 2048; i++) begin
      data = {$random(rng), $random(rng), $random(rng), $random(rng)};
      if (i % 5 == 0) data = '0;
      if (i % 5 == 1) data = '1;
      bit_value = 1'(i / 4);
      select_value = 2'(i);
      case (select_value)
        0: result = 0;
        1: result = '1;
        2: result = ~data;
        default: result = bit_value ? ~data : data;
      endcase
      expected_value = {result, {128{bit_value}}, {128{bit_value}}, data, data,
                        (&data), (data == 0), data[111:96], 1'b0, data[3:0],
                        data[1:0], data[0], {4096{bit_value}}};
      #1;
      if (native_value !== expected_value || translated_value !== expected_value)
        $fatal(1, "FAIL: wide values/process ordering mismatch check=%0d", i);
    end
    $display("wide values checks=2048 max_packed_width=4096");
    $display("PASS");
    $finish;
  end
endmodule
