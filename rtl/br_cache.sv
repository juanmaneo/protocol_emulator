// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Direct-mapped, write-through, no-write-allocate cache for one br_sram_arbiter client. Each line
// holds one 16-bit SRAM word. LINES must be a power of two from 1 to 64. The line index is the low
// address bits, and the tag is the full 6-bit word address.
//
// The client port has the same handshake as an arbiter client: a request is accepted on a rising
// edge when req_valid and req_ready are both high, and rsp_valid/rsp_data identify the response
// during a later cycle, with no response backpressure. A read hit responds during the cycle right
// after acceptance, like the arbiter. Read misses and all writes go through the arbiter port, so
// their responses come in the arbiter's response cycle (two cycles after acceptance when the
// arbiter grants right away). As with the arbiter, a write response carries the SRAM read data
// for that cycle, which is the word's value before the write. Only one request is outstanding at a
// time: req_ready stays low until the response cycle.
//
// Coherence and timing assumptions (from br_sram_arbiter):
// - arb_req_ready is the combinational grant; the SRAM performs the access on that rising edge.
// - arb_rsp_valid/arb_rsp_data are valid during the following cycle, and arb_rsp_data comes
//   directly from the synchronous SRAM read data.
// - snoop_* is high during the cycle that an accepted write drives the SRAM, so the write and
//   invalidation happen on the same rising edge. Snoops from CLIENT_ID are this cache's own write.
//   They are ignored here because the cache updates its own write-hit line when the arbiter grants
//   that write.
// - A refill whose response cycle matches a snoop from another client to the same address is
//   discarded. Its data was read on the previous edge and goes stale on this edge. The client still
//   gets that data, which is equivalent to the read happening before the write.
module br_cache #(
    parameter int LINES = 4,
    parameter logic [1:0] CLIENT_ID = 2'd0
) (
    input  logic        clk,
    input  logic        rst_n,

    // Client side, same shape as one br_sram_arbiter client.
    input  logic        req_valid,
    input  logic        req_write,
    input  logic [5:0]  req_addr,
    input  logic [15:0] req_wdata,
    output logic        req_ready,
    output logic        rsp_valid,
    output logic [15:0] rsp_data,

    // Arbiter side, connected to this client's slot of br_sram_arbiter.
    output logic        arb_req_valid,
    output logic        arb_req_write,
    output logic [5:0]  arb_req_addr,
    output logic [15:0] arb_req_wdata,
    input  logic        arb_req_ready,
    input  logic        arb_rsp_valid,
    input  logic [15:0] arb_rsp_data,

    // Arbiter write broadcast.
    input  logic        snoop_valid,
    input  logic [5:0]  snoop_addr,
    input  logic [1:0]  snoop_client
);
  localparam int INDEX_WIDTH = (LINES > 1) ? $clog2(LINES) : 1;

  if (LINES < 1 || LINES > 64 || (LINES & (LINES - 1)) != 0) begin : g_bad_lines
    $error("br_cache LINES must be a power of two from 1 to 64");
  end

  typedef enum logic [2:0] {
    IDLE,
    ISSUE_READ,
    WAIT_READ,
    ISSUE_WRITE,
    WAIT_WRITE
  } state_t;

  state_t                 state_q;
  logic [LINES-1:0]       line_valid_q;
  logic [5:0]             line_addr_q [LINES];
  logic [15:0]            line_data_q [LINES];
  logic [5:0]             pending_addr_q;
  logic [15:0]            pending_wdata_q;
  logic                   hit_rsp_valid_q;
  logic [15:0]            hit_rsp_data_q;

  logic [INDEX_WIDTH-1:0] req_index;
  logic [INDEX_WIDTH-1:0] pending_index;
  logic [INDEX_WIDTH-1:0] snoop_index;
  logic                   req_hit;
  logic                   pending_hit;
  logic                   foreign_snoop;
  logic                   snoop_hit;

  if (LINES == 1) begin : g_single_line
    assign req_index = '0;
    assign pending_index = '0;
    assign snoop_index = '0;
  end else begin : g_indexed
    assign req_index = req_addr[INDEX_WIDTH-1:0];
    assign pending_index = pending_addr_q[INDEX_WIDTH-1:0];
    assign snoop_index = snoop_addr[INDEX_WIDTH-1:0];
  end

  always_comb begin
    req_hit = line_valid_q[req_index] && (line_addr_q[req_index] == req_addr);
    pending_hit = line_valid_q[pending_index] && (line_addr_q[pending_index] == pending_addr_q);
    foreign_snoop = snoop_valid && (snoop_client != CLIENT_ID);
    snoop_hit = foreign_snoop && line_valid_q[snoop_index] &&
                (line_addr_q[snoop_index] == snoop_addr);
  end

  always_comb begin
    req_ready = rst_n && (state_q == IDLE);

    arb_req_valid = rst_n && ((state_q == ISSUE_READ) || (state_q == ISSUE_WRITE));
    arb_req_write = rst_n && (state_q == ISSUE_WRITE);
    arb_req_addr = pending_addr_q;
    arb_req_wdata = (state_q == ISSUE_WRITE) ? pending_wdata_q : 16'b0;

    rsp_valid = 1'b0;
    rsp_data = 16'b0;
    if (rst_n) begin
      if (hit_rsp_valid_q) begin
        rsp_valid = 1'b1;
        rsp_data = hit_rsp_data_q;
      end else if (((state_q == WAIT_READ) || (state_q == WAIT_WRITE)) && arb_rsp_valid) begin
        rsp_valid = 1'b1;
        rsp_data = arb_rsp_data;
      end
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= IDLE;
      line_valid_q <= '0;
      pending_addr_q <= '0;
      pending_wdata_q <= '0;
      hit_rsp_valid_q <= 1'b0;
      hit_rsp_data_q <= '0;
      for (int line = 0; line < LINES; line++) begin
        line_addr_q[line] <= '0;
        line_data_q[line] <= '0;
      end
    end else begin
      hit_rsp_valid_q <= 1'b0;

      case (state_q)
        IDLE: begin
          if (req_valid) begin
            pending_addr_q <= req_addr;
            pending_wdata_q <= req_wdata;
            if (req_write) begin
              state_q <= ISSUE_WRITE;
            end else if (req_hit) begin
              hit_rsp_valid_q <= 1'b1;
              hit_rsp_data_q <= line_data_q[req_index];
            end else begin
              state_q <= ISSUE_READ;
            end
          end
        end

        ISSUE_READ: begin
          if (arb_req_ready) state_q <= WAIT_READ;
        end

        WAIT_READ: begin
          if (arb_rsp_valid) begin
            state_q <= IDLE;
            if (!(foreign_snoop && (snoop_addr == pending_addr_q))) begin
              line_valid_q[pending_index] <= 1'b1;
              line_addr_q[pending_index] <= pending_addr_q;
              line_data_q[pending_index] <= arb_rsp_data;
            end
          end
        end

        ISSUE_WRITE: begin
          // The SRAM commits the write on this edge. Update a write hit at the same time, and leave
          // write misses unallocated.
          if (arb_req_ready) begin
            state_q <= WAIT_WRITE;
            if (pending_hit) line_data_q[pending_index] <= pending_wdata_q;
          end
        end

        WAIT_WRITE: begin
          if (arb_rsp_valid) state_q <= IDLE;
        end

        default: state_q <= IDLE;
      endcase

      // Placed last so a foreign write's invalidation wins over any update to the same line.
      if (snoop_hit) line_valid_q[snoop_index] <= 1'b0;
    end
  end
endmodule
