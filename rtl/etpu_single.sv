// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One eTPU matrix unit with one sequencer and one shared-SRAM client.
module etpu_single #(
    parameter int ACC_W = 32
) (
    input  logic        clk,
    input  logic        rst_n,
    input  logic        start,
    input  logic [5:0]  base_addr,
    input  logic [5:0]  stream_addr,
    input  logic [5:0]  stream_count,
    input  logic [5:0]  result_addr,
    output logic        busy,
    output logic        done,

    output logic        req_valid,
    output logic        req_write,
    output logic [5:0]  req_addr,
    output logic [15:0] req_wdata,
    input  logic        req_ready,
    input  logic        rsp_valid,
    input  logic [15:0] rsp_data
);
  logic [1:0]  op;
  logic [15:0] op_data;
  logic        out_valid;
  logic [31:0] out_data;

  etpu_port port (
      .clk,
      .rst_n,
      .start,
      .base_addr,
      .stream_addr,
      .stream_count,
      .result_addr,
      .busy,
      .done,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .op,
      .op_data,
      .out_valid,
      .out_data
  );

  etpu #(
      .ACC_W(ACC_W)
  ) matrix (
      .clk,
      .rst_n,
      .op,
      .op_data,
      .out_valid,
      .out_data
  );
endmodule
