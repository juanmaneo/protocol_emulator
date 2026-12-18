// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Port-only blackbox of the hardened pe_nibble macro (scripts/librelane/tt_pe_nibble.json), used as
// the LibreLane "vh" view (linter and synthesis). Ports match systemverilog/rtl/pe_nibble.sv with
// both parameters at their defaults, which is how protocol_emulator instantiates every nibble.
(* blackbox *)
module pe_nibble (
    input  wire        clk,
    input  wire        rst_n,
    input  wire        run,
    input  wire [2:0]  fn,
    input  wire [2:0]  src,
    input  wire [2:0]  reg_a,
    input  wire [2:0]  reg_b,
    input  wire [2:0]  ctl_reg,
    input  wire [2:0]  mem_rn,
    input  wire        exmem_wb_v,
    input  wire [2:0]  exmem_wb_reg,
    input  wire        memwb_v,
    input  wire [2:0]  memwb_reg,
    input  wire [2:0]  wb_sel,
    input  wire [1:0]  q_sel,
    input  wire [3:0]  imm,
    input  wire [3:0]  mem_rsp,
    input  wire        carry_in,
    output wire        carry_group_g,
    output wire        carry_group_p,
    input  wire        zero_sel_in,
    output wire        zero_sel_out,
    output wire        result_zero,
    input  wire        shl_in_f,
    input  wire        shl_in_q,
    output wire        shl_out_f,
    output wire        shl_out_q,
    input  wire        shr_in_f,
    input  wire        shr_in_q,
    output wire        shr_out_f,
    output wire        shr_out_q,
    output wire [3:0]  op_c,
    output wire [3:0]  op_m,
    output wire [31:0] reg_view,
    output wire [3:0]  q_view
);
endmodule
