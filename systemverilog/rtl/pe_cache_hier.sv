// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Three-level data cache hierarchy for the lockstep 32-bit grid: four tiny CPUs (CPU k holds bits
// 8k+7:8k), each two 4-bit ALU slices (slice s = 2k+j holds bits 4s+3:4s). All levels are
// pe_cache (direct-mapped, write-through, no write allocate, one request outstanding):
//   L1: eight, one per slice, each line a 4-bit nibble (slice s, nibble 4s+3:4s);
//   L2: four, one per tiny CPU, each line a byte;
//   L3: one, each line a full 32-bit word, behind pe_cache_bridge, which splits an access into two
//       16-bit accesses (low half first) to client 0 of bridge addr[6:5].
// Word address addr[6:0] is in bridge addr[6:5] at 16-bit words {addr[4:0], 1'b0} (bits 15:0) and
// {addr[4:0], 1'b1} (bits 31:16). Every level indexes with the low address bits, so a level only
// hits on what the level below has evicted if it has more lines: the defaults double per level.
//
// The CPU port is one 32-bit request. The slices run in lockstep, so all eight L1s see the same
// requests and the same invalidations and keep identical tags and valid bits: they hit or miss
// together. That agreement is enforced rather than assumed:
// - The CPU request is accepted only when all eight L1s are ready, and responds only when all
//   eight respond.
// - L2 k takes a request only when both of its L1s request (the AND of their up valids). Both are
//   granted together, so a disagreeing slice stalls the hierarchy instead of drifting.
// - L3 takes a request only when all four L2s request. In the grid that AND (and the L3 grant
//   coming back) crosses the U from CPU to CPU, like the carry chain.
// The request address and write flag of L2 k come from its even L1, and those of L3 from L2 0;
// the other copies are identical (tb_pe_cache_hier checks every copy, every cycle). Responses fan
// back out: L3 returns 32 bits, L2 k returns byte k to both its L1s, and L1 slice j of CPU k keeps
// nibble j of that byte.
//
// Coherence: client 0 of every bridge is this hierarchy. A bridge snoop from client 0 is our own
// write and is ignored (every level already updated its line on a write hit). A snoop from client
// 1 to 3 on bridge b at 16-bit word w is a foreign write to 32-bit word {b, w[5:1]}, broadcast as
// an invalidation to every level (up to four per cycle, one per bridge). A fill that overlaps a
// matching invalidation is not stored at that level (see pe_cache).
//
// Known limitation: a 32-bit read is two 16-bit SRAM reads, low half first, so the returned word
// can be torn. A single foreign write cannot tear it: the result equals the array just before or
// just after that write. Two writes, one to each half, can: if the low write lands after the low
// read and before the high write, and the high write lands before the high read, the result has the
// old low half and the new high half, a state the array never held. Other clients write 16 bits at
// a time, so 32-bit atomicity is not defined for them anyway. No level caches a torn result: a
// foreign write that commits to a level's pending word after the level accepts the request, and
// no later than the edge ending the response cycle, stops that level's fill. A write that commits
// on the accept edge is seen by the level below's read, so it cannot stale the fill.
// The two reads lie inside every level's pending window, so a later read that starts after both
// halves are written sees both new halves.
module pe_cache_hier #(
    parameter int L1_LINES = 1,
    parameter int L2_LINES = 2,
    parameter int L3_LINES = 4
) (
    input  logic             clk,
    input  logic             rst_n,

    // CPU port, driven by the CPU (pe_cpu32) or a testbench.
    input  logic             req_valid,
    input  logic             req_write,
    input  logic [6:0]       req_addr,
    input  logic [31:0]      req_wdata,
    output logic             req_ready,
    output logic             rsp_valid,
    output logic [31:0]      rsp_data,

    // Client 0 of bridge b.
    output logic [3:0]       br_req_valid,
    output logic [3:0]       br_req_write,
    output logic [3:0][5:0]  br_req_addr,
    output logic [3:0][15:0] br_req_wdata,
    input  logic [3:0]       br_req_ready,
    input  logic [3:0]       br_rsp_valid,
    input  logic [3:0][15:0] br_rsp_data,

    // Write snoops of bridge b.
    input  logic [3:0]       snoop_valid,
    input  logic [3:0][5:0]  snoop_addr,
    input  logic [3:0][1:0]  snoop_client
);
  if (!(L1_LINES < L2_LINES && L2_LINES < L3_LINES)) begin : g_bad_order
    $error("pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES");
  end

  logic [3:0]       inv_valid;
  logic [3:0][4:0]  inv_addr;

  logic             l1_req_valid;
  logic [7:0]       l1_req_ready;
  logic [7:0]       l1_rsp_valid;
  logic [7:0][3:0]  l1_rsp_data;
  logic [7:0]       l1_up_valid;
  logic [7:0]       l1_up_write;
  logic [7:0][6:0]  l1_up_addr;
  logic [7:0][3:0]  l1_up_wdata;

  logic [3:0]       l2_req_valid;
  logic [3:0]       l2_req_ready;
  logic [3:0]       l2_rsp_valid;
  logic [3:0][7:0]  l2_rsp_data;
  logic [3:0]       l2_up_valid;
  logic [3:0]       l2_up_write;
  logic [3:0][6:0]  l2_up_addr;
  logic [3:0][7:0]  l2_up_wdata;

  logic             l3_req_valid;
  logic             l3_req_ready;
  logic             l3_rsp_valid;
  logic [31:0]      l3_rsp_data;
  logic             l3_up_valid;
  logic             l3_up_write;
  logic [6:0]       l3_up_addr;
  logic [31:0]      l3_up_wdata;
  logic             l3_up_ready;
  logic             l3_up_rsp_valid;
  logic [31:0]      l3_up_rsp_data;

  for (genvar b = 0; b < 4; b++) begin : g_snoop
    assign inv_valid[b] = snoop_valid[b] && (snoop_client[b] != 2'd0);
    assign inv_addr[b] = snoop_addr[b][5:1];
  end

  assign req_ready = &l1_req_ready;
  assign l1_req_valid = req_valid && req_ready;
  assign rsp_valid = &l1_rsp_valid;
  assign rsp_data = l1_rsp_data;

  for (genvar s = 0; s < 8; s++) begin : g_l1
    pe_cache #(
        .DATA_W(4),
        .LINES (L1_LINES)
    ) u_l1 (
        .clk,
        .rst_n,
        .req_valid   (l1_req_valid),
        .req_write   (req_write),
        .req_addr    (req_addr),
        .req_wdata   (req_wdata[4*s+:4]),
        .req_ready   (l1_req_ready[s]),
        .rsp_valid   (l1_rsp_valid[s]),
        .rsp_data    (l1_rsp_data[s]),
        .up_req_valid(l1_up_valid[s]),
        .up_req_write(l1_up_write[s]),
        .up_req_addr (l1_up_addr[s]),
        .up_req_wdata(l1_up_wdata[s]),
        .up_req_ready(l2_req_valid[s/2] && l2_req_ready[s/2]),
        .up_rsp_valid(l2_rsp_valid[s/2]),
        .up_rsp_data (l2_rsp_data[s/2][4*(s%2)+:4]),
        .inv_valid,
        .inv_addr
    );
  end

  for (genvar k = 0; k < 4; k++) begin : g_l2
    assign l2_req_valid[k] = l1_up_valid[2*k] && l1_up_valid[2*k+1];

    pe_cache #(
        .DATA_W(8),
        .LINES (L2_LINES)
    ) u_l2 (
        .clk,
        .rst_n,
        .req_valid   (l2_req_valid[k]),
        .req_write   (l1_up_write[2*k]),
        .req_addr    (l1_up_addr[2*k]),
        .req_wdata   ({l1_up_wdata[2*k+1], l1_up_wdata[2*k]}),
        .req_ready   (l2_req_ready[k]),
        .rsp_valid   (l2_rsp_valid[k]),
        .rsp_data    (l2_rsp_data[k]),
        .up_req_valid(l2_up_valid[k]),
        .up_req_write(l2_up_write[k]),
        .up_req_addr (l2_up_addr[k]),
        .up_req_wdata(l2_up_wdata[k]),
        .up_req_ready(l3_req_valid && l3_req_ready),
        .up_rsp_valid(l3_rsp_valid),
        .up_rsp_data (l3_rsp_data[8*k+:8]),
        .inv_valid,
        .inv_addr
    );
  end

  assign l3_req_valid = &l2_up_valid;

  pe_cache #(
      .DATA_W(32),
      .LINES (L3_LINES)
  ) u_l3 (
      .clk,
      .rst_n,
      .req_valid   (l3_req_valid),
      .req_write   (l2_up_write[0]),
      .req_addr    (l2_up_addr[0]),
      .req_wdata   (l2_up_wdata),
      .req_ready   (l3_req_ready),
      .rsp_valid   (l3_rsp_valid),
      .rsp_data    (l3_rsp_data),
      .up_req_valid(l3_up_valid),
      .up_req_write(l3_up_write),
      .up_req_addr (l3_up_addr),
      .up_req_wdata(l3_up_wdata),
      .up_req_ready(l3_up_ready),
      .up_rsp_valid(l3_up_rsp_valid),
      .up_rsp_data (l3_up_rsp_data),
      .inv_valid,
      .inv_addr
  );

  pe_cache_bridge u_bridge_port (
      .clk,
      .rst_n,
      .req_valid   (l3_up_valid),
      .req_write   (l3_up_write),
      .req_addr    (l3_up_addr),
      .req_wdata   (l3_up_wdata),
      .req_ready   (l3_up_ready),
      .rsp_valid   (l3_up_rsp_valid),
      .rsp_data    (l3_up_rsp_data),
      .br_req_valid,
      .br_req_write,
      .br_req_addr,
      .br_req_wdata,
      .br_req_ready,
      .br_rsp_valid,
      .br_rsp_data
  );

  // Word-select bit 0 of each snoop (a foreign write to either half invalidates the whole word),
  // and the redundant lockstep copies of the request address and write flag.
  wire _unused = &{snoop_addr[0][0], snoop_addr[1][0], snoop_addr[2][0], snoop_addr[3][0],
                   l1_up_write[7], l1_up_write[5], l1_up_write[3], l1_up_write[1],
                   l1_up_addr[7], l1_up_addr[5], l1_up_addr[3], l1_up_addr[1],
                   l2_up_write[3:1], l2_up_addr[3:1], 1'b0};
endmodule
