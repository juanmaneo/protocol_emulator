// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Direct-mapped, write-through, no-write-allocate cache for one br_sram_arbiter client. Each line
// holds one 16-bit SRAM word. LINES must be a power of two from 1 to 64. The line index is the low
// address bits, and the tag is the full 6-bit word address.
//
// The client port has the same handshake as an arbiter client: a request is accepted on a rising
// edge when req_valid and req_ready are both high, and rsp_valid/rsp_data identify the response
// during a later cycle, with no response backpressure. A read hit leaves req_ready high, so hits
// can be accepted in consecutive cycles. A miss or a write holds req_ready low until its response,
// so at most one of them is outstanding.
//
// Response timing, counted from the accept cycle c. A read hit responds in cycle c+2. The line is
// captured on the edge that ends cycle c+1 (hit_rsp_data_q), and the hit does not use the arbiter.
// A read miss or a write goes through the arbiter. Accepted in cycle c and granted in cycle c+1, its
// response comes in cycle c+3. Accepted in cycle c+1 (after a hit), it is issued from cycle c+2 and
// responds in cycle c+4 or later. A write response is the word written, since the SRAM is
// write-through. Hits accepted in consecutive cycles respond in consecutive cycles.
//
// Response collisions. A hit's response in cycle c+2 must not share the bus with an arbiter
// response, which would belong to a grant in cycle c. This cache is idle in cycle c, so it is not
// granted then. The parent must not grant another client in cycle c either: br_bridge hides clients
// 1 to 3 from the arbiter in every cycle a client 0 read is accepted, hit or miss.
//
// Coherence, from the arbiter's timing. The arbiter grants one client per cycle. Let this cache's
// miss be granted in cycle g. The SRAM samples the read on the edge that ends cycle g, so the
// data is the set of words committed on earlier edges, and the response arrives in cycle g+2.
// A foreign write granted in cycle w commits on the edge that ends cycle w, and the snoop is high
// in that same cycle:
//   w <= g-1:  committed before the read samples the SRAM, so the read returns the new word. The
//              fill is kept, and the line is valid with the new word.
//   w = g+1:   committed on the edge that ends cycle g+1, the same edge rdata_q captures the macro
//              output. The macro output still holds the word read in cycle g, so the response is
//              the old word. That order is valid (the read precedes the write), but the fill would
//              be stale. The snoop sets poison_q in WAIT_READ, and the fill is dropped.
//   w = g+2:   committed on the edge that ends the response cycle, the same edge the fill would be
//              written. pending_snoop is high in that cycle, so the fill is blocked.
//   w >= g+3:  committed after the fill. The line is valid by then, so the snoop invalidates it on
//              the edge that commits the write.
// Only the g+1 and g+2 cases need extra handling, and each needs its own check: poison_q for the
// first, and the combinational pending_snoop for the second. poison_q is cleared when the next
// request is accepted.
//
// A hit accepted in cycle c captures its line on the edge that ends cycle c+1. Only fills and
// write-hit updates change line data, and neither can happen while the cache is idle, so the word
// captured is the one the line held in cycle c. A foreign write granted in cycle c or c+1 still
// invalidates the line, but the hit returns the older word. That order is valid: the write commits
// no earlier than the edge that accepts the read, so the read is ordered before it. A foreign write
// granted before cycle c has already invalidated the line, so the request is a miss instead.
//
// Snoops from CLIENT_ID are this cache's own write. They are ignored here because the cache
// updates its own write-hit line when the arbiter grants that write.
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
  logic                   poison_q;
  logic                   hit_wait_q;
  logic                   hit_rsp_valid_q;
  logic [15:0]            hit_rsp_data_q;

  logic [INDEX_WIDTH-1:0] req_index;
  logic [INDEX_WIDTH-1:0] pending_index;
  logic [INDEX_WIDTH-1:0] snoop_index;
  logic                   req_hit;
  logic                   pending_hit;
  logic                   foreign_snoop;
  logic                   pending_snoop;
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
    pending_snoop = foreign_snoop && (snoop_addr == pending_addr_q);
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
      poison_q <= 1'b0;
      hit_wait_q <= 1'b0;
      hit_rsp_valid_q <= 1'b0;
      hit_rsp_data_q <= '0;
      for (int line = 0; line < LINES; line++) begin
        line_addr_q[line] <= '0;
        line_data_q[line] <= '0;
      end
    end else begin
      hit_wait_q <= 1'b0;
      hit_rsp_valid_q <= hit_wait_q;
      if (hit_wait_q) hit_rsp_data_q <= line_data_q[pending_index];

      case (state_q)
        IDLE: begin
          if (req_valid) begin
            pending_addr_q <= req_addr;
            pending_wdata_q <= req_wdata;
            poison_q <= 1'b0;
            if (req_write) begin
              state_q <= ISSUE_WRITE;
            end else if (req_hit) begin
              hit_wait_q <= 1'b1;
            end else begin
              state_q <= ISSUE_READ;
            end
          end
        end

        ISSUE_READ: begin
          if (arb_req_ready) state_q <= WAIT_READ;
        end

        WAIT_READ: begin
          // A foreign write committed on the edge that ends the cycle after the grant, so the
          // response is the old word and the fill must be dropped.
          if (pending_snoop) poison_q <= 1'b1;
          if (arb_rsp_valid) begin
            state_q <= IDLE;
            if (!poison_q && !pending_snoop) begin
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
