// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Bundled-data mailbox for the device's ordered session-reset barrier.
// Both domains must be quiesced/reset by that barrier before resuming traffic.
// Unlike the legacy common-reset mailbox, destination data is registered so
// source cancellation cannot mutate a word already held at the destination.
module usb_ulpi_fs_session_mailbox #(
    parameter int WIDTH = 8
) (
    input  logic             src_clk,
    input  logic             dst_clk,
    input  logic             src_rst_n,
    input  logic             dst_rst_n,
    input  logic             src_valid,
    output logic             src_ready,
    input  logic [WIDTH-1:0] src_data,
    output logic             dst_valid,
    input  logic             dst_ready,
    output logic [WIDTH-1:0] dst_data
);
  if (WIDTH < 1) begin : g_bad_width
    $error("usb_ulpi_fs_session_mailbox WIDTH must be positive");
  end
  logic [WIDTH-1:0] data_q;
  logic [WIDTH-1:0] destination_q;
  logic request_q;
  logic acknowledge_q;
  logic [1:0] request_sync_q;
  logic [1:0] acknowledge_sync_q;
  logic [1:0] src_release_q;
  logic [1:0] dst_release_q;
  logic full_q;
  assign src_ready = src_rst_n && src_release_q[1] && (request_q == acknowledge_sync_q[1]);
  assign dst_valid = dst_rst_n && full_q;
  assign dst_data = dst_valid ? destination_q : '0;
  always_ff @(posedge src_clk) begin
    if (!src_rst_n) begin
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
    if (!dst_rst_n) begin
      dst_release_q <= 2'b00;
      request_sync_q <= 2'b00;
      acknowledge_q <= 1'b0;
      destination_q <= '0;
      full_q <= 1'b0;
    end else begin
      dst_release_q <= {dst_release_q[0], 1'b1};
      (* veryl_cdc = "src_clk -> dst_clk : request_q" *)
      request_sync_q <= {request_sync_q[0], request_q};
      if (dst_release_q[1] && !full_q && (request_sync_q[1] != acknowledge_q)) begin
        (* veryl_cdc = "src_clk -> dst_clk : data_q" *)
        destination_q <= data_q;
        full_q <= 1'b1;
      end
      if (dst_valid && dst_ready) begin
        acknowledge_q <= request_sync_q[1];
        full_q <= 1'b0;
      end
    end
  end
endmodule
