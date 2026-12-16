// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Optional configured full-speed bulk backend, not an enumerating USB device.
// Automatic responses run on phy_clk; only complete application records cross
// to sys_clk. Both clocks must run during the common synchronous reset.
module usb_ulpi_fs_bulk_device #(
    parameter int MAX_PACKET_BYTES = 64,
    parameter int ENDPOINT = 1,
    parameter int CONFIG_TIMEOUT_CYCLES = 1024,
    parameter int RESPONSE_DELAY_CYCLES = 10,
    parameter int RESPONSE_START_CYCLES = 30,
    parameter int TOKEN_WAIT_CYCLES = 96,
    parameter int ACK_WAIT_CYCLES = 4096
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
    output logic [2:0] sys_fault,
    input  logic       sys_cfg_valid,
    output logic       sys_cfg_ready,
    input  logic [10:0] sys_cfg_data,
    output logic       sys_cfg_done_valid,
    input  logic       sys_cfg_done_ready,
    input  logic       sys_in_valid,
    output logic       sys_in_ready,
    input  logic [7:0] sys_in_data,
    input  logic       sys_in_last,
    input  logic       sys_in_empty,
    output logic       sys_in_result_valid,
    input  logic       sys_in_result_ready,
    output logic       sys_in_result_error,
    output logic       sys_out_valid,
    input  logic       sys_out_ready,
    output logic [7:0] sys_out_data,
    output logic       sys_out_last,
    output logic       sys_out_empty,
    output logic       phy_tx_active,
    output logic       phy_rx_cmd_valid,
    output logic [7:0] phy_rx_cmd
);
  logic config_ready;
  logic [1:0] config_error;
  logic [7:0] config_data;
  logic config_oe;
  logic config_stp;
  logic [7:0] frontend_data;
  logic frontend_oe;
  logic frontend_stp;
  logic frontend_cmd_valid;
  logic [7:0] frontend_cmd;
  logic rx_start;
  logic rx_valid;
  logic [7:0] rx_data;
  logic rx_end;
  logic [1:0] rx_error;
  logic tx_valid;
  logic tx_ready;
  logic [7:0] tx_data;
  logic tx_last;
  logic tx_abort;
  logic tx_done;
  logic [2:0] tx_status;
  logic cfg_valid;
  logic cfg_ready;
  logic cfg_consume;
  logic [10:0] cfg_data;
  logic cfg_source_ready;
  logic cfg_ack_ready;
  logic cfg_ack_data;
  logic cfg_busy_q;
  logic in_enabled_q;
  logic pending_in_enabled_q;
  logic in_source_ready;
  logic in_valid;
  logic in_ready;
  logic [9:0] in_word;
  logic in_result_valid;
  logic in_result_ready;
  logic in_result_error;
  logic out_valid;
  logic out_ready;
  logic [7:0] out_data;
  logic out_last;
  logic out_empty;
  logic [2:0] fault;
  logic [5:0] status_meta_q;
  logic [5:0] status_sync_q;

  usb_ulpi_phy_config #(.LOW_SPEED(1'b0), .TIMEOUT_CYCLES(CONFIG_TIMEOUT_CYCLES)) setup_phy (
      .clk(phy_clk), .rst_n, .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o(config_data), .ulpi_data_oe(config_oe), .ulpi_stp(config_stp),
      .ready(config_ready), .error(config_error)
  );
  usb_ulpi_fs_frontend frontend (
      .clk(phy_clk), .rst_n,
      .ulpi_data_i(config_ready ? ulpi_data_i : 8'h00), .ulpi_dir,
      .ulpi_nxt(config_ready && ulpi_nxt),
      .ulpi_data_o(frontend_data), .ulpi_data_oe(frontend_oe), .ulpi_stp(frontend_stp),
      .tx_allow(config_ready), .tx_valid, .tx_ready, .tx_data, .tx_last, .tx_abort,
      .tx_busy(phy_tx_active), .tx_done, .tx_status,
      .rx_start, .rx_valid, .rx_ready(1'b1), .rx_data, .rx_end, .rx_error,
      .rx_cmd_valid(frontend_cmd_valid), .rx_cmd(frontend_cmd)
  );
  usb_ulpi_fs_bulk_engine #(
      .MAX_PACKET_BYTES(MAX_PACKET_BYTES), .ENDPOINT(ENDPOINT),
      .RESPONSE_DELAY_CYCLES(RESPONSE_DELAY_CYCLES),
      .RESPONSE_START_CYCLES(RESPONSE_START_CYCLES),
      .TOKEN_WAIT_CYCLES(TOKEN_WAIT_CYCLES), .ACK_WAIT_CYCLES(ACK_WAIT_CYCLES)
  ) endpoint_engine (
      .clk(phy_clk), .rst_n,
      .cfg_valid(cfg_valid && config_ready && cfg_ack_ready && out_ready && in_result_ready),
            .cfg_ready, .cfg_data,
      .in_valid, .in_ready, .in_data(in_word[7:0]), .in_last(in_word[8]), .in_empty(in_word[9]),
      .in_result_valid, .in_result_ready, .in_result_error,
      .out_valid, .out_ready, .out_data, .out_last, .out_empty,
      .rx_start, .rx_valid, .rx_data, .rx_end, .rx_error,
      .tx_valid, .tx_ready, .tx_data, .tx_last, .tx_abort,
      .tx_busy(phy_tx_active), .tx_done, .tx_status, .ulpi_dir, .ulpi_nxt, .fault
  );
  assign cfg_consume = cfg_ready && config_ready && cfg_ack_ready && out_ready && in_result_ready;
  usb_ulpi_cdc_mailbox #(.WIDTH(11)) cfg_crossing (
      .src_clk(sys_clk), .dst_clk(phy_clk), .rst_n,
      .src_valid(sys_cfg_valid && sys_phy_ready && !cfg_busy_q), .src_ready(cfg_source_ready),
      .src_data(sys_cfg_data), .dst_valid(cfg_valid), .dst_ready(cfg_consume), .dst_data(cfg_data)
  );
  usb_ulpi_cdc_mailbox #(.WIDTH(1)) cfg_ack_crossing (
      .src_clk(phy_clk), .dst_clk(sys_clk), .rst_n,
      .src_valid(cfg_valid && cfg_consume), .src_ready(cfg_ack_ready), .src_data(1'b1),
      .dst_valid(sys_cfg_done_valid), .dst_ready(sys_cfg_done_ready), .dst_data(cfg_ack_data)
  );
  usb_ulpi_cdc_mailbox #(.WIDTH(10)) in_crossing (
      .src_clk(sys_clk), .dst_clk(phy_clk), .rst_n,
      .src_valid(sys_in_valid && sys_phy_ready && in_enabled_q && !cfg_busy_q && !sys_cfg_valid),
            .src_ready(in_source_ready),
      .src_data({sys_in_empty, sys_in_last, sys_in_data}),
      .dst_valid(in_valid), .dst_ready(in_ready), .dst_data(in_word)
  );
  usb_ulpi_cdc_mailbox #(.WIDTH(1)) result_crossing (
      .src_clk(phy_clk), .dst_clk(sys_clk), .rst_n,
      .src_valid(in_result_valid), .src_ready(in_result_ready), .src_data(in_result_error),
      .dst_valid(sys_in_result_valid), .dst_ready(sys_in_result_ready), .dst_data(sys_in_result_error)
  );
  usb_ulpi_cdc_mailbox #(.WIDTH(10)) out_crossing (
      .src_clk(phy_clk), .dst_clk(sys_clk), .rst_n,
      .src_valid(out_valid), .src_ready(out_ready), .src_data({out_empty, out_last, out_data}),
      .dst_valid(sys_out_valid), .dst_ready(sys_out_ready),
      .dst_data({sys_out_empty, sys_out_last, sys_out_data})
  );
  assign ulpi_data_o = config_ready ? frontend_data : config_data;
  assign ulpi_data_oe = config_ready ? frontend_oe : config_oe;
  assign ulpi_stp = config_ready ? frontend_stp : config_stp;
  assign phy_rx_cmd_valid = config_ready && frontend_cmd_valid;
  assign phy_rx_cmd = phy_rx_cmd_valid ? frontend_cmd : 8'h00;
  assign sys_cfg_ready = sys_phy_ready && cfg_source_ready && !cfg_busy_q;
  assign sys_in_ready = sys_phy_ready && in_enabled_q && in_source_ready && !cfg_busy_q && !sys_cfg_valid;
  assign sys_phy_ready = rst_n && status_sync_q[0];
  assign sys_phy_error = rst_n ? status_sync_q[2:1] : 2'b00;
  assign sys_fault = rst_n ? status_sync_q[5:3] : 3'b000;
  // Consume the constant acknowledgement data, while keeping the public API an event.
  logic unused_cfg_ack;
  assign unused_cfg_ack = cfg_ack_data;
  always_ff @(posedge sys_clk) begin
    if (!rst_n) begin
      cfg_busy_q <= 1'b0;
      in_enabled_q <= 1'b0;
      pending_in_enabled_q <= 1'b0;
    end else begin
      if (sys_cfg_done_valid && sys_cfg_done_ready) begin
        cfg_busy_q <= 1'b0;
        in_enabled_q <= pending_in_enabled_q;
      end
      if (sys_cfg_valid && sys_cfg_ready) begin
        cfg_busy_q <= 1'b1;
        pending_in_enabled_q <= sys_cfg_data[7] && !sys_cfg_data[9] && (sys_cfg_data[6:0] != 0);
      end
    end
  end
  always_ff @(posedge sys_clk) begin
    if (!rst_n) begin
      status_meta_q <= 6'b0;
      status_sync_q <= 6'b0;
    end else begin
      (* veryl_cdc = "phy_clk -> sys_clk : fault, config_error, config_ready" *)
      status_meta_q <= {fault, config_error, config_ready};
      status_sync_q <= status_meta_q;
    end
  end
endmodule
