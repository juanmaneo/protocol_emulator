// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One eTPU: one matrix unit (etpu) with two operand ports, port a on one bridge and port b on
// the other bridge it touches (docs/architecture.md, eTPU). A job runs entirely from one bridge,
// chosen by sel when start rises. Only one port is ever busy, so the two ports' op codes are
// ORed into the matrix unit (an idle port drives NOP with zero op_data), and out_valid and
// out_data go to both ports: only the busy port's read-wait state consumes them.
// A start is accepted on a rising edge while both ports are idle; a start edge while either is
// busy is ignored, as in etpu_port.
module etpu_dual #(
    parameter int ACC_W = 32
) (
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
  logic        start_q;
  logic        accept;
  logic        a_start;
  logic        b_start;
  logic        a_busy;
  logic        b_busy;
  logic        a_done;
  logic        b_done;
  logic [1:0]  a_op;
  logic [1:0]  b_op;
  logic [15:0] a_op_data;
  logic [15:0] b_op_data;
  logic [1:0]  op;
  logic [15:0] op_data;
  logic        out_valid;
  logic [31:0] out_data;

  assign accept = start & ~start_q & ~a_busy & ~b_busy;
  assign a_start = accept & ~sel;
  assign b_start = accept & sel;
  assign busy = a_busy | b_busy;
  assign done = a_done | b_done;
  assign op = a_op | b_op;
  assign op_data = a_op_data | b_op_data;

  always_ff @(posedge clk) begin
    if (!rst_n) start_q <= 1'b0;
    else start_q <= start;
  end

  etpu_port port_a (
      .clk,
      .rst_n,
      .start       (a_start),
      .base_addr,
      .stream_addr,
      .stream_count,
      .result_addr,
      .busy        (a_busy),
      .done        (a_done),
      .req_valid   (a_req_valid),
      .req_write   (a_req_write),
      .req_addr    (a_req_addr),
      .req_wdata   (a_req_wdata),
      .req_ready   (a_req_ready),
      .rsp_valid   (a_rsp_valid),
      .rsp_data    (a_rsp_data),
      .op          (a_op),
      .op_data     (a_op_data),
      .out_valid,
      .out_data
  );

  etpu_port port_b (
      .clk,
      .rst_n,
      .start       (b_start),
      .base_addr,
      .stream_addr,
      .stream_count,
      .result_addr,
      .busy        (b_busy),
      .done        (b_done),
      .req_valid   (b_req_valid),
      .req_write   (b_req_write),
      .req_addr    (b_req_addr),
      .req_wdata   (b_req_wdata),
      .req_ready   (b_req_ready),
      .rsp_valid   (b_rsp_valid),
      .rsp_data    (b_rsp_data),
      .op          (b_op),
      .op_data     (b_op_data),
      .out_valid,
      .out_data
  );

  etpu #(
      .ACC_W(ACC_W)
  ) tpu (
      .clk,
      .rst_n,
      .op,
      .op_data,
      .out_valid,
      .out_data
  );
endmodule
