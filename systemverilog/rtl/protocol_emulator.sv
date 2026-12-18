// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Protocol emulator core: five-stage pipeline (IF, ID, EX, MEM, WB) around a bit-sliced
// datapath. Cycle-for-cycle equivalent to crates/protocol_emulator/src/cpu.rs. The ISA is specified in docs/isa.md.
//
// Each pipeline latch holds the instruction its stage works on in the current cycle.
// Register writes happen in WB. EX sees the value WB writes this cycle through a bypass,
// and the result still in MEM through a forward. Both give the same view as the Rust
// model, which applies WB before EX.
//
// The datapath is SLICES nibbles (pe_nibble), nibble 0 holding bits 3:0. Each nibble has its own
// registers, Q, operand reads and ALU slice. This module keeps the control: decoder, PC, pipeline,
// flags, DLY, instruction memory, and the selects it gives every nibble. The nibble link (carry,
// zero, shift bits) runs between neighbouring nibbles inside the chain.
//
// Brick link. Cores can be chained into one wider CPU, each brick holding W bits of the chain.
// Every brick runs the same program and PC. HAS_LO and HAS_HI say whether a brick sits below
// (holds lower bits) or above this one. A stand-alone core has both clear: then the link inputs
// are ignored and the core behaves as it did with no link. The chain's C and Z come from the top
// brick, so every brick branches on the full result. Port names give the direction: _lo is the
// side of the lower bits, _hi the side of the upper bits. Ports:
//   carry_lo_in, carry_hi_out     Carry ripples up. carry_lo_in is the carry into bit 0 (the brick
//                                 below's carry_hi_out, or control at the bottom). carry_hi_out is
//                                 the carry out of bit W-1.
//   zero_lo_in, zero_hi_out       The zero chain ripples up. zero_hi_out is zero_lo_in AND this brick's
//                                 W result bits are all zero. Tie zero_lo_in to 1 at the bottom. The
//                                 top brick's zero_hi_out is the Z of the whole chain.
//   shl_lo_in_f/_q, shl_hi_out_f/_q   SHL moves bits up. shl_hi_out_* is bit W-1 of this brick (F, or
//                                 Q). It enters bit 0 of the brick above as its shl_lo_in_*. The
//                                 bottom brick's shl_lo_in_* is 0.
//   shr_hi_in_f/_q, shr_lo_out_f/_q   SHR moves bits down. shr_lo_out_* is bit 0 of this brick. It
//                                 enters bit W-1 of the brick below as its shr_hi_in_*. The top
//                                 brick's shr_hi_in_* is 0.
//   flag_c_hi_in, flag_c_lo_out   C of the chain. The top brick drives it from its carry_hi_out and
//   flag_z_hi_in, flag_z_lo_out   zero_hi_out, and each brick passes it down (flag_*_lo_out = flag_*_hi_in
//                                 when HAS_HI). The flags are updated by ALU ops, as in the single core.
//   IN and LDI write their 8-bit value only in the bottom brick (HAS_LO clear). A brick above writes
//                                 zero, so the chain holds the zero-extended value, as the Rust model does.
// Outputs must be connected to a wire even when unused.
module protocol_emulator #(
    parameter int SLICES = 2,
    // With MEM_EN clear, LD and ST are illegal words and the memory port stays idle.
    parameter bit MEM_EN = 1'b1,
    // A brick sits below this one (its carry, zero and shift link are used).
    parameter bit HAS_LO = 1'b0,
    // A brick sits above this one (the flags come from it, and its shr link is used).
    parameter bit HAS_HI = 1'b0,
    // Opt-in EX advancement barrier. Older retirement and memory service continue while EX holds.
    parameter bit CASCADE_SYNC = 1'b0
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
    input  logic [31:0] mem_rsp_data,
    // Brick link (see the header). Tie the inputs to the single-core value when the side is unused.
    input  logic        carry_lo_in,
    output logic        carry_hi_out,
    input  logic        zero_lo_in,
    output logic        zero_hi_out,
    input  logic        shl_lo_in_f,
    input  logic        shl_lo_in_q,
    output logic        shl_hi_out_f,
    output logic        shl_hi_out_q,
    input  logic        shr_hi_in_f,
    input  logic        shr_hi_in_q,
    output logic        shr_lo_out_f,
    output logic        shr_lo_out_q,
    input  logic        flag_c_hi_in,
    input  logic        flag_z_hi_in,
    output logic        flag_c_lo_out,
    output logic        flag_z_lo_out,
    // Optional common EX advancement. Default mode ignores it. Readiness never depends on it.
    input  logic        cascade_advance = 1'b1,
    output logic        cascade_ready,
    output logic        cascade_trap_pending,
    output logic [5:0]  cascade_trap_pc,
    output logic [15:0] cascade_trap_word
);
  localparam int W = 4 * SLICES;
  localparam int PREFIX_LEVELS = $clog2(SLICES);

  if (SLICES < 2) begin : g_bad_slices
    $error("protocol_emulator SLICES must be at least 2: OUT reads bits 7:0");
  end

  // Architectural state. The register file and Q live in the nibbles; regs and q are views of them,
  // read by the benches through the hierarchy.
  logic [15:0]                        instruction_word;
  /* verilator lint_off UNUSEDSIGNAL */
  wire [pe_pkg::NUM_REGS-1:0][W-1:0] regs;
  wire [W-1:0]                       q;
  /* verilator lint_on UNUSEDSIGNAL */
  logic                               zf;
  logic                               cf;
  logic                               dly_busy;
  logic [11:0]                        dly_left;
  logic                               mem_inflight;
  logic                               mem_response_held;
  logic [W-1:0]                       mem_response_data;
  logic                               arch_run;
  logic                               retire_run;

  // Pipeline latches.
  logic                               ifid_v;
  logic [5:0]                         ifid_pc;
  logic [15:0]                        ifid_word;
  logic                               idex_v;
  logic [5:0]                         idex_pc;
  logic [15:0]                        idex_word;
  logic                               exmem_wb_v;
  logic [2:0]                         exmem_wb_reg;
  logic                               exmem_out_v;
  logic [7:0]                         exmem_out;
  logic                               memwb_v;
  logic [2:0]                         memwb_reg;

  // Small banks keep the instruction storage from becoming one oversized physical cellview.
  pe_instruction_memory u_imem (
      .clk,
      .write_enable(imem_we),
      .write_address(imem_addr),
      .write_data(imem_data),
      .read_address(pc),
      .read_data(instruction_word)
  );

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

  // Nibble carries use a parallel-prefix tree; zero uses a reduction of all nibble results.
  // Shifts still use adjacent-nibble links. cy[k] is the carry into nibble k.
  // Keep the seed separate so aggregate cy dependencies cannot feed back through the tree.
  // zero_sel[k] is the carry nibble k would receive if every lower nibble's result were zero;
  // it comes in one hop from the operands of nibble k-1, so the zero flag does not wait for cy.
  wire                     carry_seed;
  wire [SLICES:0]           cy;
  wire [SLICES-1:0]         nib_carry_g;
  wire [SLICES-1:0]         nib_carry_p;
  wire [SLICES:0]           zero_sel;
  wire [SLICES-1:0]         nib_zero;
  logic [(PREFIX_LEVELS+1)*SLICES-1:0] carry_g_prefix;
  logic [(PREFIX_LEVELS+1)*SLICES-1:0] carry_p_prefix;
  wire [SLICES:0]           shl_f;
  wire [SLICES:0]           shl_q;
  wire [SLICES:0]           shr_f;
  wire [SLICES:0]           shr_q;
  wire [W-1:0]              op_m;
  wire [SLICES-1:0][3:0]    nib_opc;
  wire [SLICES-1:0][pe_pkg::NUM_REGS-1:0][3:0] nib_regs;
  wire [SLICES-1:0][3:0]    nib_q;
  logic [W-1:0]             imm_w;
  logic [W-1:0]             mem_rsp_w;
  logic [2:0]               wb_sel;
  logic [1:0]               q_sel;
  logic [1:0]               nib_q_sel;

  // OUT drives 8 pins from bits 7:0 of its register, however wide the datapath is.
  wire [7:0] op_c = {nib_opc[1], nib_opc[0]};
  if (SLICES > 2) begin : g_opc_unused
    wire _unused = ^nib_opc[SLICES-1:2];
  end

  // The IN and LDI value, zero-extended, and the load data, both split across the nibbles. A brick
  // above another one writes zero, so the chain holds the zero-extended value.
  assign imm_w     = HAS_LO ? '0 : ((sub == pe_pkg::CTL_IN) ? W'(pins_in) : W'(ldi_imm));
  assign mem_rsp_w = CASCADE_SYNC ? mem_response_data : mem_rsp_data[W-1:0];
  if (W < 32) begin : g_rsp_unused
    wire _unused = &{1'b0, mem_rsp_data[31:W]};
  end

  // Memory port. The store data (Rn, zero-extended) forwards like the ALU operands.
  logic         mem_op;
  logic         mem_done;
  assign mem_op        = idex_v && is_ctrl && sub == pe_pkg::CTL_MEM && !illegal;
  assign mem_req_valid = mem_op && !mem_inflight && (!CASCADE_SYNC || (rst_n && !trap));
  assign mem_req_write = mem_op && mem_st;
  assign mem_req_addr  = mem_op ? idex_word[6:0] : '0;
  assign mem_req_wdata = mem_op ? 32'(op_m) : '0;
  assign mem_done      = CASCADE_SYNC ? mem_response_held : (mem_inflight && mem_rsp_valid);

  // Acceptance is transport state, not architectural advancement. Keep it set
  // after a response so a held EX instruction cannot issue a second store.
  always_ff @(posedge clk) begin
    if (!rst_n) mem_inflight <= 1'b0;
    else if (!trap) begin
      if (mem_req_valid && mem_req_ready) mem_inflight <= 1'b1;
      else if (CASCADE_SYNC ? (arch_run && mem_op) : mem_done) mem_inflight <= 1'b0;
    end
  end

  if (CASCADE_SYNC) begin : g_cascade_response
    // The memory port has no response backpressure. Retain its pulse and data
    // until every rank can commit; never sample a later unrelated bus value.
    always_ff @(posedge clk) begin
      if (!rst_n) begin
        mem_response_held <= 1'b0;
        mem_response_data <= '0;
      end else if (arch_run && mem_op) begin
        mem_response_held <= 1'b0;
      end else if (!trap && mem_inflight && mem_rsp_valid && !mem_response_held) begin
        mem_response_held <= 1'b1;
        mem_response_data <= mem_rsp_data[W-1:0];
      end
    end
  end else begin : g_direct_response
    assign mem_response_held = 1'b0;
    assign mem_response_data = '0;
  end

  // Carry crosses nibble boundaries through a parallel-prefix tree. This keeps the
  // architectural link values unchanged without putting all SLICES nibble groups in one path.
  assign cy[0]         = carry_seed;
  assign carry_seed    = HAS_LO ? carry_lo_in : ((fn == pe_pkg::ALU_SUB) ||
                         (cf && (fn == pe_pkg::ALU_ADC || fn == pe_pkg::ALU_SBC)));
  // The bottom nibble has no operands below it: its zero select is the real carry-in, which
  // comes from control or, above another brick, from that brick's carry_hi_out.
  assign zero_sel[0]   = carry_seed;
  assign shl_f[0]      = HAS_LO ? shl_lo_in_f : 1'b0;
  assign shl_q[0]      = HAS_LO ? shl_lo_in_q : 1'b0;
  assign shr_f[SLICES] = HAS_HI ? shr_hi_in_f : 1'b0;
  assign shr_q[SLICES] = HAS_HI ? shr_hi_in_q : 1'b0;

  // Evaluate the feed-forward levels together, rather than scheduling mutually sensitive
  // partial array drivers. Flat packed stages avoid Yosys memory lowering and Icarus's
  // variable multidimensional-index restriction; loops still synthesize to the prefix tree.
  always_comb begin
    carry_g_prefix = '0;
    carry_p_prefix = '0;
    carry_g_prefix[0 +: SLICES] = nib_carry_g;
    carry_p_prefix[0 +: SLICES] = nib_carry_p;
    for (int level = 0; level < PREFIX_LEVELS; level++) begin
      for (int k = 0; k < SLICES; k++) begin
        if (k >= (1 << level)) begin
          carry_g_prefix[(level+1)*SLICES+k] = carry_g_prefix[level*SLICES+k] |
              (carry_p_prefix[level*SLICES+k] & carry_g_prefix[level*SLICES+k-(1 << level)]);
          carry_p_prefix[(level+1)*SLICES+k] = carry_p_prefix[level*SLICES+k] &
              carry_p_prefix[level*SLICES+k-(1 << level)];
        end else begin
          carry_g_prefix[(level+1)*SLICES+k] = carry_g_prefix[level*SLICES+k];
          carry_p_prefix[(level+1)*SLICES+k] = carry_p_prefix[level*SLICES+k];
        end
      end
    end
  end

  for (genvar k = 0; k < SLICES; k++) begin : g_prefix_output
    assign cy[k+1] = carry_g_prefix[PREFIX_LEVELS*SLICES+k] |
        (carry_p_prefix[PREFIX_LEVELS*SLICES+k] & carry_seed);
  end

  assign carry_hi_out  = cy[SLICES];
  assign zero_hi_out   = (HAS_LO ? zero_lo_in : 1'b1) & (&nib_zero);
  // The brick link carries the real carry, so the top nibble's zero select stays inside.
  wire _unused_zero_sel = zero_sel[SLICES];
  assign shl_hi_out_f  = shl_f[SLICES];
  assign shl_hi_out_q  = shl_q[SLICES];
  assign shr_lo_out_f  = shr_f[0];
  assign shr_lo_out_q  = shr_q[0];

  logic flag_c;
  logic flag_z;
  assign flag_c        = HAS_HI ? flag_c_hi_in : cy[SLICES];
  assign flag_z        = HAS_HI ? flag_z_hi_in : zero_hi_out;
  assign flag_c_lo_out = flag_c;
  assign flag_z_lo_out = flag_z;

  // Every nibble is the same pe_nibble: the zero-extended imm_w gives the upper nibbles zero, and
  // only the OUT bits of nibbles 0 and 1 are read. The physical design hardens one nibble macro
  // and places it eight times.
  for (genvar k = 0; k < SLICES; k++) begin : g_nib
    pe_nibble u_nib (
        .clk,
        .rst_n,
        .run       (retire_run),
        .fn,
        .src,
        .reg_a,
        .reg_b,
        .ctl_reg,
        .mem_rn,
        .exmem_wb_v,
        .exmem_wb_reg,
        .memwb_v,
        .memwb_reg,
        .wb_sel,
        .q_sel     (nib_q_sel),
        .imm       (imm_w[4*k+:4]),
        .mem_rsp   (mem_rsp_w[4*k+:4]),
        .carry_in       (cy[k]),
        .carry_group_g  (nib_carry_g[k]),
        .carry_group_p  (nib_carry_p[k]),
        .zero_sel_in    (zero_sel[k]),
        .zero_sel_out   (zero_sel[k+1]),
        .result_zero    (nib_zero[k]),
        .shl_in_f  (shl_f[k]),
        .shl_in_q  (shl_q[k]),
        .shl_out_f (shl_f[k+1]),
        .shl_out_q (shl_q[k+1]),
        .shr_in_f  (shr_f[k+1]),
        .shr_in_q  (shr_q[k+1]),
        .shr_out_f (shr_f[k]),
        .shr_out_q (shr_q[k]),
        .op_c      (nib_opc[k]),
        .op_m      (op_m[4*k+:4]),
        .reg_view  (nib_regs[k]),
        .q_view    (nib_q[k])
    );
  end

  // Views of the nibble state, for the benches.
  for (genvar r = 0; r < pe_pkg::NUM_REGS; r++) begin : g_reg_view
    for (genvar k = 0; k < SLICES; k++) begin : g_nib_reg
      assign regs[r][4*k+:4] = nib_regs[k][r];
    end
  end
  for (genvar k = 0; k < SLICES; k++) begin : g_nib_q
    assign q[4*k+:4] = nib_q[k];
  end

  // Operand selects and ALU flags, which the nibbles and EX use.
  logic            trap_now;
  logic            stall;
  logic            taken;
  logic            cond_met;
  logic [5:0]      target;
  logic            wb_v;
  logic [2:0]      wb_reg;
  logic            out_v;
  logic            zf_n;
  logic            cf_n;
  logic            dly_busy_n;
  logic [11:0]     dly_left_n;
  logic [11:0]     dly_cur;

  assign trap_now = idex_v && illegal;
  // Do not qualify these with rst_n: the coordinator uses the pending trap to
  // assert common reset before the edge, without a combinational feedback loop.
  assign cascade_ready = !trap && !stall && !trap_now;
  assign cascade_trap_pending = CASCADE_SYNC && !trap && trap_now;
  assign cascade_trap_pc = idex_pc;
  assign cascade_trap_word = idex_word;
  assign arch_run = !trap && (!CASCADE_SYNC || (cascade_advance && cascade_ready));
  // A waiting EX must not block an older OUT that supplies its WAIT condition.
  // Common reset vetoes retirement on every rank when any pending trap is seen.
  assign retire_run = !trap && (!CASCADE_SYNC || (rst_n && !trap_now));
  assign nib_q_sel = (CASCADE_SYNC && !arch_run) ? pe_pkg::Q_HOLD : q_sel;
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

  // EX: the control results for the instruction in EX. wb_sel and q_sel tell each nibble which of
  // its values to take.
  always_comb begin
    wb_v       = 1'b0;
    wb_reg     = reg_b;
    wb_sel     = pe_pkg::WB_NONE;
    out_v      = 1'b0;
    stall      = 1'b0;
    taken      = 1'b0;
    q_sel      = pe_pkg::Q_HOLD;
    zf_n       = zf;
    cf_n       = cf;
    dly_busy_n = dly_busy;
    dly_left_n = dly_left;
    if (idex_v && !illegal) begin
      if (!is_ctrl) begin
        zf_n = flag_z;
        if (fn <= pe_pkg::ALU_SBC) cf_n = flag_c;
        case (dst)
          pe_pkg::DST_Q: q_sel = pe_pkg::Q_ALU;
          pe_pkg::DST_RAM: begin
            wb_v   = 1'b1;
            wb_sel = pe_pkg::WB_ALU;
          end
          pe_pkg::DST_RAMSHR: begin
            q_sel  = pe_pkg::Q_SHR;
            wb_v   = 1'b1;
            wb_sel = pe_pkg::WB_SHR;
          end
          pe_pkg::DST_RAMSHL: begin
            q_sel  = pe_pkg::Q_SHL;
            wb_v   = 1'b1;
            wb_sel = pe_pkg::WB_SHL;
          end
          default: ;
        endcase
      end else begin
        case (sub)
          pe_pkg::CTL_JMP: taken = cond_met;
          pe_pkg::CTL_OUT: out_v = 1'b1;
          pe_pkg::CTL_IN: begin
            wb_v   = 1'b1;
            wb_reg = ctl_reg;
            wb_sel = pe_pkg::WB_IMM;
          end
          pe_pkg::CTL_WAIT: stall = (pins_in[wait_pin] != wait_level);
          pe_pkg::CTL_LDI: begin
            wb_v   = 1'b1;
            wb_reg = ctl_reg;
            wb_sel = pe_pkg::WB_IMM;
          end
          pe_pkg::CTL_MEM: begin
            if (!mem_done) stall = 1'b1;
            else if (!mem_st) begin
              wb_v   = 1'b1;
              wb_reg = mem_rn;
              wb_sel = pe_pkg::WB_MEM;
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

      zf          <= 1'b0;
      cf          <= 1'b0;
      dly_busy    <= 1'b0;
      dly_left    <= '0;
    end else if (retire_run) begin
      // Drain older entries once even while EX waits. The nibble's WB data
      // advances with these valid bits; its Q update remains gated by arch_run.
      if (exmem_out_v) pins_out <= exmem_out;
      memwb_v   <= exmem_wb_v;
      memwb_reg <= exmem_wb_reg;
      exmem_wb_v  <= 1'b0;
      exmem_out_v <= 1'b0;

      if (arch_run) begin
        // EX state updates. These happen only when EX completes.
        zf       <= zf_n;
        cf       <= cf_n;
        dly_busy <= dly_busy_n;
        dly_left <= dly_left_n;

        if (trap_now) begin
          trap        <= 1'b1;
          trap_pc     <= idex_pc;
          trap_word   <= idex_word;
        end else if (stall) begin
          exmem_wb_v  <= 1'b0;
          exmem_out_v <= 1'b0;
        end else if (taken) begin
          idex_v <= 1'b0;
          ifid_v <= 1'b0;
          pc     <= target;
        end else begin
          exmem_wb_v   <= wb_v;
          exmem_wb_reg <= wb_reg;
          exmem_out_v  <= out_v;
          exmem_out    <= op_c;
          idex_v       <= ifid_v;
          idex_pc      <= ifid_pc;
          idex_word    <= ifid_word;
          ifid_v       <= 1'b1;
          ifid_pc      <= pc;
          ifid_word    <= instruction_word;
          pc           <= pc + 6'd1;
        end
      end else if (CASCADE_SYNC && !trap && idex_v && !illegal &&
                   is_ctrl && sub == pe_pkg::CTL_DLY) begin
        // DLY measures clock cycles while EX is held. Keep the zero countdown
        // armed until common advancement so an early rank cannot restart it.
        dly_busy <= 1'b1;
        dly_left <= (dly_cur != 12'd0) ? dly_cur - 12'd1 : 12'd0;
      end
    end
  end
endmodule
