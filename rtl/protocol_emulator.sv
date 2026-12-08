// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Protocol emulator core: five-stage pipeline (IF, ID, EX, MEM, WB) around a bit-sliced
// datapath. Cycle-for-cycle equivalent to crates/protocol_emulator/src/cpu.rs. The ISA is specified in docs/isa.md.
//
// Each pipeline latch holds the instruction its stage works on in the current cycle.
// Register writes happen in WB. EX sees the value WB writes this cycle through a bypass,
// and the result still in MEM through a forward. Both give the same view as the Rust
// model, which applies WB before EX.
module protocol_emulator #(
    parameter int SLICES = 2,
    // With MEM_EN clear, LD and ST are illegal words and the memory port stays idle.
    parameter bit MEM_EN = 1'b1
) (
    input  logic        clk,
    input  logic        rst_n,
    input  logic [7:0]  pins_in,
    output logic [7:0]  pins_out,
    output logic [5:0]  pc,
    // Instruction memory write port. It is not reset, so the whole image must be loaded.
    input  logic        imem_we,
    input  logic [5:0]  imem_addr,
    input  logic [15:0] imem_data,
    // Set by an illegal instruction in EX. The core then stops and holds its state.
    output logic        trap,
    output logic [5:0]  trap_pc,
    output logic [15:0] trap_word,
    // Memory port, the CPU side of pe_cache_hier. An LD or ST in EX presents one request and
    // stalls until the request is accepted and its response returns.
    output logic        mem_req_valid,
    output logic        mem_req_write,
    output logic [6:0]  mem_req_addr,
    output logic [31:0] mem_req_wdata,
    input  logic        mem_req_ready,
    input  logic        mem_rsp_valid,
    input  logic [31:0] mem_rsp_data
);
  localparam int W = 4 * SLICES;

  // Architectural state.
  logic [15:0] instruction_word;
  logic [pe_pkg::NUM_REGS-1:0][W-1:0]  regs;
  logic [W-1:0]                q;
  logic                        zf;
  logic                        cf;
  logic                        dly_busy;
  logic [11:0]                 dly_left;
  logic                        mem_inflight;

  // Pipeline latches.
  logic                        ifid_v;
  logic [5:0]                  ifid_pc;
  logic [15:0]                 ifid_word;
  logic                        idex_v;
  logic [5:0]                  idex_pc;
  logic [15:0]                 idex_word;
  logic                        exmem_wb_v;
  logic [2:0]                  exmem_wb_reg;
  logic [W-1:0]                exmem_wb_val;
  logic                        exmem_out_v;
  logic [7:0]                  exmem_out;
  logic                        memwb_v;
  logic [2:0]                  memwb_reg;
  logic [W-1:0]                memwb_val;

  // Small banks keep the instruction storage from becoming one oversized physical cellview.
  pe_instruction_memory u_imem (
      .clk,
      .write_enable(imem_we),
      .write_address(imem_addr),
      .write_data(imem_data),
      .read_address(pc),
      .read_data(instruction_word)
  );

  // Constant register indices avoid a variable packed-array write becoming a wide address
  // calculation in the FPGA implementation.
  for (genvar r = 0; r < pe_pkg::NUM_REGS; r++) begin : g_reg
    always_ff @(posedge clk) begin
      if (!rst_n) regs[r] <= '0;
      else if (!trap && memwb_v && memwb_reg == 3'(r)) regs[r] <= memwb_val;
    end
  end

  // Register file as EX sees it, with this cycle's WB write applied.
  logic [pe_pkg::NUM_REGS-1:0][W-1:0] rf_wb;
  for (genvar r = 0; r < pe_pkg::NUM_REGS; r++) begin : g_rf
    assign rf_wb[r] = (memwb_v && memwb_reg == 3'(r)) ? memwb_val : regs[r];
  end

  // Instruction in EX: field decode.
  logic       is_ctrl;
  logic [2:0] sub;
  logic [2:0] fn;
  logic [2:0] src;
  logic [2:0] dst;
  logic [2:0] cond;
  logic [2:0] reg_a;
  logic [2:0] reg_b;
  logic [2:0] ctl_reg;
  logic [2:0] jmp_pin;
  logic [2:0] wait_pin;
  logic       wait_level;
  logic [7:0] ldi_imm;
  logic [11:0] dly_n;
  logic       illegal;
  logic       mem_st;
  logic [2:0] mem_rn;

  assign is_ctrl    = idex_word[15];
  assign sub        = idex_word[14:12];
  assign fn         = idex_word[14:12];
  assign src        = idex_word[11:9];
  assign dst        = idex_word[8:6];
  assign cond       = idex_word[11:9];
  assign reg_a      = idex_word[5:3];
  assign reg_b      = idex_word[2:0];
  assign ctl_reg    = idex_word[11:9];
  assign jmp_pin    = idex_word[8:6];
  assign wait_pin   = idex_word[10:8];
  assign wait_level = idex_word[11];
  assign ldi_imm    = idex_word[7:0];
  assign dly_n      = idex_word[11:0];
  assign mem_st     = idex_word[11];
  assign mem_rn     = idex_word[10:8];
  assign illegal    = is_ctrl
      ? ((sub == pe_pkg::CTL_MEM && (!MEM_EN || idex_word[7])) ||
         (sub == pe_pkg::CTL_JMP && cond == pe_pkg::COND_RESERVED))
      : (src > pe_pkg::SRC_ZA || dst > pe_pkg::DST_RAMSHL);

  // Operand reads with forwarding from MEM.
  logic [W-1:0] op_a;
  logic [W-1:0] op_b;
  // OUT drives 8 pins from bits 7:0 of its register, however wide the datapath is.
  logic [7:0]   op_c;
  assign op_a = (exmem_wb_v && exmem_wb_reg == reg_a) ? exmem_wb_val : rf_wb[reg_a];
  assign op_b = (exmem_wb_v && exmem_wb_reg == reg_b) ? exmem_wb_val : rf_wb[reg_b];
  assign op_c = 8'((exmem_wb_v && exmem_wb_reg == ctl_reg) ? exmem_wb_val : rf_wb[ctl_reg]);

  // Memory port. The store data (Rn, zero-extended) forwards like the ALU operands.
  logic [W-1:0] op_m;
  logic         mem_op;
  logic         mem_done;
  logic [W-1:0] mem_rsp_w;
  assign op_m          = (exmem_wb_v && exmem_wb_reg == mem_rn) ? exmem_wb_val : rf_wb[mem_rn];
  assign mem_op        = idex_v && is_ctrl && sub == pe_pkg::CTL_MEM && !illegal;
  assign mem_req_valid = mem_op && !mem_inflight;
  assign mem_req_write = mem_op && mem_st;
  assign mem_req_addr  = mem_op ? idex_word[6:0] : '0;
  assign mem_req_wdata = mem_op ? 32'(op_m) : '0;
  assign mem_done      = mem_inflight && mem_rsp_valid;
  assign mem_rsp_w     = mem_rsp_data[W-1:0];
  if (W < 32) begin : g_rsp_unused
    wire _unused = &{1'b0, mem_rsp_data[31:W]};
  end

  // ALU: R and S operands, then a chain of 4-bit slices.
  logic [W-1:0]    alu_r;
  logic [W-1:0]    alu_s;
  logic [W-1:0]    alu_f;
  logic [SLICES:0] carry;
  logic            alu_cin;
  logic            alu_cout;

  assign alu_cin  = (fn == pe_pkg::ALU_SUB) || (cf && (fn == pe_pkg::ALU_ADC || fn == pe_pkg::ALU_SBC));
  assign carry[0] = alu_cin;
  assign alu_cout = carry[SLICES];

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

  for (genvar k = 0; k < SLICES; k++) begin : g_slice
    pe_alu_slice u_alu (
        .fn  (fn),
        .r   (alu_r[4*k+:4]),
        .s   (alu_s[4*k+:4]),
        .cin (carry[k]),
        .f   (alu_f[4*k+:4]),
        .cout(carry[k+1])
    );
  end

  // EX: results for the instruction in EX.
  logic            trap_now;
  logic            stall;
  logic            taken;
  logic            cond_met;
  logic [5:0]      target;
  logic            wb_v;
  logic [2:0]      wb_reg;
  logic [W-1:0]    wb_val;
  logic            out_v;
  logic [7:0]      out_val;
  logic [W-1:0]    q_n;
  logic            zf_n;
  logic            cf_n;
  logic            dly_busy_n;
  logic [11:0]     dly_left_n;
  logic [11:0]     dly_cur;

  assign trap_now = idex_v && illegal;
  assign target   = idex_word[5:0];
  assign dly_cur  = dly_busy ? dly_left : dly_n;

  always_comb begin
    case (cond)
      pe_pkg::COND_ALWAYS: cond_met = 1'b1;
      pe_pkg::COND_Z:      cond_met = zf;
      pe_pkg::COND_NZ:     cond_met = !zf;
      pe_pkg::COND_C:      cond_met = cf;
      pe_pkg::COND_NC:     cond_met = !cf;
      pe_pkg::COND_PIN_HI: cond_met = pins_in[jmp_pin];
      default:     cond_met = !pins_in[jmp_pin];
    endcase
  end

  always_comb begin
    wb_v       = 1'b0;
    wb_reg     = reg_b;
    wb_val     = '0;
    out_v      = 1'b0;
    out_val    = '0;
    stall      = 1'b0;
    taken      = 1'b0;
    q_n        = q;
    zf_n       = zf;
    cf_n       = cf;
    dly_busy_n = dly_busy;
    dly_left_n = dly_left;
    if (idex_v && !illegal) begin
      if (!is_ctrl) begin
        zf_n = (alu_f == '0);
        if (fn <= pe_pkg::ALU_SBC) cf_n = alu_cout;
        case (dst)
          pe_pkg::DST_Q: q_n = alu_f;
          pe_pkg::DST_RAM: begin
            wb_v   = 1'b1;
            wb_val = alu_f;
          end
          pe_pkg::DST_RAMSHR: begin
            q_n    = q >> 1;
            wb_v   = 1'b1;
            wb_val = alu_f >> 1;
          end
          pe_pkg::DST_RAMSHL: begin
            q_n    = q << 1;
            wb_v   = 1'b1;
            wb_val = alu_f << 1;
          end
          default: ;
        endcase
      end else begin
        case (sub)
          pe_pkg::CTL_JMP: taken = cond_met;
          pe_pkg::CTL_OUT: begin
            out_v   = 1'b1;
            out_val = op_c;
          end
          pe_pkg::CTL_IN: begin
            wb_v   = 1'b1;
            wb_reg = ctl_reg;
            wb_val = W'(pins_in);
          end
          pe_pkg::CTL_WAIT: stall = (pins_in[wait_pin] != wait_level);
          pe_pkg::CTL_LDI: begin
            wb_v   = 1'b1;
            wb_reg = ctl_reg;
            wb_val = W'(ldi_imm);
          end
          pe_pkg::CTL_MEM: begin
            if (!mem_done) stall = 1'b1;
            else if (!mem_st) begin
              wb_v   = 1'b1;
              wb_reg = mem_rn;
              wb_val = mem_rsp_w;
            end
          end
          pe_pkg::CTL_DLY: begin
            if (dly_cur != 12'd0) begin
              stall      = 1'b1;
              dly_busy_n = 1'b1;
              dly_left_n = dly_cur - 12'd1;
            end else begin
              dly_busy_n = 1'b0;
            end
          end
          default: ;
        endcase
      end
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      pc          <= '0;
      pins_out    <= '0;
      trap        <= 1'b0;
      trap_pc     <= '0;
      trap_word   <= '0;
      ifid_v      <= 1'b0;
      idex_v      <= 1'b0;
      exmem_wb_v  <= 1'b0;
      exmem_out_v <= 1'b0;
      memwb_v     <= 1'b0;

      q           <= '0;
      zf          <= 1'b0;
      cf          <= 1'b0;
      dly_busy    <= 1'b0;
      dly_left    <= '0;
      mem_inflight <= 1'b0;
    end else if (!trap) begin

      // MEM: drive the output pins.
      if (exmem_out_v) pins_out <= exmem_out;
      memwb_v   <= exmem_wb_v;
      memwb_reg <= exmem_wb_reg;
      memwb_val <= exmem_wb_val;
      // EX state updates. These happen only when EX completes.
      q        <= q_n;
      zf       <= zf_n;
      cf       <= cf_n;
      dly_busy <= dly_busy_n;
      dly_left <= dly_left_n;
      // A request is accepted once, and the flag clears when its response returns.
      if (mem_req_valid && mem_req_ready) mem_inflight <= 1'b1;
      else if (mem_done) mem_inflight <= 1'b0;

      if (trap_now) begin
        trap        <= 1'b1;
        trap_pc     <= idex_pc;
        trap_word   <= idex_word;
        exmem_wb_v  <= 1'b0;
        exmem_out_v <= 1'b0;
      end else if (stall) begin
        exmem_wb_v  <= 1'b0;
        exmem_out_v <= 1'b0;
      end else if (taken) begin
        exmem_wb_v  <= 1'b0;
        exmem_out_v <= 1'b0;
        idex_v      <= 1'b0;
        ifid_v      <= 1'b0;
        pc          <= target;
      end else begin
        exmem_wb_v   <= wb_v;
        exmem_wb_reg <= wb_reg;
        exmem_wb_val <= wb_val;
        exmem_out_v  <= out_v;
        exmem_out    <= out_val;
        idex_v       <= ifid_v;
        idex_pc      <= ifid_pc;
        idex_word    <= ifid_word;
        ifid_v       <= 1'b1;
        ifid_pc      <= pc;
        ifid_word    <= instruction_word;
        pc           <= pc + 6'd1;
      end
    end
  end
endmodule
