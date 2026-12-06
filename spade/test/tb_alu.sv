// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb;
  logic [2:0] fn;
  logic [3:0] r;
  logic [3:0] s;
  logic cin;
  logic [3:0] sv_f;
  logic sv_cout;
  wire [4:0] spade_out;
  integer operation;
  integer operand_r;
  integer operand_s;
  integer carry_in;

  sv_pe_alu_slice sv_dut (
    .fn(fn), .r(r), .s(s), .cin(cin), .f(sv_f), .cout(sv_cout)
  );

  \pe_alu_slice spade_dut (
    .alu_fn_i(fn), .r_i(r), .s_i(s), .cin_i(cin), .output__(spade_out)
  );

  initial begin
    for (operation = 0; operation < 8; operation = operation + 1) begin
      for (operand_r = 0; operand_r < 16; operand_r = operand_r + 1) begin
        for (operand_s = 0; operand_s < 16; operand_s = operand_s + 1) begin
          for (carry_in = 0; carry_in < 2; carry_in = carry_in + 1) begin
            fn = operation;
            r = operand_r;
            s = operand_s;
            cin = carry_in;
            #1;
            if (spade_out[4:1] !== sv_f || spade_out[0] !== sv_cout) begin
              $display("Mismatch fn=%0d r=%0d s=%0d cin=%0d: SV=%h_%b Spade=%h",
                operation, operand_r, operand_s, carry_in, sv_f, sv_cout, spade_out);
              $fatal(1, "Spade ALU must match the SystemVerilog ALU");
            end
          end
        end
      end
    end
    $display("PASS: all 4096 Spade and SystemVerilog ALU input combinations match");
    $finish;
  end
endmodule
