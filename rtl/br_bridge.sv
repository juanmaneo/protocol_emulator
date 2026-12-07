// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One bridge: the eFPGA fabric and a four-client SRAM arbiter connected to its 64 x 16 macro.
// The eFPGA external pins remain orthogonal to the SRAM client interface.
module br_bridge #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 8,
    parameter int N_OUT = 8
) (
    input  logic             clk,
    input  logic             rst_n,
    input  logic [N_EXT-1:0] ext_in,
    output logic [N_OUT-1:0] ext_out,
    input  logic             cfg_shift,
    input  logic             cfg_in,
    input  logic             cfg_update,
    input  logic [3:0]       req_valid,
    input  logic [3:0]       req_write,
    input  logic [3:0][5:0]  req_addr,
    input  logic [3:0][15:0] req_wdata,
    output logic [3:0]       req_ready,
    output logic [3:0]       rsp_valid,
    output logic [15:0]      rsp_data,
    output logic             snoop_valid,
    output logic [5:0]       snoop_addr,
    output logic [1:0]       snoop_client
);
  logic        sram_ce;
  logic        sram_we;
  logic [5:0]  sram_addr;
  logic [15:0] sram_wdata;
  logic [15:0] sram_rdata;
  br_efpga #(
      .N_EXT(N_EXT),
      .N_LUT(N_LUT),
      .N_OUT(N_OUT)
  ) fabric (
      .clk      (clk),
      .rst_n    (rst_n),
      .ext_in   (ext_in),
      .ext_out  (ext_out),
      .cfg_shift(cfg_shift),
      .cfg_in   (cfg_in),
      .cfg_update(cfg_update)
  );

  br_sram_arbiter arbiter (
      .clk,
      .rst_n,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client,
      .sram_ce,
      .sram_we,
      .sram_addr,
      .sram_wdata,
      .sram_rdata
  );

  br_sram_macro sram (
      .clk  (clk),
      .ce   (sram_ce),
      .we   (sram_we),
      .addr (sram_addr),
      .wdata(sram_wdata),
      .rdata(sram_rdata)
  );
endmodule
