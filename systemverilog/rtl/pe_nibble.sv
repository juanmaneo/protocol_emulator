// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One 4-bit CPU (level 0 of docs/architecture.md): four bits of the datapath. It holds its 8 x 4-bit
// register file, Q, the operand reads with their forwarding, the 4-bit ALU slice and the write-back
// latches, so none of them crosses the nibble link. Control (decoder, PC, pipeline, flags, DLY and
// the instruction memory) stays in protocol_emulator, which gives every nibble the same selects.
//
// A nibble reproduces, cycle for cycle, what its four bits did in the single-block datapath. It is
// a datapath slice, not a CPU that runs a program alone.
//
// Nibble link, the wires between two neighbouring nibbles:
//   carry_in, carry_out     carry ripples up; carry_out is the carry out of bit 3.
//   zero_sel_in, zero_sel_out   the carry this nibble would receive if every lower nibble's
//                           result were zero (r | s_inv of the bit below). It selects the zero
//                           candidate without waiting for the real carry; see pe_alu_slice.
//   zero_in, zero_out       zero_out is zero_in AND this nibble's result is all zero.
//   shl_in_*, shl_out_*     SHL moves bits up: shl_out_* is bit 3 of the result (F or Q), and the
//                           nibble above takes it as its shl_in_*.
//   shr_in_*, shr_out_*     SHR moves bits down: shr_out_* is bit 0, and the nibble below takes it as
//                           its shr_in_*.
// HAS_IMM says whether this nibble takes its bits of the IN or LDI value, and HAS_OPC whether it
// drives its bits of the OUT register. protocol_emulator keeps both set on every nibble, so one hard
// macro serves all of them; clearing them trims a stand-alone slice.
module pe_nibble #(
    parameter bit HAS_IMM = 1'b1,
    parameter bit HAS_OPC = 1'b1
) (
    input  logic                              clk,
    input  logic                              rst_n,
    input  logic                              run,        // the core has not trapped
    input  logic [2:0]                        fn,
    input  logic [2:0]                        src,
    input  logic [2:0]                        reg_a,
    input  logic [2:0]                        reg_b,
    input  logic [2:0]                        ctl_reg,
    input  logic [2:0]                        mem_rn,
    input  logic                              exmem_wb_v,
    input  logic [2:0]                        exmem_wb_reg,
    input  logic                              memwb_v,
    input  logic [2:0]                        memwb_reg,
    input  logic [2:0]                        wb_sel,     // pe_pkg::WB_*
    input  logic [1:0]                        q_sel,      // pe_pkg::Q_*
    input  logic [3:0]                        imm,        // this nibble's bits of the IN or LDI value
    input  logic [3:0]                        mem_rsp,    // this nibble's bits of the load data
    input  logic                              carry_in,
    output logic                              carry_group_g,
    output logic                              carry_group_p,
    input  logic                              zero_sel_in,
    output logic                              zero_sel_out,
    output logic                              result_zero,
    input  logic                              shl_in_f,
    input  logic                              shl_in_q,
    output logic                              shl_out_f,
    output logic                              shl_out_q,
    input  logic                              shr_in_f,
    input  logic                              shr_in_q,
    output logic                              shr_out_f,
    output logic                              shr_out_q,
    output logic [3:0]                        op_c,       // OUT register bits, forwarded
    output logic [3:0]                        op_m,       // store data bits (Rn), forwarded
    output logic [pe_pkg::NUM_REGS-1:0][3:0]  reg_view,
    output logic [3:0]                        q_view
);
  logic [pe_pkg::NUM_REGS-1:0][3:0] regs;
  logic [pe_pkg::NUM_REGS-1:0][3:0] rf_wb;
  logic [3:0]                       q;
  logic [3:0]                       q_next;
  logic [3:0]                       exmem_wb_val;
  logic [3:0]                       memwb_val;
  logic [3:0]                       op_a;
  logic [3:0]                       op_b;
  logic [3:0]                       alu_r;
  logic [3:0]                       alu_s;
  logic [3:0]                       alu_f;
  logic [1:0]                       alu_zero_by_cin;
  logic [3:0]                       wb_val;

  // Shifted copies of the results, as whole vectors for the write-back and Q selects.
  wire  [3:0]                       wb_shr = {shr_in_f, alu_f[3:1]};
  wire  [3:0]                       wb_shl = {alu_f[2:0], shl_in_f};
  wire  [3:0]                       q_shr  = {shr_in_q, q[3:1]};
  wire  [3:0]                       q_shl  = {q[2:0], shl_in_q};

  // Constant register indices keep each register's write a plain enable.
  for (genvar r = 0; r < pe_pkg::NUM_REGS; r++) begin : g_reg
    always_ff @(posedge clk) begin
      if (!rst_n) regs[r] <= '0;
      else if (run && memwb_v && memwb_reg == 3'(r)) regs[r] <= memwb_val;
    end
  end

  // Register file as EX sees it, with this cycle's WB write applied.
  for (genvar r = 0; r < pe_pkg::NUM_REGS; r++) begin : g_rf
    assign rf_wb[r] = (memwb_v && memwb_reg == 3'(r)) ? memwb_val : regs[r];
  end

  assign op_a = (exmem_wb_v && exmem_wb_reg == reg_a) ? exmem_wb_val : rf_wb[reg_a];
  assign op_b = (exmem_wb_v && exmem_wb_reg == reg_b) ? exmem_wb_val : rf_wb[reg_b];
  assign op_m = (exmem_wb_v && exmem_wb_reg == mem_rn) ? exmem_wb_val : rf_wb[mem_rn];

  if (HAS_OPC) begin : g_opc
    assign op_c = (exmem_wb_v && exmem_wb_reg == ctl_reg) ? exmem_wb_val : rf_wb[ctl_reg];
  end else begin : g_no_opc
    wire _unused = &{1'b0, ctl_reg};
    assign op_c = '0;
  end

  if (!HAS_IMM) begin : g_no_imm
    wire _unused = &{1'b0, imm};
  end

  always_comb begin
    case (src)
      pe_pkg::SRC_AQ: begin
        alu_r = op_a;
        alu_s = q;
      end
      pe_pkg::SRC_AB: begin
        alu_r = op_a;
        alu_s = op_b;
      end
      pe_pkg::SRC_ZQ: begin
        alu_r = '0;
        alu_s = q;
      end
      pe_pkg::SRC_ZB: begin
        alu_r = '0;
        alu_s = op_b;
      end
      default: begin
        alu_r = '0;
        alu_s = op_a;
      end
    endcase
  end

  pe_alu_slice u_alu (
      .fn  (fn),
      .r   (alu_r),
      .s   (alu_s),
      .cin (carry_in),
      .f           (alu_f),
      .group_g     (carry_group_g),
      .group_p     (carry_group_p),
      .zero_by_cin (alu_zero_by_cin),
      .zero_sel_out(zero_sel_out)
  );

  // Select the zero candidate with the zero-chain carry, which comes from the neighbouring
  // nibble's operands and not from the carry prefix tree. The AND of all nibble zeros is the
  // exact zero of the whole sum: the first non-zero nibble, if any, has the real carry.
  assign result_zero = zero_sel_in ? alu_zero_by_cin[1] : alu_zero_by_cin[0];
  assign shl_out_f = alu_f[3];
  assign shl_out_q = q[3];
  assign shr_out_f = alu_f[0];
  assign shr_out_q = q[0];

  always_comb begin
    case (wb_sel)
      pe_pkg::WB_ALU: wb_val = alu_f;
      pe_pkg::WB_SHR: wb_val = wb_shr;
      pe_pkg::WB_SHL: wb_val = wb_shl;
      pe_pkg::WB_IMM: wb_val = HAS_IMM ? imm : '0;
      pe_pkg::WB_MEM: wb_val = mem_rsp;
      default: wb_val = '0;
    endcase
  end

  always_comb begin
    case (q_sel)
      pe_pkg::Q_ALU: q_next = alu_f;
      pe_pkg::Q_SHR: q_next = q_shr;
      pe_pkg::Q_SHL: q_next = q_shl;
      default: q_next = q;
    endcase
  end

  always_ff @(posedge clk) begin
    if (!rst_n) q <= '0;
    else if (run) q <= q_next;
  end

  // The EX result and its WB copy. Their values matter only while the matching valid bit is set,
  // so they need no reset and load on every cycle the core runs.
  always_ff @(posedge clk) begin
    if (run) begin
      exmem_wb_val <= wb_val;
      memwb_val    <= exmem_wb_val;
    end
  end

  assign reg_view = regs;
  assign q_view   = q;
endmodule
