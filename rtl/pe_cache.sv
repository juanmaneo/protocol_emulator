// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One level of the grid CPU's data cache hierarchy (pe_cache_hier): direct-mapped, write-through,
// no-write-allocate, one request outstanding. The same module is L1 (DATA_W = 4, one per ALU
// slice), L2 (DATA_W = 8, one per tiny CPU) and L3 (DATA_W = 32, the whole grid). Every level
// sees the 7-bit 32-bit-word address of the grid; a line holds this level's DATA_W-bit share of
// one 32-bit word. LINES must be a power of two from 1 to 64. The line index is the low address
// bits and the tag the remaining high bits, so {tag, index} is the full word address.
//
// Both ports use the br_sram_arbiter client handshake: a request is accepted on a rising edge when
// req_valid and req_ready are both high; the response is rsp_valid/rsp_data during a later cycle,
// with no backpressure; a write response carries don't-care data. req_ready does not depend on
// req_valid. A read hit responds during the cycle after acceptance, and req_ready is high in that
// cycle, so hits can be issued back to back. Read misses and writes go to the next level (the up_*
// port) and respond, combinationally, in the cycle the next level responds. The up_* request
// fields come from registers and are stable from the request until its response; the L3-to-bridge
// adapter (pe_cache_bridge) relies on that.
//
// A write hit updates the line when the write is accepted, before it reaches the SRAM. That is
// safe because the requester cannot issue anything else until the write response, and every
// foreign write that lands in between invalidates the line. Write misses do not allocate. Every
// write goes to the next level.
//
// Coherence: inv_valid[b]/inv_addr[b] mean "another client is writing 32-bit word {b, inv_addr[b]}
// of bridge b on the next rising edge" (pe_cache_hier derives them from the bridges' snoops, so
// up to four arrive per cycle). Every valid line holding such a word is invalidated on that edge,
// after any fill or write-hit update, so the invalidation wins. A fill is not stored if a matching
// invalidation arrived at any time between accepting the read and storing its data, since the level
// below may have read the word before that write. The requester gets the word the level below
// returned: a read that overlaps one foreign write gets the old or the new value. Two writes can
// tear a 32-bit word read as two 16-bit halves (see pe_cache_hier).
//
// Only state_q, line_valid_q and poison_q are reset. Tags, data and the pending request are only
// read when a valid bit or the state says they were written, so they need no reset, which saves a
// reset gate per bit.
module pe_cache #(
    parameter int DATA_W = 4,
    parameter int LINES = 2
) (
    input  logic              clk,
    input  logic              rst_n,

    // Requester side (the CPU slice, or the level below).
    input  logic              req_valid,
    input  logic              req_write,
    input  logic [6:0]        req_addr,
    input  logic [DATA_W-1:0] req_wdata,
    output logic              req_ready,
    output logic              rsp_valid,
    output logic [DATA_W-1:0] rsp_data,

    // Next level side (the level above, or pe_cache_bridge).
    output logic              up_req_valid,
    output logic              up_req_write,
    output logic [6:0]        up_req_addr,
    output logic [DATA_W-1:0] up_req_wdata,
    input  logic              up_req_ready,
    input  logic              up_rsp_valid,
    input  logic [DATA_W-1:0] up_rsp_data,

    // Foreign writes, one per bridge: 32-bit word {b, inv_addr[b]}.
    input  logic [3:0]        inv_valid,
    input  logic [3:0][4:0]   inv_addr
);
  localparam int INDEX_BITS = $clog2(LINES);
  localparam int INDEX_WIDTH = (LINES > 1) ? INDEX_BITS : 1;
  localparam int TAG_WIDTH = 7 - INDEX_BITS;

  if (LINES < 1 || LINES > 64 || (LINES & (LINES - 1)) != 0) begin : g_bad_lines
    $error("pe_cache LINES must be a power of two from 1 to 64");
  end

  // HIT is the response cycle of a read hit; ISSUE and WAIT (busy) hold a request for the next
  // level, before and after it is accepted.
  typedef enum logic [1:0] {
    IDLE,
    HIT,
    ISSUE,
    WAIT
  } state_t;

  state_t                     state_q;
  logic [LINES-1:0]           line_valid_q;
  logic                       poison_q;
  logic [TAG_WIDTH-1:0]       line_tag_q [LINES];
  logic [DATA_W-1:0]          line_data_q [LINES];
  logic                       pend_write_q;
  logic [6:0]                 pend_addr_q;
  logic [DATA_W-1:0]          pend_wdata_q;

  logic [INDEX_WIDTH-1:0]     req_index;
  logic [INDEX_WIDTH-1:0]     pend_index;
  logic [TAG_WIDTH-1:0]       req_tag;
  logic [TAG_WIDTH-1:0]       pend_tag;
  logic [LINES-1:0][6:0]      line_addr;
  logic [LINES-1:0]           line_inv;
  logic                       busy;
  logic                       req_fire;
  logic                       req_hit;
  logic                       pend_inv;
  logic                       fill;

  if (LINES == 1) begin : g_single_line
    assign req_index = '0;
    assign pend_index = '0;
    assign line_addr[0] = line_tag_q[0];
  end else begin : g_indexed
    assign req_index = req_addr[INDEX_WIDTH-1:0];
    assign pend_index = pend_addr_q[INDEX_WIDTH-1:0];
    for (genvar i = 0; i < LINES; i++) begin : g_line
      assign line_addr[i] = {line_tag_q[i], INDEX_WIDTH'(i)};
    end
  end

  // A line, or the pending request, matches a foreign write to the same 32-bit word.
  for (genvar i = 0; i < LINES; i++) begin : g_line_inv
    assign line_inv[i] = inv_valid[line_addr[i][6:5]] &&
                         (inv_addr[line_addr[i][6:5]] == line_addr[i][4:0]);
  end
  assign pend_inv = inv_valid[pend_addr_q[6:5]] &&
                    (inv_addr[pend_addr_q[6:5]] == pend_addr_q[4:0]);

  assign req_tag = req_addr[6:INDEX_BITS];
  assign pend_tag = pend_addr_q[6:INDEX_BITS];
  assign busy = (state_q == ISSUE) || (state_q == WAIT);
  assign req_ready = rst_n && !busy;
  assign req_fire = req_valid && req_ready;
  assign req_hit = line_valid_q[req_index] && (line_tag_q[req_index] == req_tag);
  assign fill = (state_q == WAIT) && up_rsp_valid && !pend_write_q && !poison_q && !pend_inv;

  assign up_req_valid = rst_n && (state_q == ISSUE);
  assign up_req_write = pend_write_q;
  assign up_req_addr = pend_addr_q;
  assign up_req_wdata = pend_wdata_q;

  assign rsp_valid = rst_n && ((state_q == HIT) || ((state_q == WAIT) && up_rsp_valid));
  assign rsp_data = (state_q == WAIT) ? up_rsp_data : line_data_q[pend_index];

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= IDLE;
      line_valid_q <= '0;
      poison_q <= 1'b0;
    end else begin
      case (state_q)
        IDLE, HIT: begin
          poison_q <= 1'b0;
          if (!req_valid) state_q <= IDLE;
          else if (!req_write && req_hit) state_q <= HIT;
          else state_q <= ISSUE;
        end
        ISSUE: if (up_req_ready) state_q <= WAIT;
        WAIT: if (up_rsp_valid) state_q <= IDLE;
        default: state_q <= IDLE;
      endcase

      if (busy && pend_inv) poison_q <= 1'b1;
      if (fill) line_valid_q[pend_index] <= 1'b1;
      // Placed last so a foreign write's invalidation wins over a fill of the same line.
      for (int i = 0; i < LINES; i++) begin
        if (line_inv[i]) line_valid_q[i] <= 1'b0;
      end
    end
  end

  always_ff @(posedge clk) begin
    if (req_fire) begin
      pend_write_q <= req_write;
      pend_addr_q <= req_addr;
      pend_wdata_q <= req_wdata;
      if (req_write && req_hit) line_data_q[req_index] <= req_wdata;
    end
    if (fill) begin
      line_tag_q[pend_index] <= pend_tag;
      line_data_q[pend_index] <= up_rsp_data;
    end
  end
endmodule
