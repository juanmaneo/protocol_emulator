// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Opt-in same-clock chain of real, default-size bricks; rank 0 is least significant.
// The image and condition pins are broadcast. Each brick retains its own SRAM,
// arbiter, eFPGA and eTPU. Local transport progresses independently, but the
// supervisor permits architectural advancement only when every CPU is ready.
// Pre-commit traps cancel the common edge and reset all ranks.
// BRICKS must be >= 1. SRAM_HOST is deliberately disabled: its independent reset
// would otherwise leave a client running after the supervisor stops the chain.
module br_cascade_chain #(
    parameter int BRICKS = 2
) (
    input  logic                            clk,
    input  logic                            rst_n,
    input  logic [7:0]                      pins_in,
    output logic [BRICKS-1:0][7:0]           pins_out,
    output logic [BRICKS-1:0][5:0]           pc,
    input  logic                            imem_we,
    input  logic [5:0]                      imem_addr,
    input  logic [15:0]                     imem_data,
    output logic [BRICKS-1:0]                trap,
    input  logic [BRICKS-1:0][3:0][7:0]      ext_in,
    output logic [BRICKS-1:0][3:0][7:0]      ext_out,
    input  logic [BRICKS-1:0][3:0]           cfg_shift,
    input  logic [BRICKS-1:0][3:0]           cfg_in,
    input  logic [BRICKS-1:0][3:0]           cfg_update,
    output logic [BRICKS-1:0][3:0]           etpu_busy,
    output logic [BRICKS-1:0][3:0]           etpu_done,
    output logic                            brick_rst_n,
    output logic                            fault,
    output logic                            fault_desync,
    output logic [BRICKS-1:0]                fault_trap,
    output logic [BRICKS-1:0][5:0]           fault_pc,
    output logic [BRICKS-1:0][5:0]           fault_trap_pc,
    output logic [BRICKS-1:0][15:0]          fault_trap_word,
    output logic                            cascade_advance,
    output logic [BRICKS-1:0]                cascade_ready
);
  wire [BRICKS-1:0] trap_pending;
  wire [BRICKS-1:0][5:0] pending_pc;
  wire [BRICKS-1:0][15:0] pending_word;
  wire [BRICKS-1:0][3:0] up;
  wire [BRICKS-1:0][3:0] down;
  wire _unused = &{1'b0, up[BRICKS-1], down[0]};

  br_cascade_supervisor #(.BRICKS(BRICKS)) supervisor (
      .clk,
      .rst_n,
      .brick_pc(pc),
      .brick_trap(trap_pending),
      .brick_trap_pc(pending_pc),
      .brick_trap_word(pending_word),
      .brick_ready(cascade_ready),
      .cascade_advance,
      .brick_rst_n,
      .fault,
      .fault_desync,
      .fault_trap,
      .fault_pc,
      .fault_trap_pc,
      .fault_trap_word
  );

  for (genvar rank = 0; rank < BRICKS; rank++) begin : g_brick
    wire [3:0] lo_rx;
    wire [3:0] hi_rx;
    wire [3:0] lo_tx;
    wire [3:0] hi_tx;
    wire [3:0] lo_in;
    wire [3:0] hi_in;
    wire [3:0] hi_out;
    wire [3:0] lo_out;

    if (rank == 0) begin : g_low_endpoint
      assign lo_rx = '0;
    end else begin : g_low_neighbor
      assign lo_rx = up[rank-1];
    end
    if (rank == BRICKS-1) begin : g_high_endpoint
      assign hi_rx = '0;
    end else begin : g_high_neighbor
      assign hi_rx = down[rank+1];
    end
    assign up[rank] = hi_tx;
    assign down[rank] = lo_tx;

    br_cascade_edge #(.HAS_LO(rank > 0), .HAS_HI(rank < BRICKS-1)) edge_adapter (
        .carry_hi_out(hi_out[0]),
        .zero_hi_out(hi_out[1]),
        .shl_hi_out_f(hi_out[2]),
        .shl_hi_out_q(hi_out[3]),
        .shr_lo_out_f(lo_out[0]),
        .shr_lo_out_q(lo_out[1]),
        .flag_c_lo_out(lo_out[2]),
        .flag_z_lo_out(lo_out[3]),
        .carry_lo_in(lo_in[0]),
        .zero_lo_in(lo_in[1]),
        .shl_lo_in_f(lo_in[2]),
        .shl_lo_in_q(lo_in[3]),
        .shr_hi_in_f(hi_in[0]),
        .shr_hi_in_q(hi_in[1]),
        .flag_c_hi_in(hi_in[2]),
        .flag_z_hi_in(hi_in[3]),
        .lo_rx,
        .lo_tx,
        .hi_rx,
        .hi_tx
    );

    wire [5:0] unused_trap_pc_0;
    wire [15:0] unused_trap_word_0;
    br_brick #(
        .HAS_LO(rank > 0), .HAS_HI(rank < BRICKS-1), .CASCADE_SYNC(1'b1)
    ) brick (
        .clk,
        .rst_n(brick_rst_n),
        .pins_in,
        .pins_out(pins_out[rank]),
        .pc(pc[rank]),
        .imem_we,
        .imem_addr,
        .imem_data,
        .trap(trap[rank]),
        .trap_pc(unused_trap_pc_0),
        .trap_word(unused_trap_word_0),
        .cascade_advance,
        .cascade_ready(cascade_ready[rank]),
        .cascade_trap_pending(trap_pending[rank]),
        .cascade_trap_pc(pending_pc[rank]),
        .cascade_trap_word(pending_word[rank]),
        .carry_lo_in(lo_in[0]),
        .carry_hi_out(hi_out[0]),
        .zero_lo_in(lo_in[1]),
        .zero_hi_out(hi_out[1]),
        .shl_lo_in_f(lo_in[2]),
        .shl_lo_in_q(lo_in[3]),
        .shl_hi_out_f(hi_out[2]),
        .shl_hi_out_q(hi_out[3]),
        .shr_hi_in_f(hi_in[0]),
        .shr_hi_in_q(hi_in[1]),
        .shr_lo_out_f(lo_out[0]),
        .shr_lo_out_q(lo_out[1]),
        .flag_c_hi_in(hi_in[2]),
        .flag_z_hi_in(hi_in[3]),
        .flag_c_lo_out(lo_out[2]),
        .flag_z_lo_out(lo_out[3]),
        .ext_in(ext_in[rank]),
        .ext_out(ext_out[rank]),
        .cfg_shift(cfg_shift[rank]),
        .cfg_in(cfg_in[rank]),
        .cfg_update(cfg_update[rank]),
        .etpu_busy(etpu_busy[rank]),
        .etpu_done(etpu_done[rank])
    );
  end
endmodule
