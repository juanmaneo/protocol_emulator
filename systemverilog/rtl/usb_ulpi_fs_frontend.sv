// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Standalone 8-bit SDR ULPI packet front end. clk is the running 60 MHz ULPI clock;
// all interfaces are sampled on its rising edge. rst_n is synchronous, active low.
// Reset flushes work without completion events; coordinate it with PHY reset if a
// transmit is in progress. The first edge after reset release only acquires DIR.
//
// Scope: an externally configured, normal-operating FS/LS PHY for transmit; raw
// receive framing is speed independent. No PHY register access, CRC/PID generation,
// CRC checking, USB transactions, speed negotiation, suspend, or inter-packet timer.
// In particular, FF+STP is NOT a high-speed abort: HS requires CRC inversion. Do not
// use this transmitter in HS mode. This is not connected to any top, pins, or CDC.
//
// Pins: connect data_i/data_o/data_oe to an external bidirectional pad. DIR has
// immediate priority over OE and STP. Both DIR transitions exclude a turnaround
// cycle; only stable DIR qualifies bytes/commands. Idle drives 00, not high-Z.
// Physical pad delays, clock routing and setup/hold closure remain integration work.
//
// TX: tx_allow authorizes a NEW packet only. The caller must enforce USB scheduling
// and EOP/inter-packet timing before asserting it; tx_done is NOT on-wire completion.
// tx_valid && tx_ready accepts a byte. The first byte is a complete USB PID (upper
// nibble the complement of the lower); PID zero/NOPID is unsupported. The PHY gets
// 0x40 | PID[3:0]. Subsequent bytes, including any CRC, pass through unchanged.
// tx_last marks the last byte, including PID-only packets. A single holding byte
// preserves DATA through NXT stalls; there is no packet FIFO. After the first byte,
// the next byte must be offered by the edge consuming the current non-last byte.
// A bubble is allowed while NXT is low, but missing that deadline aborts the packet.
// Hold an offered byte until accepted, reset, explicit abort, or an error completion.
// tx_abort is honored on every busy edge, including the STP sampling edge, and is
// latched during NXT stalls. The current byte (at least the PID) must first be
// consumed, then one FF+STP cycle terminates it. No subsequent source byte is taken.
// At byte acceptance, abort wins over last/underrun. A late STP abort only changes
// success to aborted; it preserves an already selected error such as underrun.
// DIR takeover wins over abort and cancels without STP or retry. Every accepted
// packet gets one tx_done pulse unless reset or indefinitely stalled by the PHY.
// tx_status is meaningful with tx_done: 0=ULPI handoff complete, 1=explicit abort,
// 2=source underrun, 3=DIR takeover, 4=bad/unsupported PID (no command was issued).
//
// RX: rx_start, rx_valid, rx_end, and rx_cmd_valid are same-edge, non-stallable
// strobes, NOT an elastic ready/valid channel. The sink must always observe start,
// end and raw RxCmd strobes. rx_valid presents each byte, including PID and CRC;
// rx_ready low loses that byte, but does not stop the PHY or suppress later bytes.
// rx_error at rx_end is sticky per packet: bit 0=PHY RxError, bit 1=lost byte.
// Discard the entire packet on any error; already streamed bytes are provisional.
// An RxActive interval may contain no bytes. End is RxEvent=00 or falling DIR,
// whichever comes first. RxEvent=10 (HostDisconnect) has unspecified RxActive/error
// bits, so it neither starts nor ends a packet here; the caller gets the raw RxCmd.
// Raw RxCmd fields: [1:0] LineState, [3:2] VbusState, [5:4] RxEvent, [6] ID,
// [7] alt_int. RxEvent 01=active, 11=active+error. No receive FIFO is necessary for
// this explicit loss-reporting contract; a slow system needs a separate architecture.
//
// Evidence: ULPI rev. 1.1, 2004-10-20, sections 2.3.1-2.3.3 (ownership/turnaround),
// 3.2 and 3.7.2 (SDR timing), 3.8.1 tables 6-7 (commands), 3.8.2.2-3.8.2.5
// (PID, termination, FS/LS versus HS errors, receive). Original specification mirror:
// https://cdn.sparkfun.com/assets/4/3/e/3/2/ULPI_v1_1.pdf
// Corroboration: Microchip AN19.17, DS00002944A, table 2-1, section 5.1,
// table 5-2 and sections 5.2.2, 5.3:
// https://ww1.microchip.com/downloads/en/Appnotes/AN19.17-Application-Note-DS00002944A.pdf
module usb_ulpi_fs_frontend (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [7:0] ulpi_data_i,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [7:0] ulpi_data_o,
    output logic       ulpi_data_oe,
    output logic       ulpi_stp,
    input  logic       tx_allow,
    input  logic       tx_valid,
    output logic       tx_ready,
    input  logic [7:0] tx_data,
    input  logic       tx_last,
    input  logic       tx_abort,
    output logic       tx_busy,
    output logic       tx_done,
    output logic [2:0] tx_status,
    output logic       rx_start,
    output logic       rx_valid,
    input  logic       rx_ready,
    output logic [7:0] rx_data,
    output logic       rx_end,
    output logic [1:0] rx_error,
    output logic       rx_cmd_valid,
    output logic [7:0] rx_cmd
);
  typedef enum logic [2:0] {
    TX_IDLE,
    TX_PRIME,
    TX_COMMAND,
    TX_DATA,
    TX_STOP
  } tx_state_t;

  localparam logic [2:0] TX_OK       = 3'd0;
  localparam logic [2:0] TX_ABORTED  = 3'd1;
  localparam logic [2:0] TX_UNDERRUN = 3'd2;
  localparam logic [2:0] TX_TAKEOVER = 3'd3;
  localparam logic [2:0] TX_BAD_PID  = 3'd4;

  tx_state_t  tx_state_q;
  logic [7:0] tx_byte_q;
  logic [7:0] tx_command;
  logic [2:0] tx_stop_status;
  logic       tx_last_q;
  logic       tx_abort_q;
  logic       dir_q;
  logic       bus_valid_q;
  logic       link_owns_bus;
  logic       phy_owns_bus;
  logic       rx_active_q;
  logic       rx_phy_error_q;
  logic       rx_overrun_q;
  logic [1:0] rx_event;

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      dir_q <= 1'b1;
      bus_valid_q <= 1'b0;
    end else begin
      dir_q <= ulpi_dir;
      bus_valid_q <= 1'b1;
    end
  end

  // Direct DIR gating releases the pad without waiting another clock. The sampled
  // DIR also blocks driving during the PHY-to-link turnaround cycle.
  assign link_owns_bus = rst_n && bus_valid_q && !ulpi_dir && !dir_q;
  assign phy_owns_bus = rst_n && bus_valid_q && ulpi_dir && dir_q;
  assign ulpi_data_oe = link_owns_bus;
  assign tx_busy = rst_n && (tx_state_q != TX_IDLE);
  assign tx_command = {4'b0100, tx_byte_q[3:0]};
  // ULPI 3.8.2.3 requires FF in the STP cycle itself. Resolve a late abort once
  // for both DATA and completion, without replacing an already selected failure.
  assign tx_stop_status = ((tx_status == TX_OK) && tx_abort) ? TX_ABORTED : tx_status;

  always_comb begin
    ulpi_data_o = 8'h00;
    ulpi_stp = 1'b0;
    tx_ready = 1'b0;
    if (link_owns_bus) begin
      case (tx_state_q)
        TX_IDLE: tx_ready = tx_allow && !tx_abort;
        TX_PRIME: ulpi_data_o = tx_command;
        TX_COMMAND, TX_DATA: begin
          ulpi_data_o = (tx_state_q == TX_COMMAND) ? tx_command : tx_byte_q;
          tx_ready = ulpi_nxt && !tx_last_q && !tx_abort_q && !tx_abort;
        end
        TX_STOP: begin
          ulpi_data_o = (tx_stop_status == TX_OK) ? 8'h00 : 8'hff;
          ulpi_stp = 1'b1;
        end
        default: begin
          ulpi_data_o = 8'h00;
        end
      endcase
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      tx_state_q <= TX_IDLE;
      tx_byte_q <= 8'h00;
      tx_last_q <= 1'b0;
      tx_abort_q <= 1'b0;
      tx_done <= 1'b0;
      tx_status <= TX_OK;
    end else begin
      tx_done <= 1'b0;
      if ((tx_state_q != TX_IDLE) && ulpi_dir) begin
        tx_state_q <= TX_IDLE;
        tx_abort_q <= 1'b0;
        tx_done <= 1'b1;
        tx_status <= TX_TAKEOVER;
      end else begin
        case (tx_state_q)
          TX_IDLE: begin
            tx_abort_q <= 1'b0;
            if (tx_valid && tx_ready) begin
              if ((tx_data[7:4] != ~tx_data[3:0]) || (tx_data[3:0] == 4'h0)) begin
                tx_done <= 1'b1;
                tx_status <= TX_BAD_PID;
              end else begin
                tx_byte_q <= tx_data;
                tx_last_q <= tx_last;
                tx_status <= TX_OK;
                tx_state_q <= TX_PRIME;
              end
            end
          end
          TX_PRIME: begin
            // Table 2 forbids PHY acceptance in the first TX CMD cycle. Keep the
            // command for that whole cycle rather than interpreting stale NXT.
            tx_abort_q <= tx_abort_q || tx_abort;
            tx_state_q <= TX_COMMAND;
          end
          TX_COMMAND, TX_DATA: begin
            if (tx_abort) tx_abort_q <= 1'b1;
            if (link_owns_bus && ulpi_nxt) begin
              if (tx_abort_q || tx_abort) begin
                tx_status <= TX_ABORTED;
                tx_state_q <= TX_STOP;
              end else if (tx_last_q) begin
                tx_status <= TX_OK;
                tx_state_q <= TX_STOP;
              end else if (tx_valid) begin
                tx_byte_q <= tx_data;
                tx_last_q <= tx_last;
                tx_state_q <= TX_DATA;
              end else begin
                tx_status <= TX_UNDERRUN;
                tx_state_q <= TX_STOP;
              end
            end
          end
          TX_STOP: begin
            if (link_owns_bus) begin
              tx_state_q <= TX_IDLE;
              tx_abort_q <= 1'b0;
              tx_done <= 1'b1;
              tx_status <= tx_stop_status;
            end
          end
          default: tx_state_q <= TX_IDLE;
        endcase
      end
    end
  end

  assign rx_event = ulpi_data_i[5:4];
  assign rx_cmd_valid = phy_owns_bus && !ulpi_nxt;
  assign rx_cmd = rx_cmd_valid ? ulpi_data_i : 8'h00;
  assign rx_start = rst_n && bus_valid_q && !rx_active_q &&
                    ((ulpi_dir && !dir_q && ulpi_nxt) ||
                     (rx_cmd_valid && ((rx_event == 2'b01) || (rx_event == 2'b11))));
  assign rx_valid = phy_owns_bus && ulpi_nxt && rx_active_q;
  assign rx_data = rx_valid ? ulpi_data_i : 8'h00;
  assign rx_end = rst_n && bus_valid_q && rx_active_q &&
                  (!ulpi_dir || (rx_cmd_valid && (rx_event == 2'b00)));
  assign rx_error = rx_end ? {rx_overrun_q, rx_phy_error_q} : 2'b00;

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rx_active_q <= 1'b0;
      rx_phy_error_q <= 1'b0;
      rx_overrun_q <= 1'b0;
    end else if (rx_end) begin
      rx_active_q <= 1'b0;
      rx_phy_error_q <= 1'b0;
      rx_overrun_q <= 1'b0;
    end else if (rx_start) begin
      rx_active_q <= 1'b1;
      rx_phy_error_q <= rx_cmd_valid && (rx_event == 2'b11);
      rx_overrun_q <= 1'b0;
    end else begin
      if (rx_cmd_valid && rx_active_q && (rx_event == 2'b11)) begin
        rx_phy_error_q <= 1'b1;
      end
      if (rx_valid && !rx_ready) rx_overrun_q <= 1'b1;
    end
  end
endmodule
