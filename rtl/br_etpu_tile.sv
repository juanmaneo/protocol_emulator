// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One bridge with an eTPU on each of its two eTPU client slots: br_bridge (instance bridge), with
// an etpu_port + etpu pair on arbiter client 1 (g_etpu[0]) and another on client 2 (g_etpu[1]).
// eTPU index i in the [1:0] etpu_* ports is arbiter client i + 1. Client 0 is the CPU port,
// through the bridge's cache, and client 3 is the bridge's eFPGA, as in br_bridge.
//
// The CPU port is client 0 of br_bridge, unchanged: req_ready is the cache's ready, rsp_valid is
// client 0's response tag, and rsp_data is the bridge's one shared response bus, so it carries the
// eTPU ports' responses too and is only meaningful while rsp_valid is high. snoop_* is the
// arbiter's write broadcast; an eTPU result write shows snoop_client = 1 or 2 and invalidates a
// matching line in the CPU cache.
//
// Each etpu_port keeps one request outstanding and waits for its own tag (rsp_valid[1] or [2]) in
// any later cycle, so it needs no change behind br_bridge: the cycle the cache accepts a CPU read
// the bridge withholds the grant from clients 1 to 3, which the port sees as an ordinary stall,
// and a cache hit's response never shares a cycle with an arbiter response (see br_bridge).
//
// Grid mapping. The project assigns arbiter clients 1 and 2 of every bridge to eTPUs. In the 2 x 2
// grid each eTPU reaches two bridges (docs/architecture.md, eTPU) and each bridge serves two eTPUs,
// so 4 bridges x 2 slots = 4 eTPUs x 2 ports. This tile is one bridge's view: both of its slots
// are populated, each with its own operand port and its own etpu datapath. In the grid, eTPU i's
// second port is a slot on its other bridge. A single etpu fed by two etpu_ports on two bridges,
// and the selection between them, is not implemented; this tile instantiates one etpu per port.
module br_etpu_tile #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 8,
    parameter int N_OUT = 8,
    parameter int CPU_CACHE_LINES = 2
) (
    input  logic                 clk,
    input  logic                 rst_n,

    // eFPGA pins and configuration, straight to br_bridge.
    input  logic [N_EXT-1:0]     ext_in,
    output logic [N_OUT-1:0]     ext_out,
    input  logic                 cfg_shift,
    input  logic                 cfg_in,
    input  logic                 cfg_update,

    // CPU, arbiter client 0 through the bridge cache.
    input  logic                 req_valid,
    input  logic                 req_write,
    input  logic [5:0]           req_addr,
    input  logic [15:0]          req_wdata,
    output logic                 req_ready,
    output logic                 rsp_valid,
    output logic [15:0]          rsp_data,

    // Arbiter write broadcast.
    output logic                 snoop_valid,
    output logic [5:0]           snoop_addr,
    output logic [1:0]           snoop_client,

    // eTPU job controls; index i is the eTPU on arbiter client i + 1.
    input  logic [1:0]           etpu_start,
    input  logic [1:0][5:0]      etpu_base_addr,
    input  logic [1:0][5:0]      etpu_stream_addr,
    input  logic [1:0][5:0]      etpu_stream_count,
    input  logic [1:0][5:0]      etpu_result_addr,
    output logic [1:0]           etpu_busy,
    output logic [1:0]           etpu_done
);
  logic [1:0]       tpu_req_valid;
  logic [1:0]       tpu_req_write;
  logic [1:0][5:0]  tpu_req_addr;
  logic [1:0][15:0] tpu_req_wdata;
  logic [2:0]       br_req_ready;
  logic [3:0]       br_rsp_valid;

  assign req_ready = br_req_ready[0];
  assign rsp_valid = br_rsp_valid[0];

  // rsp_valid[3] tags the eFPGA client's responses; the bridge exposes it for observation only.
  wire _unused = &{br_rsp_valid[3], 1'b0};

  br_bridge #(
      .N_EXT(N_EXT),
      .N_LUT(N_LUT),
      .N_OUT(N_OUT),
      .CPU_CACHE_LINES(CPU_CACHE_LINES)
  ) bridge (
      .clk,
      .rst_n,
      .ext_in,
      .ext_out,
      .cfg_shift,
      .cfg_in,
      .cfg_update,
      .req_valid   ({tpu_req_valid, req_valid}),
      .req_write   ({tpu_req_write, req_write}),
      .req_addr    ({tpu_req_addr, req_addr}),
      .req_wdata   ({tpu_req_wdata, req_wdata}),
      .req_ready   (br_req_ready),
      .rsp_valid   (br_rsp_valid),
      .rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client
  );

  for (genvar i = 0; i < 2; i++) begin : g_etpu
    logic [1:0]  op;
    logic [15:0] op_data;
    logic        out_valid;
    logic [31:0] out_data;

    etpu_port port (
        .clk,
        .rst_n,
        .start       (etpu_start[i]),
        .base_addr   (etpu_base_addr[i]),
        .stream_addr (etpu_stream_addr[i]),
        .stream_count(etpu_stream_count[i]),
        .result_addr (etpu_result_addr[i]),
        .busy        (etpu_busy[i]),
        .done        (etpu_done[i]),
        .req_valid   (tpu_req_valid[i]),
        .req_write   (tpu_req_write[i]),
        .req_addr    (tpu_req_addr[i]),
        .req_wdata   (tpu_req_wdata[i]),
        .req_ready   (br_req_ready[i+1]),
        .rsp_valid   (br_rsp_valid[i+1]),
        .rsp_data,
        .op,
        .op_data,
        .out_valid,
        .out_data
    );

    etpu tpu (
        .clk,
        .rst_n,
        .op,
        .op_data,
        .out_valid,
        .out_data
    );
  end
endmodule
