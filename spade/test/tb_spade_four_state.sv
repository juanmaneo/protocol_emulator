// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_four_state;
  logic clk = 1'b0;
  logic control;
  logic [1:0] select;
  logic [1:0] data_a;
  logic [1:0] data_b;
  wire [6:0] native_value;
  wire [6:0] translated_value;
  logic [1:0] expected_ternary;
  logic [1:0] expected_if;
  logic [1:0] expected_case;
  logic [1:0] bounded_ternary;
  logic [1:0] bounded_if;
  logic [1:0] bounded_case;
  logic [6:0] expected_value;
  logic [6:0] bounded_value;
  logic known_controls;
  integer known_checks = 0;
  integer not_fully_known_checks = 0;
  integer ternary_limitations = 0;
  integer if_limitations = 0;
  integer case_limitations = 0;
  integer direct_limitations = 0;

  always #5 clk = ~clk;

  reference_spade_four_state reference (
      .control,
      .select,
      .data_a,
      .data_b,
      .ternary_value(native_value[6:5]),
      .if_value(native_value[4:3]),
      .case_value(native_value[2:1]),
      .direct_value(native_value[0])
  );

  spade_four_state dut (
      .control_i(control),
      .select_i(select),
      .data_a_i(data_a),
      .data_b_i(data_b),
      .output__(translated_value)
  );

  function automatic logic digit(input integer value);
    case (value)
      0: digit = 1'b0;
      1: digit = 1'b1;
      2: digit = 1'bx;
      3: digit = 1'bz;
      default: $fatal(1, "FAIL: invalid four-state digit %0d", value);
    endcase
  endfunction

  initial begin
    for (integer trial = 0; trial < 1024; trial++) begin
      @(negedge clk);
      control = digit(trial % 4);
      select = {digit((trial / 4) % 4), digit((trial / 16) % 4)};
      data_a = 2'((trial / 64) % 4);
      data_b = 2'((trial / 256) % 4);

      // Independent SystemVerilog control-flow expectations. Case equality in
      // these known-condition ternaries models if/case selection exactly.
      expected_ternary = control ? data_a : data_b;
      expected_if = (control === 1'b1) ? data_a : data_b;
      expected_case = (select === 2'd0) ? data_a :
                      ((select === 2'd1) ? ~data_a : data_b);
      expected_value = {expected_ternary, expected_if, expected_case, control};

      // Characterize the current bounded IR lowering without endorsing it as
      // four-state equivalence: procedural if/case become ordinary muxes.
      bounded_ternary = control ? data_a : data_b;
      bounded_if = control ? data_a : data_b;
      bounded_case = (select == 2'd0) ? data_a :
                     ((select == 2'd1) ? ~data_a : data_b);
      bounded_value = {bounded_ternary, bounded_if, bounded_case, control};
      known_controls = ((control === 1'b0) || (control === 1'b1)) &&
                       !$isunknown(select);
      @(posedge clk);
      #1ps;

      if (native_value !== expected_value)
        $fatal(1, "FAIL: native four-state reference trial=%0d got=%b expected=%b",
               trial, native_value, expected_value);
      if (known_controls && translated_value !== native_value)
        $fatal(1, "FAIL: known-control Spade mismatch trial=%0d native=%b spade=%b",
               trial, native_value, translated_value);
      if (translated_value !== bounded_value)
        $fatal(1, "FAIL: uncharacterized Spade four-state result trial=%0d got=%b bounded=%b native=%b",
               trial, translated_value, bounded_value, native_value);

      if (known_controls) begin
        known_checks++;
      end else begin
        not_fully_known_checks++;
        if (native_value[6:5] !== translated_value[6:5]) begin
          ternary_limitations++;
          $display("EXPECTED LIMITATION: ternary trial=%0d control=%b native=%b spade=%b",
                   trial, control, native_value[6:5], translated_value[6:5]);
        end
        if (native_value[4:3] !== translated_value[4:3]) begin
          if_limitations++;
          $display("EXPECTED LIMITATION: procedural_if trial=%0d control=%b native=%b spade=%b",
                   trial, control, native_value[4:3], translated_value[4:3]);
        end
        if (native_value[2:1] !== translated_value[2:1]) begin
          case_limitations++;
          $display("EXPECTED LIMITATION: procedural_case trial=%0d select=%b native=%b spade=%b",
                   trial, select, native_value[2:1], translated_value[2:1]);
        end
        if (native_value[0] !== translated_value[0]) begin
          direct_limitations++;
          $display("EXPECTED LIMITATION: single-bit direct trial=%0d control=%b native=%b spade=%b",
                   trial, control, native_value[0], translated_value[0]);
        end
      end
    end

    if (known_checks != 128 || not_fully_known_checks != 896)
      $fatal(1, "FAIL: four-state coverage counted known=%0d not-fully-known=%0d",
             known_checks, not_fully_known_checks);
    if (if_limitations != 384 || case_limitations != 576 ||
        ternary_limitations != 0 || direct_limitations != 0)
      $fatal(1, "FAIL: unexpected limitation counts if=%0d case=%0d ternary=%0d direct=%0d",
             if_limitations, case_limitations, ternary_limitations, direct_limitations);
    $display("PASS: known-control comparisons=%0d not-fully-known-control characterizations=%0d",
             known_checks, not_fully_known_checks);
    $display("EXPECTED LIMITATION: procedural_if mismatches=%0d", if_limitations);
    $display("EXPECTED LIMITATION: procedural_case mismatches=%0d", case_limitations);
    $display("OBSERVED: ternary mismatches=%0d", ternary_limitations);
    $display("OBSERVED: single-bit direct mismatches=%0d", direct_limitations);
    $display("PASS");
    $finish;
  end
endmodule
