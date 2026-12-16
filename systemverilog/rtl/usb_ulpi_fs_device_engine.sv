// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// FS peripheral: EP0 (8-byte packets) plus one bulk IN/OUT endpoint pair.
// All ports use the 60 MHz PHY clock. Reset cancels pending application work.
// Address/configuration/halt changes commit only after the status DATA1 is ACKed.
module usb_ulpi_fs_device_engine #(
    parameter int MAX_PACKET_BYTES = 64,
    parameter int ENDPOINT = 1,
    parameter int VENDOR_ID = 0,
    parameter int PRODUCT_ID = 0,
    parameter int DEVICE_BCD = 256,
    parameter int MAX_POWER_MA = 100,
    parameter int RESPONSE_DELAY_CYCLES = 10,
    parameter int RESPONSE_START_CYCLES = 30,
    parameter int TOKEN_WAIT_CYCLES = 96,
    parameter int ACK_WAIT_CYCLES = 4096
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       app_online,
    output logic       configured,
    output logic [6:0] device_address,
    output logic [1:0] endpoint_halt,
    output logic       session_change,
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

    input  logic       tx_done,
    input  logic [2:0] tx_status,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [2:0] fault
);
  if ((MAX_PACKET_BYTES != 8) && (MAX_PACKET_BYTES != 16) &&
      (MAX_PACKET_BYTES != 32) && (MAX_PACKET_BYTES != 64)) begin : g_bad_size
    $error("usb_ulpi_fs_device_engine packet size must be 8, 16, 32 or 64");
  end
  if ((ENDPOINT < 1) || (ENDPOINT > 15)) begin : g_bad_endpoint
    $error("usb_ulpi_fs_device_engine endpoint must be 1 through 15");
  end
  if ((RESPONSE_DELAY_CYCLES < 10) ||
      (RESPONSE_START_CYCLES <= RESPONSE_DELAY_CYCLES + 3) ||
      (RESPONSE_START_CYCLES > 35) || (TOKEN_WAIT_CYCLES < 40) ||
      (ACK_WAIT_CYCLES < (MAX_PACKET_BYTES + 3) * 47 + 128)) begin : g_bad_timing
    $error("usb_ulpi_fs_device_engine invalid 60 MHz response/wait budget");
  end
  if ((VENDOR_ID < 0) || (VENDOR_ID > 65535) || (PRODUCT_ID < 0) ||
      (PRODUCT_ID > 65535) || (DEVICE_BCD < 0) || (DEVICE_BCD > 65535) ||
      (MAX_POWER_MA < 0) || (MAX_POWER_MA > 500) || ((MAX_POWER_MA % 2) != 0)) begin : g_bad_identity
    $error("usb_ulpi_fs_device_engine invalid descriptor parameter");
  end
  localparam int INDEX_WIDTH = $clog2(MAX_PACKET_BYTES);
  localparam logic [3:0] EP_NUMBER = 4'(ENDPOINT);
  typedef enum logic [1:0] {RESP_IDLE, RESP_DELAY, RESP_SEND, RESP_FINISH} response_t;
  response_t response_q;
  typedef enum logic [2:0] {CTRL_IDLE, CTRL_DATA_IN, CTRL_STATUS_OUT, CTRL_STATUS_IN, CTRL_STALL} control_t;
  typedef enum logic [2:0] {SRC_DEVICE, SRC_CONFIG, SRC_LANGUAGE, SRC_STATUS, SRC_CONFIGURATION, SRC_INTERFACE} source_t;
  typedef enum logic [2:0] {ACT_NONE, ACT_ADDRESS, ACT_CONFIG, ACT_INTERFACE,
                          ACT_HALT_OUT, ACT_HALT_IN, ACT_CLEAR_OUT, ACT_CLEAR_IN} action_t;
  control_t control_q;
  source_t control_source_q;
  action_t control_action_q;
  logic [6:0] action_value_q;
  logic [7:0] control_mem [8];
  logic [5:0] control_total_q;
  logic [5:0] control_offset_q;
  logic [3:0] control_length_q;
  logic [3:0] control_load_q;
  logic control_prepare_q;
  logic control_ready_q;
  logic control_zlp_q;
  logic control_toggle_q;
  logic control_status_q;
  logic status_out_done_q;
  logic setup_pending_q;
  logic control_out_pending_q;
  logic rx_setup_candidate_q;
  logic rx_control_out_candidate_q;
  logic ack_control_q;
  logic rx_ack_control_q;
  logic response_control_q;
  logic [15:0] control_crc_q;
  logic [15:0] control_wire_crc_q;
  logic [8:0][15:0] control_crc_steps;
  logic [7:0] descriptor_byte;
  logic [5:0] descriptor_index;
  logic [15:0] setup_value;
  logic [15:0] setup_index;
  logic [15:0] setup_length;
  logic request_valid;
  source_t request_source;
  action_t request_action;
  logic [6:0] request_value;
  logic [5:0] request_length;
  logic request_read;
  logic request_zlp;
  logic request_status;
  logic [6:0] response_length;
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
  assign configured = rst_n && enabled_q;
  assign device_address = rst_n ? address_q : 7'd0;
  assign endpoint_halt = rst_n ? {halt_in_q, halt_out_q} : 2'b00;
  assign in_ready = rst_n && app_online && enabled_q && !halt_in_q && !in_full_q && !in_result_valid;
  assign out_valid = rst_n && app_online && out_full_q;
  assign out_empty = out_valid && (out_length_q == 0);
  assign out_last = out_valid && (out_empty || (out_index_q + 1'b1 == out_length_q));
  assign out_data = (out_valid && !out_empty) ? out_mem[out_index_q[INDEX_WIDTH-1:0]] : 8'h00;
  assign tx_valid = rst_n && (response_q == RESP_SEND) && !rx_start && !expired_q &&
                    (command_started_q || (response_timer_q < 32'(RESPONSE_START_CYCLES - 1)));
  assign response_length = response_control_q ? {3'b000, control_length_q} : in_length_q;
  assign tx_last = tx_valid && (!response_data_q || (send_index_q == response_length + 7'd2));
  assign tx_abort = rst_n && expired_q;
  assign tx_data = !tx_valid ? 8'h00 :
                   ((!response_data_q || (send_index_q == 0)) ? response_pid_q :
                    ((send_index_q <= response_length) ?
                     (response_control_q ? control_mem[3'(send_index_q - 1'b1)] : in_mem[INDEX_WIDTH'(send_index_q - 1'b1)]) :
                     ((send_index_q == response_length + 1'b1) ?
                      (response_control_q ? control_wire_crc_q[7:0] : in_wire_crc_q[7:0]) :
                      (response_control_q ? control_wire_crc_q[15:8] : in_wire_crc_q[15:8]))));

  assign setup_value = {capture_mem[3], capture_mem[2]};
  assign setup_index = {capture_mem[5], capture_mem[4]};
  assign setup_length = {capture_mem[7], capture_mem[6]};
  assign descriptor_index = control_offset_q + {2'b00, control_load_q};
  assign control_crc_steps[0] = control_crc_q;
  for (genvar bit_index = 0; bit_index < 8; bit_index = bit_index + 1) begin : g_control_crc
    assign control_crc_steps[bit_index+1] = (control_crc_steps[bit_index][0] ^ descriptor_byte[bit_index]) ?
        ((control_crc_steps[bit_index] >> 1) ^ 16'ha001) : (control_crc_steps[bit_index] >> 1);
  end

  // Fixed descriptors advertise only capabilities actually implemented here:
  // USB 2.0 FS, EP0=8, one bus-powered vendor interface, two bulk endpoints.
  always_comb begin
    descriptor_byte = 8'h00;
    case (control_source_q)
      SRC_DEVICE: begin
        case (descriptor_index)
          0: descriptor_byte = 8'd18;
          1: descriptor_byte = 8'd1;
          3: descriptor_byte = 8'h02;
          7: descriptor_byte = 8'd8;
          8: descriptor_byte = 8'(VENDOR_ID);
          9: descriptor_byte = 8'(VENDOR_ID >> 8);
          10: descriptor_byte = 8'(PRODUCT_ID);
          11: descriptor_byte = 8'(PRODUCT_ID >> 8);
          12: descriptor_byte = 8'(DEVICE_BCD);
          13: descriptor_byte = 8'(DEVICE_BCD >> 8);
          17: descriptor_byte = 8'd1;
          default: begin end
        endcase
      end
      SRC_CONFIG: begin
        case (descriptor_index)
          0, 9: descriptor_byte = 8'd9;
          1: descriptor_byte = 8'd2;
          2: descriptor_byte = 8'd32;
          4, 5: descriptor_byte = 8'd1;
          7: descriptor_byte = 8'h80;
          8: descriptor_byte = 8'(MAX_POWER_MA / 2);
          10: descriptor_byte = 8'd4;
          13: descriptor_byte = 8'd2;
          14: descriptor_byte = 8'hff;
          18, 25: descriptor_byte = 8'd7;
          19, 26: descriptor_byte = 8'd5;
          20: descriptor_byte = {4'h0, EP_NUMBER};
          27: descriptor_byte = {4'h8, EP_NUMBER};
          21, 28: descriptor_byte = 8'd2;
          22, 29: descriptor_byte = 8'(MAX_PACKET_BYTES);
          default: begin end
        endcase
      end
      SRC_LANGUAGE: begin
        case (descriptor_index)
          0: descriptor_byte = 8'd4;
          1: descriptor_byte = 8'd3;
          2: descriptor_byte = 8'h09;
          3: descriptor_byte = 8'h04;
          default: begin end
        endcase
      end
      SRC_STATUS: descriptor_byte = (descriptor_index == 0) ? {7'b0, control_status_q} : 8'h00;
      SRC_CONFIGURATION: descriptor_byte = {7'b0, enabled_q};
      default: descriptor_byte = 8'h00;
    endcase
  end

  // Validate every field, including recipient, direction, reserved bytes and
  // current device state. Unsupported class/vendor/qualifier requests STALL.
  always_comb begin
    request_valid = 1'b0;
    request_read = 1'b0;
    request_source = SRC_STATUS;
    request_action = ACT_NONE;
    request_value = 7'd0;
    request_length = 6'd0;
    request_zlp = 1'b0;
    request_status = 1'b0;
    case ({capture_mem[0], capture_mem[1]})
      16'h8006: begin
        request_read = 1'b1;
        if ((setup_value == 16'h0100) && (setup_index == 0)) begin
          request_valid = 1'b1; request_source = SRC_DEVICE; request_length = 6'd18;
        end else if ((setup_value == 16'h0200) && (setup_index == 0)) begin
          request_valid = 1'b1; request_source = SRC_CONFIG; request_length = 6'd32;
        end else if ((setup_value == 16'h0300) && (setup_index == 0)) begin
          request_valid = 1'b1; request_source = SRC_LANGUAGE; request_length = 6'd4;
        end
        request_zlp = (setup_length > {10'd0, request_length}) && ((request_length % 8) == 0);
        if (setup_length < {10'd0, request_length}) request_length = 6'(setup_length);
      end
      16'h0005: begin
        request_valid = !enabled_q && (setup_value <= 127) && (setup_index == 0) && (setup_length == 0);
        request_action = ACT_ADDRESS; request_value = 7'(setup_value);
      end
      16'h8000: begin
        request_valid = (setup_value == 0) && (setup_index == 0) && (setup_length == 2);
        request_read = 1'b1; request_length = 6'd2;
      end
      16'h8100: begin
        request_valid = enabled_q && (setup_value == 0) && (setup_index == 0) && (setup_length == 2);
        request_read = 1'b1; request_length = 6'd2;
      end
      16'h8200: begin
        request_valid = (setup_value == 0) && (setup_length == 2) &&
                        ((setup_index == 0) || (setup_index == 16'h0080) ||
                         (enabled_q && ((setup_index == 16'(ENDPOINT)) || (setup_index == (16'h0080 | 16'(ENDPOINT))))));
        request_read = 1'b1; request_length = 6'd2;
        request_status = (setup_index == 16'(ENDPOINT)) ? halt_out_q :
                         ((setup_index == (16'h0080 | 16'(ENDPOINT))) ? halt_in_q : 1'b0);
      end
      16'h8008: begin
        request_valid = (address_q != 0) && (setup_value == 0) && (setup_index == 0) && (setup_length == 1);
        request_read = 1'b1; request_source = SRC_CONFIGURATION; request_length = 6'd1;
      end
      16'h0009: begin
        request_valid = (address_q != 0) && (setup_value <= 1) && (setup_index == 0) && (setup_length == 0);
        request_action = ACT_CONFIG; request_value = 7'(setup_value);
      end
      16'h810a: begin
        request_valid = enabled_q && (setup_value == 0) && (setup_index == 0) && (setup_length == 1);
        request_read = 1'b1; request_source = SRC_INTERFACE; request_length = 6'd1;
      end
      16'h010b: begin
        request_valid = enabled_q && (setup_value == 0) && (setup_index == 0) && (setup_length == 0);
        request_action = ACT_INTERFACE;
      end
      16'h0203, 16'h0201: begin
        request_valid = enabled_q && (setup_value == 0) && (setup_length == 0) &&
                        ((setup_index == 16'(ENDPOINT)) || (setup_index == (16'h0080 | 16'(ENDPOINT))));
        if (capture_mem[1] == 8'd3) begin
          if ((setup_index & 16'h0080) != 0) request_action = ACT_HALT_IN;
          else request_action = ACT_HALT_OUT;
        end else begin
          if ((setup_index & 16'h0080) != 0) request_action = ACT_CLEAR_IN;
          else request_action = ACT_CLEAR_OUT;
        end
      end
      default: begin end
    endcase
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      control_q <= CTRL_IDLE;
      control_source_q <= SRC_DEVICE;
      control_action_q <= ACT_NONE;
      action_value_q <= 7'd0;
      control_total_q <= 6'd0;
      control_offset_q <= 6'd0;
      control_length_q <= 4'd0;
      control_load_q <= 4'd0;
      control_prepare_q <= 1'b0;
      control_ready_q <= 1'b0;
      control_zlp_q <= 1'b0;
      control_toggle_q <= 1'b1;
      control_status_q <= 1'b0;
      status_out_done_q <= 1'b0;
      setup_pending_q <= 1'b0;
      control_out_pending_q <= 1'b0;
      rx_setup_candidate_q <= 1'b0;
      rx_control_out_candidate_q <= 1'b0;
      ack_control_q <= 1'b0;
      rx_ack_control_q <= 1'b0;
      response_control_q <= 1'b0;
      control_crc_q <= 16'hffff;
      control_wire_crc_q <= 16'h0000;
      session_change <= 1'b0;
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
      session_change <= 1'b0;
      if (control_prepare_q) begin
        if (control_load_q == control_length_q) begin
          control_wire_crc_q <= ~control_crc_q;
          control_prepare_q <= 1'b0;
          control_ready_q <= 1'b1;
        end else begin
          control_mem[control_load_q[2:0]] <= descriptor_byte;
          control_crc_q <= control_crc_steps[8];
          control_load_q <= control_load_q + 1'b1;
        end
      end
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

      if (token_pending_q || setup_pending_q || control_out_pending_q) begin
        if (token_timer_q >= 32'(TOKEN_WAIT_CYCLES - 1)) begin
          token_pending_q <= 1'b0;
          setup_pending_q <= 1'b0;
          control_out_pending_q <= 1'b0;
        end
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
        rx_ack_control_q <= ack_control_q;
        rx_setup_candidate_q <= setup_pending_q && (token_timer_q < 32'(TOKEN_WAIT_CYCLES - 1));
        rx_control_out_candidate_q <= control_out_pending_q && (token_timer_q < 32'(TOKEN_WAIT_CYCLES - 1));
        setup_pending_q <= 1'b0;
        control_out_pending_q <= 1'b0;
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
        if (token_ok && (rx_token_q[6:0] == address_q) && (rx_token_q[10:7] == 0)) begin
          if (rx_pid_q == 8'h2d) begin
            setup_pending_q <= 1'b1;
            token_timer_q <= 32'd0;
          end else if (rx_pid_q == 8'he1) begin
            control_out_pending_q <= 1'b1;
            token_timer_q <= 32'd0;
          end else if ((rx_pid_q == 8'h69) && (response_q == RESP_IDLE)) begin
            response_q <= RESP_DELAY;
            response_timer_q <= 32'd0;
            response_control_q <= 1'b1;
            response_data_q <= ((control_q == CTRL_DATA_IN) || (control_q == CTRL_STATUS_IN)) && control_ready_q;
            response_pid_q <= ((control_q == CTRL_IDLE) || (control_q == CTRL_STALL)) ? 8'h1e :
                              ((((control_q == CTRL_DATA_IN) || (control_q == CTRL_STATUS_IN)) && control_ready_q) ?
                               (control_toggle_q ? 8'h4b : 8'hc3) : 8'h5a);
          end
        end
        if (rx_setup_candidate_q && data_ok && (rx_pid_q == 8'hc3) && (rx_length_q == 11) &&
            (response_q == RESP_IDLE)) begin
          response_q <= RESP_DELAY;
          response_timer_q <= 32'd0;
          response_control_q <= 1'b1;
          response_data_q <= 1'b0;
          response_pid_q <= 8'hd2;
          if (!request_valid) control_q <= CTRL_STALL;
          else if (request_read && (request_length != 0)) control_q <= CTRL_DATA_IN;
          else control_q <= CTRL_STATUS_IN;
          control_source_q <= request_source;
          control_action_q <= request_action;
          action_value_q <= request_value;
          control_status_q <= request_status;
          control_total_q <= request_length;
          control_offset_q <= 6'd0;
          control_length_q <= (request_length > 8) ? 4'd8 : request_length[3:0];
          control_load_q <= 4'd0;
          control_prepare_q <= request_valid && request_read && (request_length != 0);
          control_ready_q <= request_valid && (!request_read || (request_length == 0));
          control_zlp_q <= request_zlp;
          control_toggle_q <= 1'b1;
          control_crc_q <= 16'hffff;
          control_wire_crc_q <= 16'h0000;
          status_out_done_q <= 1'b0;
        end
        if (rx_control_out_candidate_q && data_ok && (response_q == RESP_IDLE)) begin
          response_q <= RESP_DELAY;
          response_timer_q <= 32'd0;
          response_control_q <= 1'b1;
          response_data_q <= 1'b0;
          if (((control_q == CTRL_STATUS_OUT) || (control_q == CTRL_DATA_IN) || status_out_done_q) &&
              (rx_pid_q == 8'h4b) && (rx_length_q == 3)) begin
            response_pid_q <= 8'hd2;
            control_q <= CTRL_IDLE;
            control_ready_q <= 1'b0;
            control_prepare_q <= 1'b0;
            status_out_done_q <= 1'b1;
            control_action_q <= ACT_NONE;
          end else begin
            response_pid_q <= 8'h1e;
            control_q <= CTRL_STALL;
          end
        end
        if (enabled_q && token_ok && (rx_token_q[6:0] == address_q) &&
            (rx_token_q[10:7] == EP_NUMBER)) begin
          if (rx_pid_q == 8'he1) begin
            token_pending_q <= 1'b1;
            token_timer_q <= 32'd0;
          end else if ((rx_pid_q == 8'h69) && (response_q == RESP_IDLE)) begin
            response_control_q <= 1'b0;
            response_q <= RESP_DELAY;
            response_timer_q <= 32'd0;
            response_data_q <= !halt_in_q && in_full_q && app_online;
            response_pid_q <= halt_in_q ? 8'h1e :
                              ((in_full_q && app_online) ? (in_toggle_q ? 8'h4b : 8'hc3) : 8'h5a);
          end
        end
        if (enabled_q && rx_out_candidate_q && data_ok && (response_q == RESP_IDLE)) begin
          response_control_q <= 1'b0;
          response_q <= RESP_DELAY;
          response_timer_q <= 32'd0;
          response_data_q <= 1'b0;
          if (halt_out_q) response_pid_q <= 8'h1e;
          else if ((rx_pid_q == 8'h4b) != out_toggle_q) response_pid_q <= 8'hd2;
          else if (out_full_q || !app_online) response_pid_q <= 8'h5a;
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
        if (enabled_q && rx_ack_candidate_q && !rx_ack_control_q && packet_ok &&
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
          ack_control_q <= response_control_q;
          ack_timer_q <= 32'd0;
        end
      end

      if (rx_start && ((response_q == RESP_DELAY) ||
          ((response_q == RESP_SEND) && (send_index_q == 0)))) response_q <= RESP_IDLE;

      // Session cancellation is explicit at the application boundary; it must
      // not wait for a hostile host to ACK an old bulk packet.
      if (rx_end && rx_active_q && rx_ack_candidate_q && rx_ack_control_q &&
          packet_ok && (rx_pid_q == 8'hd2) && (rx_length_q == 1)) begin
        if (control_q == CTRL_STATUS_IN) begin
          control_q <= CTRL_IDLE;
          control_ready_q <= 1'b0;
          control_action_q <= ACT_NONE;
          case (control_action_q)
            ACT_ADDRESS: address_q <= action_value_q;
            ACT_HALT_OUT: halt_out_q <= 1'b1;
            ACT_HALT_IN: halt_in_q <= 1'b1;
            ACT_CLEAR_OUT: begin halt_out_q <= 1'b0; out_toggle_q <= 1'b0; end
            ACT_CLEAR_IN: begin halt_in_q <= 1'b0; in_toggle_q <= 1'b0; end
            ACT_CONFIG, ACT_INTERFACE: begin
              if (control_action_q == ACT_CONFIG) enabled_q <= action_value_q[0];
              halt_out_q <= 1'b0;
              halt_in_q <= 1'b0;
              out_toggle_q <= 1'b0;
              in_toggle_q <= 1'b0;
              out_full_q <= 1'b0;
              in_full_q <= 1'b0;
              in_result_valid <= 1'b0;
              in_load_q <= 7'd0;
              in_bad_q <= 1'b0;
              in_crc_q <= 16'hffff;
              session_change <= 1'b1;
            end
            default: begin end
          endcase
        end else if ((control_q == CTRL_DATA_IN) && control_ready_q) begin
          control_ready_q <= 1'b0;
          control_toggle_q <= !control_toggle_q;
          control_offset_q <= control_offset_q + {2'b00, control_length_q};
          if (control_offset_q + {2'b00, control_length_q} < control_total_q) begin
            control_length_q <= ((control_total_q - control_offset_q - {2'b00, control_length_q}) > 6'd8) ?
                                4'd8 : 4'(control_total_q - control_offset_q - {2'b00, control_length_q});
            control_load_q <= 4'd0;
            control_crc_q <= 16'hffff;
            control_prepare_q <= 1'b1;
          end else if (control_zlp_q && (control_length_q != 0)) begin
            control_length_q <= 4'd0;
            control_wire_crc_q <= 16'h0000;
            control_ready_q <= 1'b1;
            control_zlp_q <= 1'b0;
          end else control_q <= CTRL_STATUS_OUT;
        end
      end
    end
  end
endmodule
