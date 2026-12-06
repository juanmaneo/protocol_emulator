// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// One bridge: the eFPGA fabric next to its 64 x 16 SRAM macro. The two blocks have separate ports
// and no internal wiring. How they connect is not decided yet, so the top only places them side
// by side for hardening (see scripts/librelane/br_bridge.json).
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
    input  logic             sram_ce,
    input  logic             sram_we,
    input  logic [5:0]       sram_addr,
    input  logic [15:0]      sram_wdata,
    output logic [15:0]      sram_rdata
);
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

  br_sram_macro sram (
      .clk  (clk),
      .ce   (sram_ce),
      .we   (sram_we),
      .addr (sram_addr),
      .wdata(sram_wdata),
      .rdata(sram_rdata)
  );
endmodule
