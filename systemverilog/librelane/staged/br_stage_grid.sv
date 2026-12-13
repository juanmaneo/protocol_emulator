// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Diagnostic structural copy of systemverilog/rtl/br_etpu_grid.sv (production br_etpu_grid).
// Client/port mapping and present instances are unchanged; only masked generate branches
// and deterministic non-responding tieoffs with explicit unused-input reductions are added.
// See README.md in this directory.
// The memory and eTPU fabric of the 32-bit grid (docs/architecture.md, Bridge block and eTPU):
// four bridges and four eTPUs. Bridge 0 is North, 1 East, 2 West and 3 South. Each bridge has its
// CPU on arbiter client 0 (through its cache), and an eTPU operand port on clients 1 and 2.
//
// eTPU k has port a on the bridge that is North or South and port b on the bridge that is East or
// West, so each eTPU touches two bridges and each bridge serves two eTPUs:
//   eTPU 0: N (a), E (b)     eTPU 1: N (a), W (b)
//   eTPU 2: S (a), E (b)     eTPU 3: S (a), W (b)
// The table below gives the port on client 1 and client 2 of each bridge (port 0 = a, 1 = b).
//
// The bridges' eFPGA pins are per bridge: ext_in, ext_out and the cfg_* lines of bridge b are
// index b. Their use is not decided (docs/STATUS.md, Decisions to be made).
module br_stage_grid #(
    parameter logic [3:0] BRIDGE_MASK = 4'h0,
    parameter logic [3:0] ETPU_MASK = 4'h0,
    parameter int N_EXT = 8,
    parameter int N_LUT = 4,
    parameter int N_OUT = 8,
    parameter int CPU_CACHE_LINES = 2,
    parameter int ACC_W = 32
) (
    input  logic                 clk,
    input  logic                 rst_n,

    input  logic [3:0][N_EXT-1:0] ext_in,
    output logic [3:0][N_OUT-1:0] ext_out,
    input  logic [3:0]           cfg_shift,
    input  logic [3:0]           cfg_in,
    input  logic [3:0]           cfg_update,

    // CPU on client 0 of each bridge.
    input  logic [3:0]           req_valid,
    input  logic [3:0]           req_write,
    input  logic [3:0][5:0]      req_addr,
    input  logic [3:0][15:0]     req_wdata,
    output logic [3:0]           req_ready,
    output logic [3:0]           rsp_valid,
    output logic [3:0][15:0]     rsp_data,

    // Arbiter write broadcast of each bridge.
    output logic [3:0]           snoop_valid,
    output logic [3:0][5:0]      snoop_addr,
    output logic [3:0][1:0]      snoop_client,

    // eTPU job controls, index k for eTPU k. sel = 0 runs the job from port a, 1 from port b.
    input  logic [3:0]           etpu_start,
    input  logic [3:0]           etpu_sel,
    input  logic [3:0][5:0]      etpu_base_addr,
    input  logic [3:0][5:0]      etpu_stream_addr,
    input  logic [3:0][5:0]      etpu_stream_count,
    input  logic [3:0][5:0]      etpu_result_addr,
    output logic [3:0]           etpu_busy,
    output logic [3:0]           etpu_done
);
  // Flat vectors so that Yosys accepts them; bits [2b+1:2b] (or bit b) are for bridge b, so
  // bridge 3 is the leftmost field.
  localparam logic [7:0] C1_ETPU = {2'd2, 2'd1, 2'd0, 2'd0};
  localparam logic [3:0] C1_PORT = {1'b0, 1'b1, 1'b1, 1'b0};
  localparam logic [7:0] C2_ETPU = {2'd3, 2'd3, 2'd2, 2'd1};
  localparam logic [3:0] C2_PORT = {1'b0, 1'b1, 1'b1, 1'b0};

  logic [3:0][1:0]        pt_req_valid;
  logic [3:0][1:0]        pt_req_write;
  logic [3:0][1:0][5:0]   pt_req_addr;
  logic [3:0][1:0][15:0]  pt_req_wdata;
  wire  [3:0][1:0]        pt_req_ready;
  wire  [3:0][1:0]        pt_rsp_valid;
  wire  [3:0][1:0][15:0]  pt_rsp_data;

  for (genvar b = 0; b < 4; b++) begin : g_bridge
    localparam logic [1:0] K1 = C1_ETPU[2*b+:2];
    localparam logic       P1 = C1_PORT[b];
    localparam logic [1:0] K2 = C2_ETPU[2*b+:2];
    localparam logic       P2 = C2_PORT[b];

    wire [2:0] br_req_ready;
    wire [3:0] br_rsp_valid;

    // rsp_valid[3] tags the eFPGA client's responses; the grid does not use them.
    wire _unused = &{br_rsp_valid[3], 1'b0};

    if (BRIDGE_MASK[b]) begin : g_present
      br_bridge #(
          .N_EXT(N_EXT),
          .N_LUT(N_LUT),
          .N_OUT(N_OUT),
          .CPU_CACHE_LINES(CPU_CACHE_LINES)
      ) bridge (
          .clk,
          .rst_n,
          .ext_in     (ext_in[b]),
          .ext_out    (ext_out[b]),
          .cfg_shift  (cfg_shift[b]),
          .cfg_in     (cfg_in[b]),
          .cfg_update (cfg_update[b]),
          .req_valid  ({pt_req_valid[K2][P2], pt_req_valid[K1][P1], req_valid[b]}),
          .req_write  ({pt_req_write[K2][P2], pt_req_write[K1][P1], req_write[b]}),
          .req_addr   ({pt_req_addr[K2][P2], pt_req_addr[K1][P1], req_addr[b]}),
          .req_wdata  ({pt_req_wdata[K2][P2], pt_req_wdata[K1][P1], req_wdata[b]}),
          .req_ready  (br_req_ready),
          .rsp_valid  (br_rsp_valid),
          .rsp_data   (rsp_data[b]),
          .snoop_valid (snoop_valid[b]),
          .snoop_addr  (snoop_addr[b]),
          .snoop_client(snoop_client[b])
      );
    end else begin : g_absent
      // These inputs would feed this bridge; masking it deliberately leaves them unused.
      wire _unused_inputs = &{clk, rst_n, ext_in[b], cfg_shift[b], cfg_in[b], cfg_update[b],
                              req_valid[b], req_write[b], req_addr[b], req_wdata[b],
                              pt_req_valid[K1][P1], pt_req_write[K1][P1],
                              pt_req_addr[K1][P1], pt_req_wdata[K1][P1],
                              pt_req_valid[K2][P2], pt_req_write[K2][P2],
                              pt_req_addr[K2][P2], pt_req_wdata[K2][P2], 1'b0};

      // No memory exists here: never accept a request or invent a response.
      assign br_req_ready = '0;
      assign br_rsp_valid = '0;
      assign rsp_data[b] = '0;
      assign ext_out[b] = '0;
      assign snoop_valid[b] = 1'b0;
      assign snoop_addr[b] = '0;
      assign snoop_client[b] = '0;
    end

    assign req_ready[b] = br_req_ready[0];
    assign rsp_valid[b] = br_rsp_valid[0];
    assign pt_req_ready[K1][P1] = br_req_ready[1];
    assign pt_req_ready[K2][P2] = br_req_ready[2];
    assign pt_rsp_valid[K1][P1] = br_rsp_valid[1];
    assign pt_rsp_valid[K2][P2] = br_rsp_valid[2];
    assign pt_rsp_data[K1][P1] = rsp_data[b];
    assign pt_rsp_data[K2][P2] = rsp_data[b];
  end

  for (genvar k = 0; k < 4; k++) begin : g_etpu
    if (ETPU_MASK[k]) begin : g_present
      etpu_dual #(
          .ACC_W(ACC_W)
      ) tpu (
          .clk,
          .rst_n,
          .start       (etpu_start[k]),
          .sel         (etpu_sel[k]),
          .base_addr   (etpu_base_addr[k]),
          .stream_addr (etpu_stream_addr[k]),
          .stream_count(etpu_stream_count[k]),
          .result_addr (etpu_result_addr[k]),
          .busy        (etpu_busy[k]),
          .done        (etpu_done[k]),
          .a_req_valid (pt_req_valid[k][0]),
          .a_req_write (pt_req_write[k][0]),
          .a_req_addr  (pt_req_addr[k][0]),
          .a_req_wdata (pt_req_wdata[k][0]),
          .a_req_ready (pt_req_ready[k][0]),
          .a_rsp_valid (pt_rsp_valid[k][0]),
          .a_rsp_data  (pt_rsp_data[k][0]),
          .b_req_valid (pt_req_valid[k][1]),
          .b_req_write (pt_req_write[k][1]),
          .b_req_addr  (pt_req_addr[k][1]),
          .b_req_wdata (pt_req_wdata[k][1]),
          .b_req_ready (pt_req_ready[k][1]),
          .b_rsp_valid (pt_rsp_valid[k][1]),
          .b_rsp_data  (pt_rsp_data[k][1])
      );
    end else begin : g_absent
      // Keep the original port mapping, but explicitly discard inputs to an absent eTPU.
      wire _unused_inputs = &{clk, rst_n, etpu_start[k], etpu_sel[k], etpu_base_addr[k],
                              etpu_stream_addr[k], etpu_stream_count[k], etpu_result_addr[k],
                              pt_req_ready[k], pt_rsp_valid[k], pt_rsp_data[k], 1'b0};

      assign pt_req_valid[k] = '0;
      assign pt_req_write[k] = '0;
      assign pt_req_addr[k] = '0;
      assign pt_req_wdata[k] = '0;
      assign etpu_busy[k] = 1'b0;
      assign etpu_done[k] = 1'b0;
    end
  end
endmodule
