// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Round-robin arbitration for four clients sharing one 64 x 16 single-port SRAM.
// req_ready is the selected client's grant. A request is accepted on a rising edge when
// req_valid and req_ready are both high. rsp_valid and rsp_data identify the SRAM response
// during the following cycle; there is no response backpressure.
//
// Cache coherence: the arbiter sees every accepted write, so it broadcasts one. snoop_valid is
// high during the cycle an accepted write drives the SRAM port, snoop_addr is the word being
// written, and snoop_client is the writer. A cache holding that word invalidates its line on the
// same rising edge that commits the write, so no cache can return a stale word afterwards. The
// writer's own cache uses snoop_client to tell its own write apart from another client's.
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
  logic [1:0] rr_start_q;
  logic [1:0] response_owner_q;
  logic       response_valid_q;
  logic [1:0] selected_owner;
  logic       selected_valid;
  logic [1:0] candidate;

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

  assign rsp_data = sram_rdata;

  // The write reaches the SRAM on the next rising edge, so the broadcast is combinational and
  // lands on that same edge.
  assign snoop_valid = sram_ce & sram_we;
  assign snoop_addr = sram_addr;
  assign snoop_client = selected_owner;

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rr_start_q <= 2'd0;
      response_owner_q <= 2'd0;
      response_valid_q <= 1'b0;
    end else begin
      response_valid_q <= selected_valid;
      if (selected_valid) begin
        response_owner_q <= selected_owner;
        rr_start_q <= selected_owner + 2'd1;
      end
    end
  end
endmodule
