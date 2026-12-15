// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Two packet slots per direction around the FS/LS frontend, all in the ULPI clock
// domain. See docs/usb_ulpi.md for the complete handshake and loss contract.
module usb_ulpi_fs_packet_buffer #(
    parameter int MAX_PACKET_BYTES = 128
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic [7:0] ulpi_data_i,
    input  logic       ulpi_dir,
    input  logic       ulpi_nxt,
    output logic [7:0] ulpi_data_o,
    output logic       ulpi_data_oe,
    output logic       ulpi_stp,
    input  logic       tx_allow,
    input  logic       tx_abort,
    input  logic       tx_valid,
    output logic       tx_ready,
    input  logic [7:0] tx_data,
    input  logic       tx_last,
    output logic       tx_active,
    output logic       tx_result_valid,
    input  logic       tx_result_ready,
    output logic [2:0] tx_result_status,
    output logic       rx_valid,
    input  logic       rx_ready,
    output logic [7:0] rx_data,
    output logic       rx_last,
    output logic       rx_empty,
    output logic [1:0] rx_error,
    output logic       rx_overflow,
    input  logic       rx_overflow_clear,
    output logic       rx_cmd_valid,
    output logic [7:0] rx_cmd
);
  localparam int INDEX_WIDTH = (MAX_PACKET_BYTES > 1) ? $clog2(MAX_PACKET_BYTES) : 1;
  localparam int LENGTH_WIDTH = (MAX_PACKET_BYTES > 0) ? $clog2(MAX_PACKET_BYTES + 1) : 1;
  localparam logic [LENGTH_WIDTH-1:0] MAX_LENGTH = LENGTH_WIDTH'(MAX_PACKET_BYTES);
  localparam logic [2:0] TX_TOO_LONG = 3'd5;

  if (MAX_PACKET_BYTES < 1) begin : g_bad_packet_size
    $error("usb_ulpi_fs_packet_buffer MAX_PACKET_BYTES must be at least 1");
  end

  typedef enum logic [1:0] {
    TX_WAIT,
    TX_RUN,
    TX_RESULT
  } tx_state_t;

  logic [7:0]              tx_mem [2][MAX_PACKET_BYTES];
  logic [LENGTH_WIDTH-1:0] tx_length [2];
  logic                    tx_too_long [2];
  logic                    tx_write_slot_q;
  logic                    tx_read_slot_q;
  logic [LENGTH_WIDTH-1:0] tx_write_length_q;
  logic [LENGTH_WIDTH-1:0] tx_read_index_q;
  logic                    tx_filling_q;
  logic                    tx_discard_q;
  logic [1:0]              tx_count_q;
  tx_state_t               tx_state_q;
  logic [2:0]              tx_result_q;
  logic                    tx_accept;
  logic                    tx_enqueue;
  logic                    tx_pop;

  logic [7:0]              rx_mem [2][MAX_PACKET_BYTES];
  logic [LENGTH_WIDTH-1:0] rx_length [2];
  logic [1:0]              rx_packet_error [2];
  logic                    rx_write_slot_q;
  logic                    rx_read_slot_q;
  logic [LENGTH_WIDTH-1:0] rx_write_length_q;
  logic [LENGTH_WIDTH-1:0] rx_read_index_q;
  logic                    rx_capture_q;
  logic [1:0]              rx_count_q;
  logic                    rx_overflow_q;
  logic                    rx_has_space;
  logic                    rx_enqueue;
  logic                    rx_pop;
  logic                    rx_loss;

  logic                    frontend_tx_valid;
  logic                    frontend_tx_ready;
  logic [7:0]              frontend_tx_data;
  logic                    frontend_tx_last;
  logic                    frontend_tx_busy;
  logic                    frontend_tx_done;
  logic [2:0]              frontend_tx_status;
  logic                    frontend_rx_start;
  logic                    frontend_rx_valid;
  logic                    frontend_rx_ready;
  logic [7:0]              frontend_rx_data;
  logic                    frontend_rx_end;
  logic [1:0]              frontend_rx_error;

  usb_ulpi_fs_frontend frontend (
      .clk,
      .rst_n,
      .ulpi_data_i,
      .ulpi_dir,
      .ulpi_nxt,
      .ulpi_data_o,
      .ulpi_data_oe,
      .ulpi_stp,
      .tx_allow,
      .tx_valid(frontend_tx_valid),
      .tx_ready(frontend_tx_ready),
      .tx_data(frontend_tx_data),
      .tx_last(frontend_tx_last),
      .tx_abort,
      .tx_busy(frontend_tx_busy),
      .tx_done(frontend_tx_done),
      .tx_status(frontend_tx_status),
      .rx_start(frontend_rx_start),
      .rx_valid(frontend_rx_valid),
      .rx_ready(frontend_rx_ready),
      .rx_data(frontend_rx_data),
      .rx_end(frontend_rx_end),
      .rx_error(frontend_rx_error),
      .rx_cmd_valid,
      .rx_cmd
  );

  // A slot becomes reusable on the result handshake, including on that same edge.
  assign tx_result_valid = rst_n && (tx_state_q == TX_RESULT);
  assign tx_result_status = tx_result_valid ? tx_result_q : 3'd0;
  assign tx_pop = tx_result_valid && tx_result_ready;
  assign tx_ready = rst_n && (tx_filling_q || (tx_count_q < 2) || tx_pop);
  assign tx_accept = tx_valid && tx_ready;
  assign tx_enqueue = tx_accept && tx_last;
  assign tx_active = frontend_tx_busy;

  // Fully stage each packet before sending it. In particular, a bad PID can
  // complete immediately while the frontend is still idle; never offer its tail
  // as the PID of another packet.
  assign frontend_tx_valid = rst_n &&
      (((tx_state_q == TX_WAIT) && (tx_count_q != 0) && !tx_too_long[tx_read_slot_q]) ||
       ((tx_state_q == TX_RUN) && frontend_tx_busy && !frontend_tx_done &&
        (tx_read_index_q < tx_length[tx_read_slot_q])));
  assign frontend_tx_data = frontend_tx_valid ?
      tx_mem[tx_read_slot_q][tx_read_index_q[INDEX_WIDTH-1:0]] : 8'h00;
  assign frontend_tx_last = frontend_tx_valid &&
      ((tx_read_index_q + 1'b1) == tx_length[tx_read_slot_q]);

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      tx_write_slot_q <= 1'b0;
      tx_write_length_q <= '0;
      tx_filling_q <= 1'b0;
      tx_discard_q <= 1'b0;
    end else if (tx_accept) begin
      if (tx_write_length_q < MAX_LENGTH) begin
        tx_mem[tx_write_slot_q][tx_write_length_q[INDEX_WIDTH-1:0]] <= tx_data;
        tx_write_length_q <= tx_write_length_q + 1'b1;
      end else begin
        tx_discard_q <= 1'b1;
      end
      tx_filling_q <= !tx_last;
      if (tx_last) begin
        tx_length[tx_write_slot_q] <= (tx_write_length_q < MAX_LENGTH) ?
            (tx_write_length_q + 1'b1) : tx_write_length_q;
        tx_too_long[tx_write_slot_q] <= tx_discard_q || (tx_write_length_q == MAX_LENGTH);
        tx_write_slot_q <= !tx_write_slot_q;
        tx_write_length_q <= '0;
        tx_discard_q <= 1'b0;
      end
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      tx_count_q <= 2'd0;
    end else begin
      case ({tx_enqueue, tx_pop})
        2'b10: tx_count_q <= tx_count_q + 1'b1;
        2'b01: tx_count_q <= tx_count_q - 1'b1;
        default: tx_count_q <= tx_count_q;
      endcase
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      tx_state_q <= TX_WAIT;
      tx_read_slot_q <= 1'b0;
      tx_read_index_q <= '0;
      tx_result_q <= 3'd0;
    end else begin
      case (tx_state_q)
        TX_WAIT: begin
          if (tx_count_q != 0) begin
            if (tx_too_long[tx_read_slot_q]) begin
              tx_result_q <= TX_TOO_LONG;
              tx_state_q <= TX_RESULT;
            end else if (frontend_tx_valid && frontend_tx_ready) begin
              tx_read_index_q <= tx_read_index_q + 1'b1;
              tx_state_q <= TX_RUN;
            end
          end
        end
        TX_RUN: begin
          if (frontend_tx_done) begin
            tx_result_q <= frontend_tx_status;
            tx_state_q <= TX_RESULT;
          end else if (frontend_tx_valid && frontend_tx_ready) begin
            tx_read_index_q <= tx_read_index_q + 1'b1;
          end
        end
        TX_RESULT: begin
          if (tx_pop) begin
            tx_read_slot_q <= !tx_read_slot_q;
            tx_read_index_q <= '0;
            tx_state_q <= TX_WAIT;
          end
        end
        default: tx_state_q <= TX_WAIT;
      endcase
    end
  end

  // The output is a complete packet, so its error bits are known on every beat.
  // An empty RxActive interval is represented by one empty/last beat.
  assign rx_valid = rst_n && (rx_count_q != 0);
  assign rx_empty = rx_valid && (rx_length[rx_read_slot_q] == 0);
  assign rx_last = rx_valid && (rx_empty ||
      ((rx_read_index_q + 1'b1) == rx_length[rx_read_slot_q]));
  assign rx_data = (rx_valid && !rx_empty) ?
      rx_mem[rx_read_slot_q][rx_read_index_q[INDEX_WIDTH-1:0]] : 8'h00;
  assign rx_error = rx_valid ? rx_packet_error[rx_read_slot_q] : 2'b00;
  assign rx_pop = rx_valid && rx_ready && rx_last;
  assign rx_has_space = (rx_count_q < 2) || rx_pop;
  assign rx_enqueue = frontend_rx_end && rx_capture_q;
  assign frontend_rx_ready = rst_n && rx_capture_q && (rx_write_length_q < MAX_LENGTH);
  assign rx_loss = (frontend_rx_start && !rx_has_space) ||
                   (frontend_rx_valid && !frontend_rx_ready);
  assign rx_overflow = rst_n && rx_overflow_q;

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rx_write_slot_q <= 1'b0;
      rx_write_length_q <= '0;
      rx_capture_q <= 1'b0;
    end else begin
      if (frontend_rx_start) begin
        rx_capture_q <= rx_has_space;
        rx_write_length_q <= '0;
      end
      if (frontend_rx_valid && frontend_rx_ready) begin
        rx_mem[rx_write_slot_q][rx_write_length_q[INDEX_WIDTH-1:0]] <= frontend_rx_data;
        rx_write_length_q <= rx_write_length_q + 1'b1;
      end
      if (frontend_rx_end) begin
        rx_capture_q <= 1'b0;
        if (rx_capture_q) begin
          rx_length[rx_write_slot_q] <= rx_write_length_q;
          rx_packet_error[rx_write_slot_q] <= frontend_rx_error;
          rx_write_slot_q <= !rx_write_slot_q;
        end
      end
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rx_count_q <= 2'd0;
    end else begin
      case ({rx_enqueue, rx_pop})
        2'b10: rx_count_q <= rx_count_q + 1'b1;
        2'b01: rx_count_q <= rx_count_q - 1'b1;
        default: rx_count_q <= rx_count_q;
      endcase
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rx_read_slot_q <= 1'b0;
      rx_read_index_q <= '0;
    end else if (rx_valid && rx_ready) begin
      if (rx_last) begin
        rx_read_slot_q <= !rx_read_slot_q;
        rx_read_index_q <= '0;
      end else begin
        rx_read_index_q <= rx_read_index_q + 1'b1;
      end
    end
  end

  // No finite FIFO can retain arbitrary PHY traffic. Loss has priority over a
  // simultaneous clear so even a completely unbufferable interval is reported.
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rx_overflow_q <= 1'b0;
    end else if (rx_loss) begin
      rx_overflow_q <= 1'b1;
    end else if (rx_overflow_clear) begin
      rx_overflow_q <= 1'b0;
    end
  end
endmodule
