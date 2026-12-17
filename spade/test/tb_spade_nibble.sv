// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Full canonical nibble, known controls, public ports only; not CPU equivalence.
module tb_spade_nibble #(
    parameter bit HAS_IMM = 1'b1,
    parameter bit HAS_OPC = 1'b1
);
  logic clk = 0;
  logic rst_n = 0;
  logic run = 0;
  logic [2:0] fn = 0, src = 0, reg_a = 0, reg_b = 0, ctl_reg = 0, mem_rn = 0;
  logic exmem_wb_v = 0, memwb_v = 0;
  logic [2:0] exmem_wb_reg = 0, memwb_reg = 0, wb_sel = 0;
  logic [1:0] q_sel = 0;
  logic [3:0] imm = 0, mem_rsp = 0;
  logic carry_in = 0, zero_sel_in = 0, shl_in_f = 0, shl_in_q = 0, shr_in_f = 0, shr_in_q = 0;
  wire [51:0] native_value, translated_value;
  reference_pe_nibble #(.HAS_IMM(HAS_IMM), .HAS_OPC(HAS_OPC)) reference (
      .clk, .rst_n, .run, .fn, .src, .reg_a, .reg_b, .ctl_reg, .mem_rn,
      .exmem_wb_v, .exmem_wb_reg, .memwb_v, .memwb_reg, .wb_sel, .q_sel,
      .imm, .mem_rsp, .carry_in, .zero_sel_in, .shl_in_f, .shl_in_q, .shr_in_f, .shr_in_q,
      .carry_group_g(native_value[51]), .carry_group_p(native_value[50]),
      .zero_sel_out(native_value[49]), .result_zero(native_value[48]), .shl_out_f(native_value[47]),
      .shl_out_q(native_value[46]), .shr_out_f(native_value[45]),
      .shr_out_q(native_value[44]), .op_c(native_value[43:40]),
      .op_m(native_value[39:36]), .reg_view(native_value[35:4]), .q_view(native_value[3:0])
  );
  canonical_nibble dut (
      .clk_i(clk), .rst_n_i(rst_n), .run_i(run), .alu_fn_i(fn), .src_i(src),
      .reg_a_i(reg_a), .reg_b_i(reg_b), .ctl_reg_i(ctl_reg), .mem_rn_i(mem_rn),
      .exmem_wb_v_i(exmem_wb_v), .exmem_wb_reg_i(exmem_wb_reg),
      .memwb_v_i(memwb_v), .memwb_reg_i(memwb_reg), .wb_sel_i(wb_sel),
      .q_sel_i(q_sel), .imm_i(imm), .mem_rsp_i(mem_rsp), .carry_in_i(carry_in),
      .zero_sel_in_i(zero_sel_in),
      .shl_in_f_i(shl_in_f), .shl_in_q_i(shl_in_q),
      .shr_in_f_i(shr_in_f), .shr_in_q_i(shr_in_q), .output__(translated_value)
  );

  logic [3:0] registers [8];
  logic [3:0] model_q, model_ex, model_wb;
  logic [3:0] operand_a, operand_b, operand_c, operand_m, r, s, effective_s, f;
  logic [4:0] sum_without_carry;
  logic [3:0] next_wb, next_q;
  logic group_g, group_p, zero_sel_out, result_zero;
  logic [3:0] f_zero_sel;
  logic [51:0] expected_value;
  integer checks = 0;
  integer rng = 32'h42615;
  integer i;

  function automatic logic [3:0] read_register(input logic [2:0] address);
    if (exmem_wb_v && address == exmem_wb_reg) read_register = model_ex;
    else if (memwb_v && address == memwb_reg) read_register = model_wb;
    else read_register = registers[address];
  endfunction

  task automatic evaluate_model;
    operand_a = read_register(reg_a);
    operand_b = read_register(reg_b);
    operand_c = HAS_OPC ? read_register(ctl_reg) : 4'd0;
    operand_m = read_register(mem_rn);
    r = (src == 0 || src == 1) ? operand_a : 4'd0;
    case (src)
      0, 2: s = model_q;
      1, 3: s = operand_b;
      default: s = operand_a;
    endcase
    effective_s = fn[1] ? ~s : s;
    sum_without_carry = {1'b0, r} + {1'b0, effective_s};
    case (fn)
      0, 1, 2, 3: f = sum_without_carry[3:0] + {3'b0, carry_in};
      4: f = r & s;
      5: f = r | s;
      6: f = r ^ s;
      default: f = r & ~s;
    endcase
    // The zero flag uses the zero-chain select instead of carry_in.
    f_zero_sel = fn[2] ? f : sum_without_carry[3:0] + {3'b0, zero_sel_in};
    result_zero = (f_zero_sel == 0);
    zero_sel_out = r[3] | (fn[1] && !fn[2] ? ~s[3] : s[3]);
    group_g = !fn[2] && sum_without_carry[4];
    group_p = fn[2] || ((r ^ effective_s) == 4'hf);
    case (wb_sel)
      1: next_wb = f;
      2: next_wb = {shr_in_f, f[3:1]};
      3: next_wb = {f[2:0], shl_in_f};
      4: next_wb = HAS_IMM ? imm : 4'd0;
      5: next_wb = mem_rsp;
      default: next_wb = 0;
    endcase
    case (q_sel)
      1: next_q = f;
      2: next_q = {shr_in_q, model_q[3:1]};
      3: next_q = {model_q[2:0], shl_in_q};
      default: next_q = model_q;
    endcase
    expected_value = {group_g, group_p, zero_sel_out, result_zero, f[3], model_q[3], f[0],
                      model_q[0], operand_c, operand_m, 32'd0, model_q};
    for (integer word_index = 0; word_index < 8; word_index++)
      expected_value[4+word_index*4+:4] = registers[word_index];
  endtask

  task automatic compare;
    evaluate_model();
    checks++;
    if (translated_value !== expected_value || native_value !== expected_value)
      $fatal(1, "FAIL: full nibble mismatch check=%0d fn=%0d src=%0d expected=%h native=%h Spade=%h",
             checks, fn, src, expected_value, native_value, translated_value);
  endtask

  task automatic step;
    #1;
    compare();
    clk = 1;
    if (!rst_n) begin
      for (integer word_index = 0; word_index < 8; word_index++) registers[word_index] = 0;
      model_q = 0;
    end else if (run) begin
      if (memwb_v) registers[memwb_reg] = model_wb;
      model_q = next_q;
    end
    if (run) begin model_wb = model_ex; model_ex = next_wb; end
    #1;
    compare();
    clk = 0;
  endtask

  initial begin
    // Reset visible state before comparing; pipeline data has no reset by design.
    #1; clk = 1;
    for (integer word_index = 0; word_index < 8; word_index++) registers[word_index] = 0;
    model_q = 0;
    #1; clk = 0;
    run = 1;
    repeat (3) step();
    rst_n = 1;
    // Seed every register through the public two-stage writeback path.
    wb_sel = 5;
    for (i = 0; i < 8; i++) begin
      mem_rsp = 4'(i + 5);
      memwb_v = 0;
      repeat (2) step();
      memwb_reg = 3'(i);
      memwb_v = 1;
      step();
    end
    for (i = 0; i < 8192; i++) begin
      fn = 3'(i); src = 3'(i / 8); wb_sel = 3'(i / 64); q_sel = 2'(i / 512);
      reg_a = 3'($random(rng)); reg_b = 3'($random(rng));
      ctl_reg = 3'($random(rng)); mem_rn = 3'($random(rng));
      exmem_wb_v = 1'($random(rng)); memwb_v = 1'($random(rng));
      exmem_wb_reg = (i % 3 == 0) ? reg_a : 3'($random(rng));
      memwb_reg = (i % 3 == 0) ? reg_a : 3'($random(rng));
      imm = 4'($random(rng)); mem_rsp = 4'($random(rng));
      carry_in = 1'($random(rng)); zero_sel_in = 1'($random(rng)); shl_in_f = 1'($random(rng));
      shl_in_q = 1'($random(rng)); shr_in_f = 1'($random(rng)); shr_in_q = 1'($random(rng));
      run = (i % 7 != 0); rst_n = (i % 1021 != 0);
      step();
    end
    $display("full nibble HAS_IMM=%0d HAS_OPC=%0d checks=%0d", HAS_IMM, HAS_OPC, checks);
    $display("PASS");
    $finish;
  end
endmodule
