// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Common architectural advancement and pre-commit trap/reset coordination.
// Readiness must not depend on advancement or reset; local memory service keeps
// running while readiness differs. A pending trap vetoes the next commit edge.
// Reset cancels uncommitted pipeline work, not already committed SRAM writes.
// Flat vectors use rank 0 in the least-significant field. BRICKS must be >= 1.
module br_cascade_supervisor #(
    parameter int BRICKS = 2
) (
    input  logic                  clk,
    input  logic                  rst_n,
    input  logic [BRICKS*6-1:0]    brick_pc,
    input  logic [BRICKS-1:0]      brick_trap,
    input  logic [BRICKS*6-1:0]    brick_trap_pc,
    input  logic [BRICKS*16-1:0]   brick_trap_word,
    input  logic [BRICKS-1:0]      brick_ready = '1,
    output logic                  cascade_advance,
    output logic                  brick_rst_n,
    output logic                  fault,
    output logic                  fault_desync,
    output logic [BRICKS-1:0]      fault_trap,
    output logic [BRICKS*6-1:0]    fault_pc,
    output logic [BRICKS*6-1:0]    fault_trap_pc,
    output logic [BRICKS*16-1:0]   fault_trap_word
);
  logic desync;
  logic trip;

  wire [BRICKS-1:0] mismatch;
  assign mismatch[0] = 1'b0;
  for (genvar rank = 1; rank < BRICKS; rank++) begin : g_compare
    assign mismatch[rank] = (brick_pc[rank*6+:6] != brick_pc[0+:6]);
  end
  assign desync = |mismatch;

  assign trip = desync | (|brick_trap);
  // Reset is synchronous at the consumers. No clock gating or extra edge flops.
  assign brick_rst_n = rst_n && !fault && !trip;
  assign cascade_advance = brick_rst_n && (&brick_ready);

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      fault <= 1'b0;
      fault_desync <= 1'b0;
      fault_trap <= '0;
      fault_pc <= '0;
      fault_trap_pc <= '0;
      fault_trap_word <= '0;
    end else if (!fault && trip) begin
      fault <= 1'b1;
      fault_desync <= desync;
      fault_trap <= brick_trap;
      fault_pc <= brick_pc;
      fault_trap_pc <= brick_trap_pc;
      fault_trap_word <= brick_trap_word;
    end
  end
endmodule
