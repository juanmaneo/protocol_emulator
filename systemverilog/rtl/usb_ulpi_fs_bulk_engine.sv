// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One FS bulk endpoint pair. All ports are synchronous to the 60 MHz PHY clock.
// The raw receive stream is provisional; only CRC-validated payload is published.
// The PHY supplies decoded bytes and RxError (including stuffing/framing errors).
// See docs/usb_ulpi.md for response budgets, configuration and retry contracts.
module usb_ulpi_fs_bulk_engine #(
    parameter int MAX_PACKET_BYTES = 64,
    parameter int ENDPOINT = 1,
    parameter int RESPONSE_DELAY_CYCLES = 10,
    parameter int RESPONSE_START_CYCLES = 30,
    parameter int TOKEN_WAIT_CYCLES = 96,
    parameter int ACK_WAIT_CYCLES = 4096
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       cfg_valid,
    output logic       cfg_ready,
    input  logic [10:0] cfg_data,
    input  logic       in_valid,
    output logic       in_ready,
    input  logic [7:0] in_data,
    input  logic       in_last,
    input  logic       in_empty,
    output logic       in_result_valid,
    input  logic       in_result_ready,
    output logic       in_result_error,
    output logic       out_valid,
    input  logic       out_ready,
    output logic [7:0] out_data,
    output logic       out_last,
    output logic       out_empty,
    input  logic       rx_start,
    input  logic       rx_valid,
    input  logic [7:0] rx_data,
    input  logic       rx_end,
    input  logic [1:0] rx_error,
    output logic       tx_valid,
    input  logic       tx_ready,
    output logic [7:0] tx_data,
    output logic       tx_last,
    output logic       tx_abort,
    input  logic       tx_busy,
    input  logic       tx_done,
    input  logic [2:0] tx_status,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [2:0] fault
);
  if ((MAX_PACKET_BYTES != 8) && (MAX_PACKET_BYTES != 16) &&
      (MAX_PACKET_BYTES != 32) && (MAX_PACKET_BYTES != 64)) begin : g_bad_size
    $error("usb_ulpi_fs_bulk_engine packet size must be 8, 16, 32 or 64");
  end
  if ((ENDPOINT < 1) || (ENDPOINT > 15)) begin : g_bad_endpoint
    $error("usb_ulpi_fs_bulk_engine endpoint must be 1 through 15");
  end
  if ((RESPONSE_DELAY_CYCLES < 10) ||
      (RESPONSE_START_CYCLES <= RESPONSE_DELAY_CYCLES + 3) ||
      (RESPONSE_START_CYCLES > 35) || (TOKEN_WAIT_CYCLES < 40) ||
      (ACK_WAIT_CYCLES < (MAX_PACKET_BYTES + 3) * 47 + 128)) begin : g_bad_timing
    $error("usb_ulpi_fs_bulk_engine invalid 60 MHz response/wait budget");
  end
  localparam int INDEX_WIDTH = $clog2(MAX_PACKET_BYTES);
  localparam logic [3:0] EP_NUMBER = 4'(ENDPOINT);
  typedef enum logic [1:0] {RESP_IDLE, RESP_DELAY, RESP_SEND, RESP_FINISH} response_t;
  response_t response_q;
  logic enabled_q;
  logic [6:0] address_q;
  logic halt_out_q;
  logic halt_in_q;
  logic out_toggle_q;
  logic in_toggle_q;
  logic [7:0] capture_mem [MAX_PACKET_BYTES];
  logic [MAX_PACKET_BYTES-1:0][7:0] out_mem;
  logic [7:0] in_mem [MAX_PACKET_BYTES];
  logic out_full_q;
  logic [6:0] out_length_q;
  logic [6:0] out_index_q;
  logic in_full_q;
  logic [6:0] in_length_q;
  logic [6:0] in_load_q;
  logic in_bad_q;
  logic [15:0] in_crc_q;
  logic [15:0] in_wire_crc_q;
  logic rx_active_q;
  logic [7:0] rx_pid_q;
  logic [7:0] rx_length_q;
  logic [15:0] rx_crc_q;
  logic [15:0] rx_token_q;
  logic token_pending_q;
  logic rx_out_candidate_q;
  logic ack_pending_q;
  logic rx_ack_candidate_q;
  logic [31:0] token_timer_q;
  logic [31:0] ack_timer_q;
  logic [31:0] response_timer_q;
  logic [7:0] response_pid_q;
  logic response_data_q;
  logic [6:0] send_index_q;
  logic prime_q;
  logic command_started_q;
  logic expired_q;
  logic packet_ok;
  logic data_ok;
  logic token_ok;
  logic [15:0] load_crc;
  logic [8:0][15:0] rx_crc_steps;
  logic [8:0][15:0] in_crc_steps;
  logic [11:0][4:0] token_crc_steps;

  // Fixed combinational polynomial division, LSB first on the USB byte stream.
  // Explicit stages also keep synthesis and source-lowering semantics identical.
  assign rx_crc_steps[0] = rx_crc_q;
  assign in_crc_steps[0] = in_crc_q;
  assign token_crc_steps[0] = 5'h1f;
  for (genvar bit_index = 0; bit_index < 8; bit_index = bit_index + 1) begin : g_crc16
    assign rx_crc_steps[bit_index+1] = (rx_crc_steps[bit_index][0] ^ rx_data[bit_index]) ?
        ((rx_crc_steps[bit_index] >> 1) ^ 16'ha001) : (rx_crc_steps[bit_index] >> 1);
    assign in_crc_steps[bit_index+1] = (in_crc_steps[bit_index][0] ^ in_data[bit_index]) ?
        ((in_crc_steps[bit_index] >> 1) ^ 16'ha001) : (in_crc_steps[bit_index] >> 1);
  end
  for (genvar bit_index = 0; bit_index < 11; bit_index = bit_index + 1) begin : g_crc5
    assign token_crc_steps[bit_index+1] = (token_crc_steps[bit_index][0] ^ rx_token_q[bit_index]) ?
        ((token_crc_steps[bit_index] >> 1) ^ 5'h14) : (token_crc_steps[bit_index] >> 1);
  end

  assign packet_ok = (rx_length_q != 0) && (rx_error == 0) &&
                     (rx_pid_q[7:4] == ~rx_pid_q[3:0]);
  assign data_ok = packet_ok && ((rx_pid_q == 8'hc3) || (rx_pid_q == 8'h4b)) &&
                   (rx_length_q >= 3) && (rx_length_q <= 8'(MAX_PACKET_BYTES + 3)) &&
                   (rx_crc_q == 16'hb001);
  assign token_ok = packet_ok && (rx_length_q == 3) &&
                    (rx_token_q[15:11] == ~token_crc_steps[11]);
  assign load_crc = in_crc_steps[8];
  assign cfg_ready = rst_n && !rx_active_q && !rx_start && !tx_busy &&
                     !out_full_q && !in_full_q && !in_result_valid &&
                     !in_valid && (in_load_q == 0) && (response_q == RESP_IDLE);
  assign in_ready = rst_n && enabled_q && !halt_in_q && !in_full_q && !in_result_valid &&
                    !(cfg_valid && cfg_ready);
  assign out_valid = rst_n && out_full_q && !(cfg_valid && cfg_ready);
  assign out_empty = out_valid && (out_length_q == 0);
  assign out_last = out_valid && (out_empty || (out_index_q + 1'b1 == out_length_q));
  assign out_data = (out_valid && !out_empty) ? out_mem[out_index_q[INDEX_WIDTH-1:0]] : 8'h00;
  assign tx_valid = rst_n && (response_q == RESP_SEND) && !rx_start && !expired_q &&
                    (command_started_q || (response_timer_q < 32'(RESPONSE_START_CYCLES - 1)));
  assign tx_last = tx_valid && (!response_data_q || (send_index_q == in_length_q + 7'd2));
  assign tx_abort = rst_n && expired_q;
  assign tx_data = !tx_valid ? 8'h00 :
                   ((!response_data_q || (send_index_q == 0)) ? response_pid_q :
                    ((send_index_q <= in_length_q) ? in_mem[INDEX_WIDTH'(send_index_q - 1'b1)] :
                     ((send_index_q == in_length_q + 1'b1) ? in_wire_crc_q[7:0] : in_wire_crc_q[15:8])));

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      enabled_q <= 1'b0;
      address_q <= 7'd0;
      halt_out_q <= 1'b0;
      halt_in_q <= 1'b0;
      out_toggle_q <= 1'b0;
      in_toggle_q <= 1'b0;
      out_full_q <= 1'b0;
      out_length_q <= 7'd0;
      out_index_q <= 7'd0;
      in_full_q <= 1'b0;
      in_length_q <= 7'd0;
      in_load_q <= 7'd0;
      in_bad_q <= 1'b0;
      in_crc_q <= 16'hffff;
      in_wire_crc_q <= 16'h0000;
      in_result_valid <= 1'b0;
      in_result_error <= 1'b0;
      rx_active_q <= 1'b0;
      rx_pid_q <= 8'h00;
      rx_length_q <= 8'd0;
      rx_crc_q <= 16'hffff;
      rx_token_q <= 16'h0000;
      token_pending_q <= 1'b0;
      rx_out_candidate_q <= 1'b0;
      ack_pending_q <= 1'b0;
      rx_ack_candidate_q <= 1'b0;
      token_timer_q <= 32'd0;
      ack_timer_q <= 32'd0;
      response_q <= RESP_IDLE;
      response_timer_q <= 32'd0;
      response_pid_q <= 8'h00;
      response_data_q <= 1'b0;
      send_index_q <= 7'd0;
      prime_q <= 1'b0;
      command_started_q <= 1'b0;
      expired_q <= 1'b0;
      fault <= 3'b000;
    end else begin
      if (in_result_valid && in_result_ready) in_result_valid <= 1'b0;
      if (out_valid && out_ready) begin
        if (out_last) begin
          out_full_q <= 1'b0;
          out_index_q <= 7'd0;
        end else out_index_q <= out_index_q + 1'b1;
      end
      if (in_valid && in_ready) begin
        if (in_load_q < 7'(MAX_PACKET_BYTES)) begin
          in_mem[in_load_q[INDEX_WIDTH-1:0]] <= in_data;
          in_load_q <= in_load_q + 1'b1;
          in_crc_q <= load_crc;
        end else in_bad_q <= 1'b1;
        if (in_empty && (!in_last || (in_load_q != 0))) in_bad_q <= 1'b1;
        if (in_last) begin
          in_load_q <= 7'd0;
          in_bad_q <= 1'b0;
          in_crc_q <= 16'hffff;
          if (in_bad_q || (in_load_q == 7'(MAX_PACKET_BYTES)) ||
              (in_empty && (in_load_q != 0))) begin
            in_result_valid <= 1'b1;
            in_result_error <= 1'b1;
            fault[2] <= 1'b1;
          end else begin
            in_length_q <= in_empty ? 7'd0 : (in_load_q + 1'b1);
            in_wire_crc_q <= in_empty ? 16'h0000 : ~load_crc;
            in_full_q <= 1'b1;
          end
        end
      end

      if (token_pending_q) begin
        if (token_timer_q >= 32'(TOKEN_WAIT_CYCLES - 1)) token_pending_q <= 1'b0;
        else token_timer_q <= token_timer_q + 1'b1;
      end
      if (ack_pending_q) begin
        if (ack_timer_q >= 32'(ACK_WAIT_CYCLES - 1)) ack_pending_q <= 1'b0;
        else ack_timer_q <= ack_timer_q + 1'b1;
      end
      if (rx_start) begin
        rx_active_q <= 1'b1;
        rx_pid_q <= 8'h00;
        rx_length_q <= 8'd0;
        rx_crc_q <= 16'hffff;
        rx_token_q <= 16'h0000;
        rx_out_candidate_q <= token_pending_q && (token_timer_q < 32'(TOKEN_WAIT_CYCLES - 1));
        rx_ack_candidate_q <= ack_pending_q && (ack_timer_q < 32'(ACK_WAIT_CYCLES - 1));
        token_pending_q <= 1'b0;
        ack_pending_q <= 1'b0;
        // Never launch a queued reply into a newer receive transaction.
        if ((response_q == RESP_DELAY) ||
            ((response_q == RESP_SEND) && (send_index_q == 0))) response_q <= RESP_IDLE;
      end
      if (rx_valid && rx_active_q) begin
        if (rx_length_q < 8'(MAX_PACKET_BYTES + 4)) rx_length_q <= rx_length_q + 1'b1;
        if (rx_length_q == 0) rx_pid_q <= rx_data;
        else begin
          rx_crc_q <= rx_crc_steps[8];
          if (rx_length_q == 1) rx_token_q[7:0] <= rx_data;
          if (rx_length_q == 2) rx_token_q[15:8] <= rx_data;
          if (rx_length_q <= 8'(MAX_PACKET_BYTES))
            capture_mem[INDEX_WIDTH'(rx_length_q - 1'b1)] <= rx_data;
        end
      end
      if (rx_end && rx_active_q) begin
        rx_active_q <= 1'b0;
        if (!packet_ok ||
            (((rx_pid_q == 8'hc3) || (rx_pid_q == 8'h4b)) && !data_ok) ||
            (((rx_pid_q == 8'he1) || (rx_pid_q == 8'h69) ||
              (rx_pid_q == 8'ha5) || (rx_pid_q == 8'h2d)) && !token_ok)) fault[0] <= 1'b1;
        if (enabled_q && token_ok && (rx_token_q[6:0] == address_q) &&
            (rx_token_q[10:7] == EP_NUMBER)) begin
          if (rx_pid_q == 8'he1) begin
            token_pending_q <= 1'b1;
            token_timer_q <= 32'd0;
          end else if ((rx_pid_q == 8'h69) && (response_q == RESP_IDLE)) begin
            response_q <= RESP_DELAY;
            response_timer_q <= 32'd0;
            response_data_q <= !halt_in_q && in_full_q;
            response_pid_q <= halt_in_q ? 8'h1e :
                              (in_full_q ? (in_toggle_q ? 8'h4b : 8'hc3) : 8'h5a);
          end
        end
        if (enabled_q && rx_out_candidate_q && data_ok && (response_q == RESP_IDLE)) begin
          response_q <= RESP_DELAY;
          response_timer_q <= 32'd0;
          response_data_q <= 1'b0;
          if (halt_out_q) response_pid_q <= 8'h1e;
          else if ((rx_pid_q == 8'h4b) != out_toggle_q) response_pid_q <= 8'hd2;
          else if (out_full_q) response_pid_q <= 8'h5a;
          else begin
            response_pid_q <= 8'hd2;
            out_full_q <= 1'b1;
            out_length_q <= 7'(rx_length_q - 8'd3);
            out_index_q <= 7'd0;
            out_toggle_q <= !out_toggle_q;
            for (int index = 0; index < MAX_PACKET_BYTES; index = index + 1)
              out_mem[index] <= capture_mem[index];
          end
        end
        if (enabled_q && rx_ack_candidate_q && packet_ok &&
            (rx_pid_q == 8'hd2) && (rx_length_q == 1) && in_full_q) begin
          in_full_q <= 1'b0;
          in_toggle_q <= !in_toggle_q;
          in_result_valid <= 1'b1;
          in_result_error <= 1'b0;
        end
      end

      if (response_q != RESP_IDLE) begin
        if (!command_started_q && (response_timer_q < 32'(RESPONSE_START_CYCLES)))
          response_timer_q <= response_timer_q + 1'b1;
        if (!command_started_q && (response_timer_q >= 32'(RESPONSE_START_CYCLES - 1))) begin
          fault[1] <= 1'b1;
          if ((response_q == RESP_DELAY) ||
              ((response_q == RESP_SEND) && (send_index_q == 0))) response_q <= RESP_IDLE;
          else expired_q <= 1'b1;
        end
      end
      case (response_q)
        RESP_IDLE: begin
          send_index_q <= 7'd0;
          prime_q <= 1'b0;
          command_started_q <= 1'b0;
          expired_q <= 1'b0;
        end
        RESP_DELAY: begin
          if (response_timer_q == 32'(RESPONSE_DELAY_CYCLES - 1)) response_q <= RESP_SEND;
        end
        RESP_SEND: begin
          if (tx_valid && tx_ready) begin
            if (send_index_q == 0) prime_q <= 1'b1;
            send_index_q <= send_index_q + 1'b1;
            if (tx_last) response_q <= RESP_FINISH;
          end
        end
        default: begin end
      endcase
      // The frontend's mandatory PRIME cycle cannot accept the TX command.
      if (prime_q) prime_q <= 1'b0;
      else if ((send_index_q != 0) && !command_started_q && !ulpi_dir && ulpi_nxt)
        command_started_q <= 1'b1;
      if (tx_done && (response_q != RESP_IDLE)) begin
        response_q <= RESP_IDLE;
        if (response_data_q && (tx_status == 0) && !expired_q) begin
          ack_pending_q <= 1'b1;
          ack_timer_q <= 32'd0;
        end
      end

      if (rx_start && ((response_q == RESP_DELAY) ||
          ((response_q == RESP_SEND) && (send_index_q == 0)))) response_q <= RESP_IDLE;

      // Reconfigure only after complete packets/results drain. Common reset is
      // the destructive cancellation path; no published packet can be cut short.
      // EP0/status-stage policy and bus-reset detection belong to the controller.
      if (cfg_valid && cfg_ready) begin
        address_q <= cfg_data[6:0];
        enabled_q <= cfg_data[7] && (cfg_data[6:0] != 0);
        halt_out_q <= cfg_data[8];
        halt_in_q <= cfg_data[9];
        if (cfg_data[10] || (address_q != cfg_data[6:0]) || !cfg_data[7] || !enabled_q) begin
          out_toggle_q <= 1'b0;
          in_toggle_q <= 1'b0;
        end else begin
          if (halt_out_q && !cfg_data[8]) out_toggle_q <= 1'b0;
          if (halt_in_q && !cfg_data[9]) in_toggle_q <= 1'b0;
        end
        out_full_q <= 1'b0;
        in_full_q <= 1'b0;
        in_result_valid <= 1'b0;
        in_load_q <= 7'd0;
        in_bad_q <= 1'b0;
        in_crc_q <= 16'hffff;
        token_pending_q <= 1'b0;
        ack_pending_q <= 1'b0;
        rx_out_candidate_q <= 1'b0;
        rx_ack_candidate_q <= 1'b0;
      end
    end
  end
endmodule
