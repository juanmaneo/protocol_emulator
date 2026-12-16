// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Opt-in raw FS serializer, not a CPU bitbanger or ULPI/transaction controller.
// CPU output: bit 7 request, bits 6:0 token. Hold until input bit 7 acknowledges,
// then lower request and wait for acknowledge low. 1=START, 0=END; other tokens
// carry 1..6 J/K slots, low bit first, terminated by a high sentinel.
// CPU input: bit 0 busy, bit 1 done, bit 2 underflow, bit 3 external abort.
// Bits 6:4 are zero; an external feeder may supply CPU input 6 independently.
module usb_cpu_tx (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [7:0] cpu_out,
    output logic [7:0] cpu_in,
    input  logic       abort_request,
    output logic [1:0] usb_pins,
    output logic       usb_oe
);
  localparam int DEPTH = 16;
  localparam int PTR_W = $clog2(DEPTH);
  localparam int COUNT_W = $clog2(DEPTH + 1);
  localparam logic [2:0] IDLE = 3'd0, ARMED = 3'd1, RUN = 3'd2,
                         ABORTING = 3'd3, EOP = 3'd4, LAST_J = 3'd5, DONE = 3'd6;
  logic [2:0] state;
  logic [6:0] fifo [0:DEPTH-1];
  logic [PTR_W-1:0] read_at, write_at;
  logic [COUNT_W-1:0] count;
  logic [6:0] shift_slots;
  logic [5:0] clocks_left;
  logic ack, underflow, aborted, end_queued;
  wire request = cpu_out[7] && !ack;
  wire start = request && cpu_out[6:0] == 7'd1 && (state == IDLE || state == DONE);
  wire push = request && cpu_out[6:0] != 7'd1 && !end_queued &&
              (state == ARMED || state == RUN) && count < COUNT_W'(DEPTH) && !abort_request;
  wire pop = state == RUN && clocks_left == 0 && shift_slots == 7'd1 && count != 0 && !abort_request;
  wire failed = state == ABORTING || state == EOP || state == LAST_J || state == DONE;

  assign cpu_in = {ack, 3'b000, aborted, underflow, state == DONE,
                   state != IDLE && state != DONE};

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state <= IDLE;
      read_at <= '0;
      write_at <= '0;
      count <= '0;
      shift_slots <= 7'd1;
      clocks_left <= '0;
      ack <= 1'b0;
      underflow <= 1'b0;
      aborted <= 1'b0;
      end_queued <= 1'b0;
      usb_pins <= 2'b01;
      usb_oe <= 1'b0;
    end else begin
      if (!cpu_out[7]) ack <= 1'b0;
      if (push) begin
        fifo[write_at] <= cpu_out[6:0];
        write_at <= write_at + 1'b1;
        if (cpu_out[6:0] == 0) end_queued <= 1'b1;
        ack <= 1'b1;
      end
      // Error completion drains CPU offers without replaying them. A new START
      // is the only operation that clears the sticky outcome and rearms storage.
      if (request && cpu_out[6:0] != 7'd1 && failed) ack <= 1'b1;
      case ({push, pop})
        2'b10: count <= count + 1'b1;
        2'b01: count <= count - 1'b1;
        default: ;
      endcase
      if (pop) read_at <= read_at + 1'b1;

      if (start) begin
        state <= abort_request ? DONE : ARMED;
        read_at <= '0;
        write_at <= '0;
        count <= '0;
        shift_slots <= 7'd1;
        clocks_left <= '0;
        underflow <= 1'b0;
        aborted <= abort_request;
        end_queued <= 1'b0;
        ack <= 1'b1;
        usb_pins <= 2'b01;
        usb_oe <= 1'b0;
      end else if (abort_request && (state == ARMED || state == RUN)) begin
        aborted <= 1'b1;
        count <= '0;
        if (state == ARMED) begin
          state <= DONE;
          usb_oe <= 1'b0;
        end else begin
          state <= ABORTING;
          clocks_left <= 6'd63;
        end
      end else begin
        case (state)
          ARMED: begin
            // Four queued tokens absorb CPU/host service jitter. Short packets
            // may launch once END is queued, even below that watermark.
            if (count >= COUNT_W'(4) || end_queued) state <= RUN;
          end
          RUN: begin
            if (clocks_left != 0) clocks_left <= clocks_left - 1'b1;
            else if (shift_slots != 7'd1) begin
              usb_pins <= {~shift_slots[0], shift_slots[0]};
              shift_slots <= {1'b0, shift_slots[6:1]};
              clocks_left <= 6'd7;
            end else if (count == 0) begin
              underflow <= 1'b1;
              state <= ABORTING;
              clocks_left <= 6'd63;
              // Eight held NRZI slots deliberately violate bit stuffing before
              // EOP; a truncated CRC-valid prefix must not become a valid packet.
            end else if (fifo[read_at] == 0) begin
              state <= EOP;
              clocks_left <= 6'd15;
              usb_pins <= 2'b00;
              usb_oe <= 1'b1;
            end else begin
              usb_pins <= {~fifo[read_at][0], fifo[read_at][0]};
              usb_oe <= 1'b1;
              shift_slots <= {1'b0, fifo[read_at][6:1]};
              clocks_left <= 6'd7;
            end
          end
          ABORTING: begin
            // A later external cancellation is sticky, but never restarts the
            // bounded malformed-packet tail while abort remains asserted.
            if (abort_request) aborted <= 1'b1;
            if (clocks_left != 0) clocks_left <= clocks_left - 1'b1;
            else begin
              state <= EOP;
              usb_pins <= 2'b00;
              clocks_left <= 6'd15;
            end
          end
          EOP: begin
            if (clocks_left != 0) clocks_left <= clocks_left - 1'b1;
            else begin
              state <= LAST_J;
              usb_pins <= 2'b01;
              clocks_left <= 6'd7;
            end
          end
          LAST_J: begin
            if (clocks_left != 0) clocks_left <= clocks_left - 1'b1;
            else begin
              state <= DONE;
              usb_oe <= 1'b0;
              count <= '0;
            end
          end
          default: ;
        endcase
      end
    end
  end
endmodule
