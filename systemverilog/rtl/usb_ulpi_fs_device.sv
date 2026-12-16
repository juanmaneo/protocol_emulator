// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Enumerating FS peripheral with autonomous EP0 and bulk IN/OUT, no CPU timing
// dependency. sys_session_reset explicitly cancels partial/application records.
module usb_ulpi_fs_device #(
    parameter int MAX_PACKET_BYTES = 64,
    parameter int ENDPOINT = 1,
    parameter int VENDOR_ID = 0,
    parameter int PRODUCT_ID = 0,
    parameter int DEVICE_BCD = 256,
    parameter int MAX_POWER_MA = 100,
    parameter int CONFIG_TIMEOUT_CYCLES = 1024,
    parameter int RESET_SE0_CYCLES = 60000,
    parameter int RESPONSE_DELAY_CYCLES = 10,
    parameter int RESPONSE_START_CYCLES = 30,
    parameter int TOKEN_WAIT_CYCLES = 96,
    parameter int ACK_WAIT_CYCLES = 4096
) (
    input  logic       sys_clk,
    input  logic       phy_clk,
    (* veryl_shared_sync_reset *) input logic rst_n,
    input  logic       sys_attach,
    input  logic [7:0] ulpi_data_i,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [7:0] ulpi_data_o,
    output logic       ulpi_data_oe,
    output logic       ulpi_stp,
    output logic       sys_phy_ready,
    output logic [1:0] sys_phy_error,
    output logic       sys_attached,
    output logic       sys_bus_reset,
    output logic       sys_configured,
    output logic [6:0] sys_address,
    output logic [1:0] sys_halt,
    output logic       sys_online,
    output logic       sys_session_reset,
    output logic [2:0] sys_fault,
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
  logic attach_meta_q;
  logic attach_sync_q;
  logic phy_ready;
  logic [1:0] phy_error;
  logic attached;
  logic bus_reset;
  logic register_busy;
  logic [7:0] register_data;
  logic register_oe;
  logic register_stp;
  logic [7:0] frontend_data;
  logic frontend_oe;
  logic frontend_stp;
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
  logic configured;
  logic [6:0] address;
  logic [1:0] halt;
  logic [2:0] fault;
  logic session_change;
  logic engine_rst_n;
  logic phy_mailbox_rst_n;
  logic sys_mailbox_rst_n;
  logic flush_q;
  logic flush_released_q;
  logic flush_again_q;
  logic flush_ack_q;
  logic flush_ack_meta_q;
  logic flush_ack_sync_q;
  logic flush_meta_q;
  logic flush_sync_q;
  logic phy_online;
  logic [17:0] status_meta_q;
  logic [17:0] status_sync_q;
  logic in_source_ready;
  logic in_valid;
  logic in_ready;
  logic [9:0] in_word;
  logic result_valid;
  logic result_ready;
  logic result_error;
  logic out_valid;
  logic out_ready;
  logic [9:0] out_word;
  logic out_sink_valid;
  logic result_sink_valid;

  assign engine_rst_n = rst_n && attached && !bus_reset;
  // Keep PHY source data stable until the system has observed cancellation.
  assign phy_mailbox_rst_n = rst_n && !(flush_q && flush_ack_sync_q);
  assign sys_mailbox_rst_n = rst_n && !flush_sync_q;
  assign phy_online = engine_rst_n && !flush_q && !flush_ack_sync_q && !flush_again_q && !session_change;
  assign sys_online = rst_n && !flush_sync_q && !flush_ack_q && sys_configured;
  assign sys_in_ready = sys_online && !sys_halt[1] && in_source_ready;
  assign sys_out_valid = sys_online && out_sink_valid;
  assign sys_in_result_valid = sys_online && result_sink_valid;

  // Four-phase reset barrier: both mailbox ends are reset before either side
  // can use them again. EP0 never waits for this application-only barrier.
  always_ff @(posedge phy_clk) begin
    if (!rst_n) begin
      attach_meta_q <= 1'b0;
      attach_sync_q <= 1'b0;
      flush_ack_meta_q <= 1'b0;
      flush_ack_sync_q <= 1'b0;
      flush_q <= 1'b1;
      flush_released_q <= 1'b0;
      flush_again_q <= 1'b0;
    end else begin
      (* veryl_cdc = "sys_clk -> phy_clk : sys_attach" *)
      attach_meta_q <= sys_attach;
      attach_sync_q <= attach_meta_q;
      (* veryl_cdc = "sys_clk -> phy_clk : flush_ack_q" *)
      flush_ack_meta_q <= flush_ack_q;
      flush_ack_sync_q <= flush_ack_meta_q;
      if (flush_q) begin
        if (engine_rst_n && flush_ack_sync_q) begin
          flush_q <= 1'b0;
          flush_released_q <= 1'b1;
        end
      end else if (flush_released_q) begin
        if (!engine_rst_n || session_change) flush_again_q <= 1'b1;
        if (!flush_ack_sync_q) begin
          flush_released_q <= 1'b0;
          if (flush_again_q || !engine_rst_n || session_change) flush_q <= 1'b1;
          flush_again_q <= 1'b0;
        end
      end else if (!engine_rst_n || session_change) flush_q <= 1'b1;
    end
  end
  always_ff @(posedge sys_clk) begin
    if (!rst_n) begin
      flush_meta_q <= 1'b1;
      flush_sync_q <= 1'b1;
      flush_ack_q <= 1'b0;
      sys_session_reset <= 1'b0;
      status_meta_q <= 18'd0;
      status_sync_q <= 18'd0;
    end else begin
      (* veryl_cdc = "phy_clk -> sys_clk : flush_q" *)
      flush_meta_q <= flush_q;
      flush_sync_q <= flush_meta_q;
      flush_ack_q <= flush_sync_q;
      sys_session_reset <= flush_sync_q && !flush_ack_q;
      (* veryl_cdc = "phy_clk -> sys_clk : fault, halt, address, configured, bus_reset, attached, phy_error, phy_ready" *)
      status_meta_q <= {fault, halt, address, configured, bus_reset, attached, phy_error, phy_ready};
      status_sync_q <= status_meta_q;
    end
  end
  assign {sys_fault, sys_halt, sys_address, sys_configured, sys_bus_reset,
          sys_attached, sys_phy_error, sys_phy_ready} = rst_n ? status_sync_q : 18'd0;

  usb_ulpi_fs_device_phy #(.CONFIG_TIMEOUT_CYCLES(CONFIG_TIMEOUT_CYCLES), .RESET_SE0_CYCLES(RESET_SE0_CYCLES)) phy_control (
      .clk(phy_clk), .rst_n, .attach_enable(attach_sync_q), .tx_busy(phy_tx_active),
      .rx_cmd_valid(phy_rx_cmd_valid), .rx_cmd(phy_rx_cmd),
      .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o(register_data), .ulpi_data_oe(register_oe), .ulpi_stp(register_stp),
      .register_busy, .ready(phy_ready), .error(phy_error), .attached, .bus_reset
  );
  usb_ulpi_fs_frontend frontend (
      .clk(phy_clk), .rst_n, .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o(frontend_data), .ulpi_data_oe(frontend_oe), .ulpi_stp(frontend_stp),
      .tx_allow(engine_rst_n && !register_busy), .tx_valid, .tx_ready, .tx_data, .tx_last,
      .tx_abort(tx_abort || !engine_rst_n), .tx_busy(phy_tx_active), .tx_done, .tx_status,
      .rx_start, .rx_valid, .rx_ready(1'b1), .rx_data, .rx_end, .rx_error,
      .rx_cmd_valid(phy_rx_cmd_valid), .rx_cmd(phy_rx_cmd)
  );
  usb_ulpi_fs_device_engine #(
      .MAX_PACKET_BYTES(MAX_PACKET_BYTES), .ENDPOINT(ENDPOINT), .VENDOR_ID(VENDOR_ID),
      .PRODUCT_ID(PRODUCT_ID), .DEVICE_BCD(DEVICE_BCD), .MAX_POWER_MA(MAX_POWER_MA),
      .RESPONSE_DELAY_CYCLES(RESPONSE_DELAY_CYCLES), .RESPONSE_START_CYCLES(RESPONSE_START_CYCLES),
      .TOKEN_WAIT_CYCLES(TOKEN_WAIT_CYCLES), .ACK_WAIT_CYCLES(ACK_WAIT_CYCLES)
  ) engine (
      .clk(phy_clk), .rst_n(engine_rst_n), .app_online(phy_online),
      .configured, .device_address(address), .endpoint_halt(halt), .session_change,
      .in_valid, .in_ready, .in_data(in_word[7:0]), .in_last(in_word[8]), .in_empty(in_word[9]),
      .in_result_valid(result_valid), .in_result_ready(result_ready), .in_result_error(result_error),
      .out_valid, .out_ready, .out_data(out_word[7:0]), .out_last(out_word[8]), .out_empty(out_word[9]),
      .rx_start, .rx_valid, .rx_data, .rx_end, .rx_error,
      .tx_valid, .tx_ready, .tx_data, .tx_last, .tx_abort,
      .tx_done, .tx_status, .ulpi_dir, .ulpi_nxt, .fault
  );
  usb_ulpi_fs_session_mailbox #(.WIDTH(10)) in_crossing (
      .src_clk(sys_clk), .dst_clk(phy_clk), .src_rst_n(sys_mailbox_rst_n), .dst_rst_n(phy_mailbox_rst_n),
      .src_valid(sys_in_valid && sys_online && !sys_halt[1]), .src_ready(in_source_ready),
      .src_data({sys_in_empty, sys_in_last, sys_in_data}),
      .dst_valid(in_valid), .dst_ready(in_ready), .dst_data(in_word)
  );
  usb_ulpi_fs_session_mailbox #(.WIDTH(10)) out_crossing (
      .src_clk(phy_clk), .dst_clk(sys_clk), .src_rst_n(phy_mailbox_rst_n), .dst_rst_n(sys_mailbox_rst_n),
      .src_valid(out_valid), .src_ready(out_ready), .src_data(out_word),
      .dst_valid(out_sink_valid), .dst_ready(sys_out_ready && sys_online),
      .dst_data({sys_out_empty, sys_out_last, sys_out_data})
  );
  usb_ulpi_fs_session_mailbox #(.WIDTH(1)) result_crossing (
      .src_clk(phy_clk), .dst_clk(sys_clk), .src_rst_n(phy_mailbox_rst_n), .dst_rst_n(sys_mailbox_rst_n),
      .src_valid(result_valid), .src_ready(result_ready), .src_data(result_error),
      .dst_valid(result_sink_valid), .dst_ready(sys_in_result_ready && sys_online), .dst_data(sys_in_result_error)
  );
  assign ulpi_data_o = register_busy ? register_data : frontend_data;
  assign ulpi_data_oe = register_busy ? register_oe : frontend_oe;
  assign ulpi_stp = register_busy ? register_stp : frontend_stp;
endmodule
