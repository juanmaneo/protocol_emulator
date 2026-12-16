// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Opt-in controller-facing packet link: PHY startup, unchanged FS/LS packet
// buffer, and elastic CDC. This is not a USB transaction/endpoint controller.
// sys_* ports use sys_clk; phy_* ports and pads use phy_clk. Common reset must
// be sampled by both clocks. RX overflow is sticky until that common reset.
module usb_ulpi_fs_cdc_link #(
    parameter int MAX_PACKET_BYTES = 128,
    parameter bit LOW_SPEED = 1'b0,
    parameter int CONFIG_TIMEOUT_CYCLES = 1024
) (
    input  logic       sys_clk,
    input  logic       phy_clk,
    (* veryl_shared_sync_reset *) input logic rst_n,
    input  logic [7:0] ulpi_data_i,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [7:0] ulpi_data_o,
    output logic       ulpi_data_oe,
    output logic       ulpi_stp,
    output logic       sys_phy_ready,
    output logic [1:0] sys_phy_error,
    input  logic       sys_tx_valid,
    output logic       sys_tx_ready,
    input  logic [7:0] sys_tx_data,
    input  logic       sys_tx_last,
    output logic       sys_tx_result_valid,
    input  logic       sys_tx_result_ready,
    output logic [2:0] sys_tx_result_status,
    output logic       sys_rx_valid,
    input  logic       sys_rx_ready,
    output logic [7:0] sys_rx_data,
    output logic       sys_rx_last,
    output logic       sys_rx_empty,
    output logic [1:0] sys_rx_error,
    output logic       sys_rx_overflow,
    input  logic       phy_tx_allow,
    input  logic       phy_tx_abort,
    output logic       phy_tx_active,
    output logic       phy_rx_cmd_valid,
    output logic [7:0] phy_rx_cmd
);
  logic config_ready;
  logic [1:0] config_error;
  logic [7:0] config_data;
  logic config_oe;
  logic config_stp;
  logic [7:0] buffer_data_i;
  logic buffer_nxt;
  logic buffer_tx_ready;
  logic buffer_rx_cmd_valid;
  logic [7:0] buffer_rx_cmd;
  logic [7:0] buffer_data;
  logic buffer_oe;
  logic buffer_stp;
  logic tx_mailbox_ready;
  logic tx_valid;
  logic tx_ready;
  logic [8:0] tx_word;
  logic result_valid;
  logic result_ready;
  logic [2:0] result_status;
  logic rx_valid;
  logic rx_ready;
  logic [7:0] rx_data;
  logic rx_last;
  logic rx_empty;
  logic [1:0] rx_error;
  logic rx_overflow;
  // Mark both stages as synchronizers in the eventual board constraints.
  logic [3:0] status_meta_q;
  logic [3:0] status_sync_q;

  usb_ulpi_phy_config #(
      .LOW_SPEED(LOW_SPEED), .TIMEOUT_CYCLES(CONFIG_TIMEOUT_CYCLES)
  ) config_engine (
      .clk(phy_clk), .rst_n, .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o(config_data), .ulpi_data_oe(config_oe), .ulpi_stp(config_stp),
      .ready(config_ready), .error(config_error)
  );
  // Acquire actual DIR history during setup without interpreting register
  // traffic as packets. The first post-read RxCmd can arrive with DIR still high.
  assign buffer_data_i = config_ready ? ulpi_data_i : 8'h00;
  assign buffer_nxt = config_ready && ulpi_nxt;
  assign tx_ready = config_ready && buffer_tx_ready;
  assign phy_rx_cmd_valid = config_ready && buffer_rx_cmd_valid;
  assign phy_rx_cmd = phy_rx_cmd_valid ? buffer_rx_cmd : 8'h00;
  assign ulpi_data_o = config_ready ? buffer_data : config_data;
  assign ulpi_data_oe = config_ready ? buffer_oe : config_oe;
  assign ulpi_stp = config_ready ? buffer_stp : config_stp;

  // These status bits only rise from zero and remain latched until common reset.
  // No multi-bit counter or changing data word is synchronized this way.
  always_ff @(posedge sys_clk) begin
    if (!rst_n) begin
      status_meta_q <= 4'b0000;
      status_sync_q <= 4'b0000;
    end else begin
      (* veryl_cdc = "phy_clk -> sys_clk : rx_overflow, config_error, config_ready" *)
      status_meta_q <= {rx_overflow, config_error, config_ready};
      status_sync_q <= status_meta_q;
    end
  end
  assign sys_phy_ready = rst_n && status_sync_q[0];
  assign sys_phy_error = rst_n ? status_sync_q[2:1] : 2'b00;
  assign sys_rx_overflow = rst_n && status_sync_q[3];
  assign sys_tx_ready = sys_phy_ready && tx_mailbox_ready;

  usb_ulpi_cdc_mailbox #(.WIDTH(9)) tx_crossing (
      .src_clk(sys_clk), .dst_clk(phy_clk), .rst_n,
      .src_valid(sys_tx_valid && sys_phy_ready), .src_ready(tx_mailbox_ready),
      .src_data({sys_tx_last, sys_tx_data}),
      .dst_valid(tx_valid), .dst_ready(tx_ready), .dst_data(tx_word)
  );
  usb_ulpi_cdc_mailbox #(.WIDTH(3)) result_crossing (
      .src_clk(phy_clk), .dst_clk(sys_clk), .rst_n,
      .src_valid(result_valid), .src_ready(result_ready), .src_data(result_status),
      .dst_valid(sys_tx_result_valid), .dst_ready(sys_tx_result_ready),
      .dst_data(sys_tx_result_status)
  );
  usb_ulpi_cdc_mailbox #(.WIDTH(12)) rx_crossing (
      .src_clk(phy_clk), .dst_clk(sys_clk), .rst_n,
      .src_valid(rx_valid), .src_ready(rx_ready),
      .src_data({rx_error, rx_empty, rx_last, rx_data}),
      .dst_valid(sys_rx_valid), .dst_ready(sys_rx_ready),
      .dst_data({sys_rx_error, sys_rx_empty, sys_rx_last, sys_rx_data})
  );
  usb_ulpi_fs_packet_buffer #(.MAX_PACKET_BYTES(MAX_PACKET_BYTES)) packet_buffer (
      .clk(phy_clk), .rst_n, .ulpi_data_i(buffer_data_i), .ulpi_dir, .ulpi_nxt(buffer_nxt),
      .ulpi_data_o(buffer_data), .ulpi_data_oe(buffer_oe), .ulpi_stp(buffer_stp),
      .tx_allow(config_ready && phy_tx_allow), .tx_abort(phy_tx_abort),
      .tx_valid(config_ready && tx_valid), .tx_ready(buffer_tx_ready),
      .tx_data(tx_word[7:0]), .tx_last(tx_word[8]),
      .tx_active(phy_tx_active), .tx_result_valid(result_valid),
      .tx_result_ready(result_ready), .tx_result_status(result_status),
      .rx_valid, .rx_ready, .rx_data, .rx_last, .rx_empty, .rx_error, .rx_overflow,
      .rx_overflow_clear(1'b0), .rx_cmd_valid(buffer_rx_cmd_valid), .rx_cmd(buffer_rx_cmd)
  );
endmodule
