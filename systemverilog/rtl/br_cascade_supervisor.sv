// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Opt-in fail-stop supervision, NOT a global pipeline hold. All inputs must be
// synchronous to clk. A trap or unequal public fetch PCs resets every attached
// brick on the next edge and saves the first fault until external reset.
// PC equality cannot prove pipeline equality; already committed writes remain.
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
