// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Awake ULPI 1.1 FS peripheral attachment and line-state reset monitor.
// The external PHY must supply 60 MHz continuously, including USB suspend.
// Register ownership is acquired only after the packet transmitter is idle.
module usb_ulpi_fs_device_phy #(
    parameter int CONFIG_TIMEOUT_CYCLES = 1024,
    parameter int RESET_SE0_CYCLES = 60000
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       attach_enable,
    input  logic       tx_busy,
    input  logic       rx_cmd_valid,
    input  logic [7:0] rx_cmd,
    input  logic [7:0] ulpi_data_i,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [7:0] ulpi_data_o,
    output logic       ulpi_data_oe,
    output logic       ulpi_stp,
    output logic       register_busy,
    output logic       ready,
    output logic [1:0] error,
    output logic       attached,
    output logic       bus_reset
);
  if (CONFIG_TIMEOUT_CYCLES < 32) begin : g_bad_timeout
    $error("usb_ulpi_fs_device_phy timeout must be at least 32 clocks");
  end
  // USB 2.0 7.1.7.5: 10 ms is the host drive minimum, not our detection
  // minimum. Keep qualification inside TDETRST with margin for clock error
  // and PHY reporting latency; the board must validate that remaining budget.
  if ((RESET_SE0_CYCLES < 300) || (RESET_SE0_CYCLES > 300000)) begin : g_bad_reset
    $error("usb_ulpi_fs_device_phy reset threshold must be 300..300000 clocks at 60 MHz");
  end
  localparam int TIMER_WIDTH = $clog2(CONFIG_TIMEOUT_CYCLES);
  localparam int RESET_WIDTH = $clog2(RESET_SE0_CYCLES + 1);
  typedef enum logic [3:0] {WAIT_BUS, PRIME, COMMAND, WRITE_DATA, WRITE_STOP,
                          READ_TURN, READ_DATA, IDLE, FAILED} state_t;
  state_t state_q;
  logic [3:0] step_q;
  logic [TIMER_WIDTH-1:0] timer_q;
  logic [RESET_WIDTH-1:0] se0_q;
  logic dir_q;
  logic acquired_q;
  logic initialized_q;
  logic vbus_valid_q;
  logic function_on_q;
  logic target_on_q;
  logic line_valid_q;
  logic [1:0] line_state_q;
  logic [1:0] rx_event_q;
  logic [5:0] register_address;
  logic [7:0] register_value;
  logic register_read;
  logic link_owns;
  logic deadline;
  logic desired_on;
  logic [1:0] unused_rx_status;
  assign unused_rx_status = rx_cmd[7:6];

  assign link_owns = rst_n && acquired_q && !dir_q && !ulpi_dir;
  assign deadline = timer_q == TIMER_WIDTH'(CONFIG_TIMEOUT_CYCLES - 1);
  assign ready = rst_n && initialized_q && (error == 0);
  assign attached = ready && function_on_q && vbus_valid_q && attach_enable;
  assign desired_on = vbus_valid_q && attach_enable;
  assign register_busy = rst_n && (state_q != IDLE) && (state_q != FAILED);
  assign ulpi_data_oe = register_busy && link_owns;
  assign bus_reset = attached && line_valid_q && (line_state_q == 0) &&
                     (se0_q == RESET_WIDTH'(RESET_SE0_CYCLES));

  // Clear TermSelect before enabling VBUS notifications. Read the current
  // interrupt status as well: an already-valid VBUS need not produce an edge.
  always_comb begin
    register_address = 6'h04;
    register_value = target_on_q ? 8'h45 : 8'h41;
    register_read = 1'b0;
    case (step_q)
      0: begin register_address = 6'h0a; register_value = 8'h00; end
      1: register_value = 8'h41;
      2: begin register_address = 6'h0d; register_value = 8'h02; end
      3: begin register_address = 6'h10; register_value = 8'h02; end
      4: begin register_address = 6'h0a; register_value = 8'h00; register_read = 1'b1; end
      5: begin register_value = 8'h41; register_read = 1'b1; end
      6: begin register_address = 6'h0d; register_value = 8'h02; register_read = 1'b1; end
      7: begin register_address = 6'h10; register_value = 8'h02; register_read = 1'b1; end
      8: begin register_address = 6'h13; register_read = 1'b1; end
      10: register_read = 1'b1;
      default: begin end
    endcase
    ulpi_data_o = 8'h00;
    ulpi_stp = 1'b0;
    if (ulpi_data_oe) begin
      case (state_q)
        PRIME, COMMAND: ulpi_data_o = {register_read ? 2'b11 : 2'b10, register_address};
        WRITE_DATA: ulpi_data_o = register_value;
        WRITE_STOP: ulpi_stp = 1'b1;
        default: begin end
      endcase
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      dir_q <= 1'b1;
      acquired_q <= 1'b0;
    end else begin
      dir_q <= ulpi_dir;
      acquired_q <= 1'b1;
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      line_valid_q <= 1'b0;
      line_state_q <= 2'b00;
      rx_event_q <= 2'b00;
      se0_q <= '0;
    end else begin
      if (!attached) begin
        se0_q <= '0;
        line_valid_q <= 1'b0;
      end else if (rx_cmd_valid && (state_q != READ_DATA) && (state_q != READ_TURN)) begin
        line_valid_q <= 1'b1;
        line_state_q <= rx_cmd[1:0];
        rx_event_q <= rx_cmd[5:4];
        if ((rx_cmd[1:0] != 0) || (rx_cmd[5:4] != 0)) se0_q <= '0;
        else if (se0_q < RESET_WIDTH'(RESET_SE0_CYCLES)) se0_q <= se0_q + 1'b1;
      end else if (line_valid_q && (line_state_q == 0) && (rx_event_q == 0)) begin
        if (se0_q < RESET_WIDTH'(RESET_SE0_CYCLES)) se0_q <= se0_q + 1'b1;
      end else se0_q <= '0;
    end
  end

  // Expiry is an error, never permission to replace an offered write byte.
  // Drain acknowledged writes through STP; only DIR may preempt ownership.
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= WAIT_BUS;
      step_q <= 4'd0;
      timer_q <= '0;
      error <= 2'd0;
      initialized_q <= 1'b0;
      vbus_valid_q <= 1'b0;
      function_on_q <= 1'b0;
      target_on_q <= 1'b0;
    end else begin
      // DIR can deliver a VBUS change while preempting a register write.
      // Only immediate-read turnaround/data are not ordinary RxCmd bytes.
      if (rx_cmd_valid && (state_q != READ_DATA) && (state_q != READ_TURN))
        vbus_valid_q <= rx_cmd[3:2] == 2'b11;
      if ((state_q != IDLE) && (state_q != FAILED)) begin
        if (deadline) error <= 2'd1;
        else timer_q <= timer_q + 1'b1;
      end
      case (state_q)
        WAIT_BUS: begin
          if (deadline) state_q <= FAILED;
          else if (link_owns) state_q <= PRIME;
        end
        PRIME: begin
          if (ulpi_dir) begin
            if (deadline) state_q <= FAILED;
            else state_q <= WAIT_BUS;
          end else state_q <= COMMAND;
        end
        COMMAND: begin
          if (ulpi_dir) begin
            if (deadline) state_q <= FAILED;
            else state_q <= WAIT_BUS;
          end else if (link_owns && ulpi_nxt) begin
            if (register_read) state_q <= READ_TURN;
            else state_q <= WRITE_DATA;
          end
        end
        WRITE_DATA: begin
          if (ulpi_dir) begin
            if (deadline) state_q <= FAILED;
            else state_q <= WAIT_BUS;
          end else if (link_owns && ulpi_nxt) state_q <= WRITE_STOP;
        end
        WRITE_STOP: begin
          if (deadline) state_q <= FAILED;
          else begin
            step_q <= step_q + 1'b1;
            timer_q <= '0;
            state_q <= WAIT_BUS;
          end
        end
        READ_TURN: begin
          if (ulpi_dir && !ulpi_nxt) state_q <= READ_DATA;
          else if (deadline) state_q <= FAILED;
          else state_q <= WAIT_BUS;
        end
        READ_DATA: begin
          if (deadline) state_q <= FAILED;
          else if (!ulpi_dir || ulpi_nxt) state_q <= WAIT_BUS;
          else if ((step_q != 8) && ((ulpi_data_i & 8'h7f) != register_value)) begin
            error <= 2'd2;
            state_q <= FAILED;
          end else begin
            timer_q <= '0;
            if (step_q == 8) begin
              initialized_q <= 1'b1;
              vbus_valid_q <= ulpi_data_i[1];
              state_q <= IDLE;
            end else if (step_q == 10) begin
              function_on_q <= target_on_q;
              state_q <= IDLE;
            end else begin
              step_q <= step_q + 1'b1;
              state_q <= WAIT_BUS;
            end
          end
        end
        IDLE: begin
          if (!tx_busy && (function_on_q != desired_on)) begin
            target_on_q <= desired_on;
            step_q <= 4'd9;
            timer_q <= '0;
            state_q <= WAIT_BUS;
          end
        end
        default: begin end
      endcase
    end
  end
endmodule
