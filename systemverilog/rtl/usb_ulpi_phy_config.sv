// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Opt-in ULPI 1.1 immediate-register startup for an FS/LS peripheral only.
// Requires an externally reset, awake PHY supplying clk. No VBUS drive, host,
// chirp or low-power wakeup. rst_n is synchronous. See docs/usb_ulpi.md.
module usb_ulpi_phy_config #(
    parameter bit LOW_SPEED = 1'b0,
    parameter int TIMEOUT_CYCLES = 1024
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [7:0] ulpi_data_i,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [7:0] ulpi_data_o,
    output logic       ulpi_data_oe,
    output logic       ulpi_stp,
    output logic       ready,
    output logic [1:0] error
);
  localparam int TIMER_WIDTH = (TIMEOUT_CYCLES > 1) ? $clog2(TIMEOUT_CYCLES) : 1;
  localparam logic [7:0] FUNCTION_CONTROL = LOW_SPEED ? 8'h46 : 8'h45;
  if (TIMEOUT_CYCLES < 16) begin : g_bad_timeout
    $error("usb_ulpi_phy_config TIMEOUT_CYCLES must be at least 16");
  end

  typedef enum logic [3:0] {
    WAIT_BUS, PRIME, COMMAND, WRITE_DATA, WRITE_STOP, READ_TURN, READ_DATA, COMPLETE, FAILED
  } state_t;
  state_t state_q;
  logic [1:0] step_q;
  logic [TIMER_WIDTH-1:0] timer_q;
  logic dir_q;
  logic bus_valid_q;
  logic link_owns;
  logic deadline_expired;
  logic [7:0] expected_data;
  logic [7:0] command_data;

  assign expected_data = step_q[0] ? FUNCTION_CONTROL : 8'h00;
  assign command_data = {step_q[1] ? 2'b11 : 2'b10, step_q[0] ? 6'h04 : 6'h0a};
  assign link_owns = rst_n && bus_valid_q && !ulpi_dir && !dir_q;
  assign ulpi_data_oe = link_owns;
  assign ready = rst_n && (state_q == COMPLETE);
  assign deadline_expired = timer_q == TIMER_WIDTH'(TIMEOUT_CYCLES - 1);

  always_comb begin
    ulpi_data_o = 8'h00;
    ulpi_stp = 1'b0;
    if (link_owns) begin
      case (state_q)
        PRIME, COMMAND: ulpi_data_o = command_data;
        WRITE_DATA: ulpi_data_o = expected_data;
        WRITE_STOP: ulpi_stp = 1'b1;
        default: ulpi_data_o = 8'h00;
      endcase
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      dir_q <= 1'b1;
      bus_valid_q <= 1'b0;
    end else begin
      dir_q <= ulpi_dir;
      bus_valid_q <= 1'b1;
    end
  end

  // Expiry reports failure immediately, but cannot cancel an offered ULPI byte.
  // Drain it through acknowledgement/STP or DIR preemption before going idle.
  // A permanently stalled or stopped PHY still requires external reset/recovery.
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= WAIT_BUS;
      step_q <= 2'd0;
      timer_q <= '0;
      error <= 2'd0;
    end else if ((state_q != COMPLETE) && (state_q != FAILED)) begin
      if (deadline_expired) error <= 2'd1;
      else timer_q <= timer_q + 1'b1;
      case (state_q)
        WAIT_BUS: begin
          if (deadline_expired) state_q <= FAILED;
          else if (link_owns) state_q <= PRIME;
        end
        PRIME: begin
          if (ulpi_dir) begin
            if (deadline_expired) state_q <= FAILED;
            else state_q <= WAIT_BUS;
          end else state_q <= COMMAND;
        end
        COMMAND: begin
          if (ulpi_dir) begin
            if (deadline_expired) state_q <= FAILED;
            else state_q <= WAIT_BUS;
          end else if (link_owns && ulpi_nxt) begin
            if (step_q[1]) state_q <= READ_TURN;
            else state_q <= WRITE_DATA;
          end
        end
        WRITE_DATA: begin
          if (ulpi_dir) begin
            if (deadline_expired) state_q <= FAILED;
            else state_q <= WAIT_BUS;
          end else if (link_owns && ulpi_nxt) state_q <= WRITE_STOP;
        end
        WRITE_STOP: begin
          // ULPI 3.8.3.3: DIR takeover in the STP cycle still completes a write.
          if (deadline_expired) state_q <= FAILED;
          else begin
            step_q <= step_q + 1'b1;
            state_q <= WAIT_BUS;
          end
        end
        READ_TURN: begin
          // Immediate read has exactly one turnaround cycle after command ACK.
          // NXT high instead indicates receive preemption, not register data.
          if (ulpi_dir && !ulpi_nxt) state_q <= READ_DATA;
          else if (deadline_expired) state_q <= FAILED;
          else state_q <= WAIT_BUS;
        end
        READ_DATA: begin
          if (deadline_expired) state_q <= FAILED;
          else if (!ulpi_dir || ulpi_nxt) state_q <= WAIT_BUS;
          else if ((ulpi_data_i & 8'h7f) != expected_data) begin
            error <= 2'd2;
            state_q <= FAILED;
          end else if (step_q == 2'd3) begin
            state_q <= COMPLETE;
          end else begin
            step_q <= step_q + 1'b1;
            state_q <= WAIT_BUS;
          end
        end
        default: state_q <= WAIT_BUS;
      endcase
    end
  end
endmodule
