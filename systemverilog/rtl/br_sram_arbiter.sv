// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Round-robin arbitration for four clients sharing one 64 x 16 single-port SRAM.
// req_ready is the selected client's grant. A request is accepted on a rising edge when req_valid
// and req_ready are both high. Call that cycle g: the SRAM performs the access on the edge that
// ends it. The read data is captured in rdata_q on the edge that ends cycle g+1, because the
// macro's clock-to-data delay is about half a cycle at 96 MHz. rsp_valid and rsp_data identify the
// response during cycle g+2, so a response comes two cycles after its grant. There is no response
// backpressure. A write's response is the word just written, since the SRAM is write-through.
//
// Cache coherence: the arbiter sees every accepted write, so it broadcasts one. snoop_valid is
// high during the cycle an accepted write drives the SRAM port (its grant cycle), snoop_addr is the
// word being written, and snoop_client is the writer. The write commits on the rising edge that ends
// that cycle. The broadcast is combinational, so every cache sees it in the same cycle and
// invalidates its copy on that edge. The writer's own cache uses snoop_client to tell its own write
// apart. A read returns the words committed before its grant edge, but its response arrives in
// cycle g+2. A write granted in cycle g+1 or g+2 therefore commits while the read is still in
// flight, and a cache filling from that read must catch it (see br_cache).
module br_sram_arbiter (
    input  logic         clk,
    input  logic         rst_n,
    input  logic [3:0]   req_valid,
    input  logic [3:0]   req_write,
    input  logic [3:0][5:0] req_addr,
    input  logic [3:0][15:0] req_wdata,
    output logic [3:0]   req_ready,
    output logic [3:0]   rsp_valid,
    output logic [15:0]  rsp_data,
    output logic         snoop_valid,
    output logic [5:0]   snoop_addr,
    output logic [1:0]   snoop_client,
    output logic         sram_ce,
    output logic         sram_we,
    output logic [5:0]   sram_addr,
    output logic [15:0]  sram_wdata,
    input  logic [15:0]  sram_rdata
);
  logic [1:0]  rr_start_q;
  logic        sram_valid_q;
  logic [1:0]  sram_owner_q;
  logic        response_valid_q;
  logic [1:0]  response_owner_q;
  logic [15:0] rdata_q;
  logic [1:0]  selected_owner;
  logic        selected_valid;
  logic [1:0]  candidate;

  always_comb begin
    req_ready = '0;
    sram_ce = 1'b0;
    sram_we = 1'b0;
    sram_addr = '0;
    sram_wdata = '0;
    selected_owner = rr_start_q;
    selected_valid = 1'b0;
    candidate = '0;

    if (rst_n) begin
      // The two-bit sum wraps from client 3 back to client 0.
      for (int offset = 0; offset < 4; offset = offset + 1) begin
        candidate = rr_start_q + 2'(offset);
        if (!selected_valid && req_valid[candidate]) begin
          selected_valid = 1'b1;
          selected_owner = candidate;
          req_ready[candidate] = 1'b1;
          sram_ce = 1'b1;
          sram_we = req_write[candidate];
          sram_addr = req_addr[candidate];
          if (req_write[candidate]) sram_wdata = req_wdata[candidate];
        end
      end
    end
  end

  always_comb begin
    rsp_valid = '0;
    if (response_valid_q) rsp_valid[response_owner_q] = 1'b1;
  end

  // The macro output settles about half a cycle after the access edge, so rdata_q samples it at the
  // end of the cycle after the grant. The clients see rdata_q in the response cycle.
  always_ff @(posedge clk) begin
    rdata_q <= sram_rdata;
  end

  assign rsp_data = rdata_q;

  // The write commits on the rising edge that ends the grant cycle. The broadcast is combinational,
  // so caches see it in that same cycle and invalidate on that edge.
  assign snoop_valid = sram_ce & sram_we;
  assign snoop_addr = sram_addr;
  assign snoop_client = selected_owner;

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rr_start_q <= 2'd0;
      sram_valid_q <= 1'b0;
      sram_owner_q <= 2'd0;
      response_valid_q <= 1'b0;
      response_owner_q <= 2'd0;
    end else begin
      sram_valid_q <= selected_valid;
      if (selected_valid) begin
        sram_owner_q <= selected_owner;
        rr_start_q <= selected_owner + 2'd1;
      end
      response_valid_q <= sram_valid_q;
      if (sram_valid_q) response_owner_q <= sram_owner_q;
    end
  end
endmodule
