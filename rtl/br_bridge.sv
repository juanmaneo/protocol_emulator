// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One bridge: the eFPGA fabric and a four-client SRAM arbiter connected to its 64 x 16 macro.
// The eFPGA external pins remain orthogonal to the SRAM client interface.
//
// Client 0 (the CPU) goes through br_cache when CPU_CACHE_LINES is nonzero (a power of two up to
// 64). CPU_CACHE_LINES = 0 connects client 0 straight to the arbiter. Clients 1 to 3 are always
// direct. The default size is justified in docs/architecture.md (Cache hierarchy).
//
// rsp_data is one bus shared by all four clients, so at most one response may be valid per cycle.
// A cache read hit responds the cycle after acceptance without using the SRAM, which would collide
// with an arbiter response to client 1, 2 or 3 granted on the same edge. Whether a read hits is not
// known outside the cache, so the cycle the cache accepts a client 0 read, clients 1 to 3 are not
// granted, and the next response cycle belongs to client 0 whether the read hits or misses. If any
// of clients 1 to 3 is requesting in the cycle after such a read, client 0 is not ready for that
// cycle, so a stream of client 0 reads cannot starve them.
module br_bridge #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 8,
    parameter int N_OUT = 8,
    parameter int CPU_CACHE_LINES = 2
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

  logic [3:0]       arb_req_valid;
  logic [3:0]       arb_req_write;
  logic [3:0][5:0]  arb_req_addr;
  logic [3:0][15:0] arb_req_wdata;
  logic [3:0]       arb_req_ready;
  logic [3:0]       arb_rsp_valid;
  logic [15:0]      arb_rsp_data;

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

  if (CPU_CACHE_LINES == 0) begin : g_cpu_direct
    assign arb_req_valid = req_valid;
    assign arb_req_write = req_write;
    assign arb_req_addr = req_addr;
    assign arb_req_wdata = req_wdata;
    assign req_ready = arb_req_ready;
    assign rsp_valid = arb_rsp_valid;
    assign rsp_data = arb_rsp_data;
  end else begin : g_cpu_cache
    logic        cache_req_valid;
    logic        cache_req_ready;
    logic        cache_rsp_valid;
    logic [15:0] cache_rsp_data;
    logic        cache_arb_valid;
    logic        cache_arb_write;
    logic [5:0]  cache_arb_addr;
    logic [15:0] cache_arb_wdata;
    logic        cpu_read_accept;
    logic        cpu_read_q;
    logic        cpu_yield;

    assign cpu_yield = cpu_read_q && (req_valid[3:1] != 3'b000);
    assign cache_req_valid = req_valid[0] && !cpu_yield;
    assign cpu_read_accept = cache_req_valid && cache_req_ready && !req_write[0];

    br_cache #(
        .LINES(CPU_CACHE_LINES),
        .CLIENT_ID(2'd0)
    ) cpu_cache (
        .clk,
        .rst_n,
        .req_valid    (cache_req_valid),
        .req_write    (req_write[0]),
        .req_addr     (req_addr[0]),
        .req_wdata    (req_wdata[0]),
        .req_ready    (cache_req_ready),
        .rsp_valid    (cache_rsp_valid),
        .rsp_data     (cache_rsp_data),
        .arb_req_valid(cache_arb_valid),
        .arb_req_write(cache_arb_write),
        .arb_req_addr (cache_arb_addr),
        .arb_req_wdata(cache_arb_wdata),
        .arb_req_ready(arb_req_ready[0]),
        .arb_rsp_valid(arb_rsp_valid[0]),
        .arb_rsp_data (arb_rsp_data),
        .snoop_valid,
        .snoop_addr,
        .snoop_client
    );

    assign arb_req_valid = {req_valid[3:1] & {3{!cpu_read_accept}}, cache_arb_valid};
    assign arb_req_write = {req_write[3:1], cache_arb_write};
    assign arb_req_addr = {req_addr[3:1], cache_arb_addr};
    assign arb_req_wdata = {req_wdata[3:1], cache_arb_wdata};
    assign req_ready = {arb_req_ready[3:1], cache_req_ready && !cpu_yield};
    assign rsp_valid = {arb_rsp_valid[3:1], cache_rsp_valid};
    assign rsp_data = cache_rsp_valid ? cache_rsp_data : arb_rsp_data;

    always_ff @(posedge clk) begin
      if (!rst_n) cpu_read_q <= 1'b0;
      else cpu_read_q <= cpu_read_accept;
    end
  end

  br_sram_arbiter arbiter (
      .clk,
      .rst_n,
      .req_valid(arb_req_valid),
      .req_write(arb_req_write),
      .req_addr (arb_req_addr),
      .req_wdata(arb_req_wdata),
      .req_ready(arb_req_ready),
      .rsp_valid(arb_rsp_valid),
      .rsp_data (arb_rsp_data),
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
