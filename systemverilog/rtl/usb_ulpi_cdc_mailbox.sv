// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One outstanding bundled-data transfer, with two-flop request/ack synchronizers.
// Both clocks must run during common synchronous reset; independent resets are
// NOT supported. Constrain the bundled bus and synchronizers at physical design.
module usb_ulpi_cdc_mailbox #(
    parameter int WIDTH = 8
) (
    input  logic             src_clk,
    input  logic             dst_clk,
    (* veryl_shared_sync_reset *) input logic rst_n,
    input  logic             src_valid,
    output logic             src_ready,
    input  logic [WIDTH-1:0] src_data,
    output logic             dst_valid,
    input  logic             dst_ready,
    output logic [WIDTH-1:0] dst_data
);
  if (WIDTH < 1) begin : g_bad_width
    $error("usb_ulpi_cdc_mailbox WIDTH must be at least 1");
  end
  logic [WIDTH-1:0] data_q;
  logic request_q;
  logic acknowledge_q;
  // Board constraints must mark these two chains as synchronizers and prevent
  // retiming; source CDC-intent metadata does not supply physical constraints.
  logic [1:0] request_sync_q;
  logic [1:0] acknowledge_sync_q;
  logic [1:0] src_release_q;
  logic [1:0] dst_release_q;

  assign src_ready = rst_n && src_release_q[1] && (request_q == acknowledge_sync_q[1]);
  assign dst_valid = rst_n && dst_release_q[1] && (request_sync_q[1] != acknowledge_q);
  // RTL parsers accept this metadata on a procedural, not continuous, assignment.
  always_comb begin
    (* veryl_cdc = "src_clk -> dst_clk : data_q" *)
    dst_data = dst_valid ? data_q : '0;
  end

  // data_q cannot change again until the destination consumes it and the ACK
  // traverses two source edges. It has settled before the request becomes valid.
  always_ff @(posedge src_clk) begin
    if (!rst_n) begin
      src_release_q <= 2'b00;
      acknowledge_sync_q <= 2'b00;
      request_q <= 1'b0;
      data_q <= '0;
    end else begin
      src_release_q <= {src_release_q[0], 1'b1};
      (* veryl_cdc = "dst_clk -> src_clk : acknowledge_q" *)
      acknowledge_sync_q <= {acknowledge_sync_q[0], acknowledge_q};
      if (src_valid && src_ready) begin
        data_q <= src_data;
        request_q <= !request_q;
      end
    end
  end

  always_ff @(posedge dst_clk) begin
    if (!rst_n) begin
      dst_release_q <= 2'b00;
      request_sync_q <= 2'b00;
      acknowledge_q <= 1'b0;
    end else begin
      dst_release_q <= {dst_release_q[0], 1'b1};
      (* veryl_cdc = "src_clk -> dst_clk : request_q" *)
      request_sync_q <= {request_sync_q[0], request_q};
      if (dst_valid && dst_ready) acknowledge_q <= request_sync_q[1];
    end
  end
endmodule
