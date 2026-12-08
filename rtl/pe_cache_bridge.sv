// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Connects the grid's L3 data cache (pe_cache, DATA_W = 32) to client 0 of the four bridges.
// 32-bit word address addr[6:0] lives in bridge addr[6:5]: bits 15:0 at that bridge's 16-bit word
// {addr[4:0], 1'b0} and bits 31:16 at {addr[4:0], 1'b1}. Each 32-bit access is two 16-bit
// accesses to the selected bridge, low half first, and responds (assembled, for a read) in the
// response cycle of the high half, so a write responds only after both halves are in the SRAM.
//
// Both ports use the br_sram_arbiter client handshake, one request outstanding. The req_* fields
// must stay stable from the request until its response, which pe_cache guarantees (they are its
// pending-request registers), so no address or write data is copied here. The high half is
// requested in the low half's response cycle when the bridge is ready then (a bridge cache read
// hit), otherwise from the next cycle.
//
// The two halves are not atomic. A single foreign write cannot tear the result, but two, one to
// each half, can: the low write lands after the low read and before the high write, and the high
// write lands before the high read. The result then has the old low half and the new high half
// (see pe_cache_hier).
module pe_cache_bridge (
    input  logic             clk,
    input  logic             rst_n,

    // From the L3 cache.
    input  logic             req_valid,
    input  logic             req_write,
    input  logic [6:0]       req_addr,
    input  logic [31:0]      req_wdata,
    output logic             req_ready,
    output logic             rsp_valid,
    output logic [31:0]      rsp_data,

    // Client 0 of each bridge.
    output logic [3:0]       br_req_valid,
    output logic [3:0]       br_req_write,
    output logic [3:0][5:0]  br_req_addr,
    output logic [3:0][15:0] br_req_wdata,
    input  logic [3:0]       br_req_ready,
    input  logic [3:0]       br_rsp_valid,
    input  logic [3:0][15:0] br_rsp_data
);
  typedef enum logic [1:0] {
    IDLE,
    WAIT_LO,
    ISSUE_HI,
    WAIT_HI
  } state_t;

  state_t      state_q;
  logic [15:0] low_q;

  logic [1:0]  sel;
  logic        hi;
  logic        issue;
  logic [15:0] half_wdata;

  assign sel = req_addr[6:5];
  // Only the high half is ever requested outside IDLE.
  assign hi = (state_q != IDLE);
  assign issue = ((state_q == IDLE) && req_valid) || (state_q == ISSUE_HI) ||
                 ((state_q == WAIT_LO) && br_rsp_valid[sel]);
  assign half_wdata = hi ? req_wdata[31:16] : req_wdata[15:0];

  // Only the valid is per bridge; the other request fields are shared.
  always_comb begin
    br_req_valid = '0;
    if (rst_n && issue) br_req_valid[sel] = 1'b1;
  end
  assign br_req_write = {4{req_write}};
  assign br_req_addr = {4{req_addr[4:0], hi}};
  assign br_req_wdata = {4{half_wdata}};

  assign req_ready = rst_n && (state_q == IDLE) && br_req_ready[sel];
  assign rsp_valid = rst_n && (state_q == WAIT_HI) && br_rsp_valid[sel];
  assign rsp_data = {br_rsp_data[sel], low_q};

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= IDLE;
    end else begin
      case (state_q)
        IDLE: if (req_valid && br_req_ready[sel]) state_q <= WAIT_LO;
        WAIT_LO: begin
          // The high half was requested in this cycle if the bridge was ready.
          if (br_rsp_valid[sel] && br_req_ready[sel]) state_q <= WAIT_HI;
          else if (br_rsp_valid[sel]) state_q <= ISSUE_HI;
        end
        ISSUE_HI: if (br_req_ready[sel]) state_q <= WAIT_HI;
        WAIT_HI: if (br_rsp_valid[sel]) state_q <= IDLE;
        default: state_q <= IDLE;
      endcase
    end
  end

  always_ff @(posedge clk) begin
    if ((state_q == WAIT_LO) && br_rsp_valid[sel]) low_q <= br_rsp_data[sel];
  end
endmodule
