// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_alu_prefix;
  logic [2:0] fn;
  logic [3:0] r;
  logic [3:0] s;
  logic cin;
  logic [3:0] sv_f;
  logic sv_group_g;
  logic sv_group_p;
  wire [5:0] spade_out;
  logic [3:0] effective_s;
  logic [4:0] sum_without_carry;
  logic [4:0] sum_with_carry;
  logic [3:0] expected_f;
  logic expected_group_g;
  logic expected_group_p;
  integer operation;
  integer operand_r;
  integer operand_s;
  integer carry_in;

  sv_pe_alu_slice sv_dut (
    .fn(fn), .r(r), .s(s), .cin(cin), .f(sv_f),
    .group_g(sv_group_g), .group_p(sv_group_p)
  );

  \pe_alu_slice spade_dut (
    .alu_fn_i(fn), .r_i(r), .s_i(s), .cin_i(cin), .output__(spade_out)
  );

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
            #1;
            if (spade_out !== {sv_f, sv_group_g, sv_group_p}) begin
              $fatal(1, "FAIL: ALU mismatch fn=%0d r=%0d s=%0d cin=%0d: SV=%b Spade=%b",
                operation, operand_r, operand_s, carry_in,
                {sv_f, sv_group_g, sv_group_p}, spade_out);
            end
            if (spade_out !== {expected_f, expected_group_g, expected_group_p}) begin
              $fatal(1, "FAIL: ALU expected result fn=%0d r=%0d s=%0d cin=%0d: expected=%b got=%b",
                operation, operand_r, operand_s, carry_in,
                {expected_f, expected_group_g, expected_group_p}, spade_out);
            end
            if ((spade_out[1] | (spade_out[0] & cin)) !==
                (fn[2] ? cin : sum_with_carry[4])) begin
              $fatal(1, "FAIL: ALU prefix terms must reconstruct the carry");
            end
          end
        end
      end
    end
    $display("PASS: all 4096 Spade and SystemVerilog ALU results and prefix terms match independent expectations");
    $display("PASS");
    $finish;
  end
endmodule
