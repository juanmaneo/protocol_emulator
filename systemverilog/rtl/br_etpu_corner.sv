// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Single-eTPU place-and-route probe: one hardened etpu_dual macro at the top-left
// corner of the fixed die, with all unused ports tied off. Diagnostic only, not
// production RTL and not part of the brick hierarchy.
module br_etpu_corner (
    input  logic        clk,
    input  logic        rst_n,
    input  logic        start,
    input  logic        sel,
    input  logic [5:0]  base_addr,
    input  logic [5:0]  stream_addr,
    input  logic [5:0]  stream_count,
    input  logic [5:0]  result_addr,
    output logic        busy,
    output logic        done,
    output logic        a_req_valid,
    output logic        a_req_write,
    output logic [5:0]  a_req_addr,
    output logic [15:0] a_req_wdata,
    input  logic        a_req_ready,
    input  logic        a_rsp_valid,
    input  logic [15:0] a_rsp_data,
    output logic        b_req_valid,
    output logic        b_req_write,
    output logic [5:0]  b_req_addr,
    output logic [15:0] b_req_wdata,
    input  logic        b_req_ready,
    input  logic        b_rsp_valid,
    input  logic [15:0] b_rsp_data
);
  etpu_dual u_tpu (
      .clk,
      .rst_n,
      .start       (start),
      .sel         (sel),
      .base_addr   (base_addr),
      .stream_addr (stream_addr),
      .stream_count(stream_count),
      .result_addr (result_addr),
      .busy        (busy),
      .done        (done),
      .a_req_valid (a_req_valid),
      .a_req_write (a_req_write),
      .a_req_addr  (a_req_addr),
      .a_req_wdata (a_req_wdata),
      .a_req_ready (a_req_ready),
      .a_rsp_valid (a_rsp_valid),
      .a_rsp_data  (a_rsp_data),
      .b_req_valid (b_req_valid),
      .b_req_write (b_req_write),
      .b_req_addr  (b_req_addr),
      .b_req_wdata (b_req_wdata),
      .b_req_ready (b_req_ready),
      .b_rsp_valid (b_rsp_valid),
      .b_rsp_data  (b_rsp_data)
  );
endmodule
