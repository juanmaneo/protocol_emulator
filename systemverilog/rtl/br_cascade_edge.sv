// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Combinational edge of one br_brick or pe_cpu32 cascade. HAS_LO/HAS_HI must match
// the attached brick. Connect one edge's hi_tx to its upper neighbour's lo_rx,
// and that neighbour's lo_tx to this edge's hi_rx.
//
// Upward bits [3:0] are {shl_q, shl_f, zero, carry}; downward bits [3:0]
// are {flag_z, flag_c, shr_q, shr_f}. An absent edge ignores its receive
// vector, supplies the brick's endpoint constants and drives its transmit
// vector low. There is no clock, reset, isolation, pad, or serialization.
module br_cascade_edge #(
    parameter bit HAS_LO = 1'b0,
    parameter bit HAS_HI = 1'b0
) (
    input  logic       carry_hi_out,
    input  logic       zero_hi_out,
    input  logic       shl_hi_out_f,
    input  logic       shl_hi_out_q,
    input  logic       shr_lo_out_f,
    input  logic       shr_lo_out_q,
    input  logic       flag_c_lo_out,
    input  logic       flag_z_lo_out,
    output logic       carry_lo_in,
    output logic       zero_lo_in,
    output logic       shl_lo_in_f,
    output logic       shl_lo_in_q,
    output logic       shr_hi_in_f,
    output logic       shr_hi_in_q,
    output logic       flag_c_hi_in,
    output logic       flag_z_hi_in,
    input  logic [3:0] lo_rx,
    output logic [3:0] lo_tx,
    input  logic [3:0] hi_rx,
    output logic [3:0] hi_tx
);
  assign {shl_lo_in_q, shl_lo_in_f, zero_lo_in, carry_lo_in} =
      HAS_LO ? lo_rx : 4'b0010;
  assign {flag_z_hi_in, flag_c_hi_in, shr_hi_in_q, shr_hi_in_f} =
      HAS_HI ? hi_rx : 4'b0000;

  assign hi_tx = HAS_HI ? {shl_hi_out_q, shl_hi_out_f, zero_hi_out, carry_hi_out} : 4'b0000;
  assign lo_tx = HAS_LO ? {flag_z_lo_out, flag_c_lo_out, shr_lo_out_q, shr_lo_out_f} : 4'b0000;
endmodule
