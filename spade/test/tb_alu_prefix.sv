// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_alu_prefix #(
  parameter bit CHECK_SPADE = 1'b1
);
  logic [2:0] fn;
  logic [3:0] r;
  logic [3:0] s;
  logic cin;
  logic [3:0] sv_f;
  logic sv_group_g;
  logic sv_group_p;
  logic [1:0] sv_zero_by_cin;
  logic sv_zero_sel;
  wire [8:0] spade_out;
  logic [3:0] effective_s;
  logic [4:0] sum_without_carry;
  logic [4:0] sum_with_carry;
  logic [4:0] sum_with_one;
  logic [3:0] expected_f;
  logic expected_group_g;
  logic expected_group_p;
  logic [1:0] expected_zero_by_cin;
  logic expected_zero_sel;
  integer operation;
  integer operand_r;
  integer operand_s;
  integer carry_in;

  sv_pe_alu_slice sv_dut (
    .fn(fn), .r(r), .s(s), .cin(cin), .f(sv_f),
    .group_g(sv_group_g), .group_p(sv_group_p), .zero_by_cin(sv_zero_by_cin),
    .zero_sel_out(sv_zero_sel)
  );

  if (CHECK_SPADE) begin : g_spade
    \pe_alu_slice spade_dut (
      .alu_fn_i(fn), .r_i(r), .s_i(s), .cin_i(cin), .output__(spade_out)
    );
  end else begin : g_native_only
    assign spade_out = '0;
  end

  initial begin
    for (operation = 0; operation < 8; operation = operation + 1) begin
      for (operand_r = 0; operand_r < 16; operand_r = operand_r + 1) begin
        for (operand_s = 0; operand_s < 16; operand_s = operand_s + 1) begin
          for (carry_in = 0; carry_in < 2; carry_in = carry_in + 1) begin
            fn = 3'(operation);
            r = 4'(operand_r);
            s = 4'(operand_s);
            cin = 1'(carry_in);
            effective_s = (operation == 2 || operation == 3) ? ~s : s;
            sum_without_carry = {1'b0, r} + {1'b0, effective_s};
            sum_with_carry = sum_without_carry + {4'b0, cin};
            sum_with_one = sum_without_carry + 5'd1;
            expected_group_g = !fn[2] && sum_without_carry[4];
            expected_group_p = fn[2] || ((r ^ effective_s) == 4'hf);
            case (operation)
              0, 1, 2, 3: expected_f = sum_with_carry[3:0];
              4: expected_f = r & s;
              5: expected_f = r | s;
              6: expected_f = r ^ s;
              7: expected_f = r & ~s;
              default: $fatal(1, "FAIL: invalid ALU operation in stimulus");
            endcase
            expected_zero_by_cin = fn[2] ? {2{expected_f == 4'b0000}}
                : {sum_with_one[3:0] == 4'b0000, sum_without_carry[3:0] == 4'b0000};
            // The carry out when this slice's sum is zero: bit 3 of R | S_eff.
            expected_zero_sel = r[3] | effective_s[3];
            #1;
            if ({sv_f, sv_group_g, sv_group_p, sv_zero_by_cin, sv_zero_sel} !==
                {expected_f, expected_group_g, expected_group_p, expected_zero_by_cin,
                 expected_zero_sel}) begin
              $fatal(1, "FAIL: SV ALU result/prefix/zero candidates fn=%0d r=%0d s=%0d cin=%0d: expected=%b got=%b",
                operation, operand_r, operand_s, carry_in,
                {expected_f, expected_group_g, expected_group_p, expected_zero_by_cin,
                 expected_zero_sel},
                {sv_f, sv_group_g, sv_group_p, sv_zero_by_cin, sv_zero_sel});
            end
            if (CHECK_SPADE && spade_out !==
                {expected_f, expected_group_g, expected_group_p, expected_zero_by_cin,
                 expected_zero_sel}) begin
              $fatal(1, "FAIL: Spade ALU result/prefix/zero candidates fn=%0d r=%0d s=%0d cin=%0d: expected=%b got=%b",
                operation, operand_r, operand_s, carry_in,
                {expected_f, expected_group_g, expected_group_p, expected_zero_by_cin,
                 expected_zero_sel}, spade_out);
            end
            if ((cin ? sv_zero_by_cin[1] : sv_zero_by_cin[0]) !== (expected_f == 4'b0000) ||
                (CHECK_SPADE && (cin ? spade_out[2] : spade_out[1]) !== (expected_f == 4'b0000))) begin
              $fatal(1, "FAIL: ALU selected zero fn=%0d r=%0d s=%0d cin=%0d",
                operation, operand_r, operand_s, carry_in);
            end
            if (!fn[2] && expected_f == 4'b0000 && sv_zero_sel !== sum_with_carry[4]) begin
              $fatal(1, "FAIL: ALU zero select must equal the carry out of a zero sum fn=%0d r=%0d s=%0d cin=%0d",
                operation, operand_r, operand_s, carry_in);
            end
            if ((sv_group_g | (sv_group_p & cin)) !== (fn[2] ? cin : sum_with_carry[4]) ||
                (CHECK_SPADE && (spade_out[4] | (spade_out[3] & cin)) !==
                 (fn[2] ? cin : sum_with_carry[4]))) begin
              $fatal(1, "FAIL: ALU prefix terms must reconstruct the carry");
            end
          end
        end
      end
    end
    $display("PASS: all 4096 SystemVerilog ALU results, prefix terms, both zero candidates, selected zero and zero select match independent expectations");
    if (CHECK_SPADE)
      $display("PASS: all 4096 Spade ALU results, prefix terms, both zero candidates, selected zero and zero select match independent expectations");
    $display("PASS");
    $finish;
  end
endmodule
