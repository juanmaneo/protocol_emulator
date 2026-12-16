// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Stop-and-wait UART control of the real synchronous TT pins. No packet RAM.
module arty_a7_qdf_bridge #(
    parameter int UART_CLKS_PER_BIT = 100,
    parameter int HOST_WAIT_TICKS = 32,
    parameter int RX_GAP_CLOCKS = 10000000
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       uart_rx,
    output logic       uart_tx,
    output logic       tt_clk,
    output logic       tt_rst_n,
    output logic [7:0] tt_ui,
    output logic       tt_load,
    output logic       host_drive,
    output logic       host_select,
    output logic       host_step,
    output logic       host_mosi,
    input  logic       host_done,
    input  logic       host_miso
);
  typedef enum logic [3:0] {
    IDLE, BOOT_RESET, BOOT_HEADER, BOOT_DATA, BOOT_VIEW, BOOT_ENABLE,
    BOOT_TURN, BOOT_FINISH, SHIFT_COMMAND, WAIT_DONE, SHIFT_RESPONSE,
    DESELECT, RESPOND
  } state_t;
  state_t state;
  logic [3:0] phase;
  wire tick = phase == 0;
  logic byte_valid;
  logic [7:0] byte_data;
  logic [79:0] rx_frame;
  logic [3:0] rx_index;
  logic [$clog2(RX_GAP_CLOCKS+1)-1:0] rx_gap;
  logic command_valid;
  wire command_take = tick && state == IDLE && command_valid;
  logic [15:0] imem [0:63];
  logic [63:0] loaded;
  logic [6:0] boot_index;
  logic enabled;
  logic running;
  logic request;
  logic [22:0] command;
  logic [4:0] bit_index;
  logic [$clog2(HOST_WAIT_TICKS+1)-1:0] wait_ticks;
  logic [15:0] response;
  logic [7:0] status;
  logic [7:0] opcode;
  logic [15:0] sequence_id;
  logic [79:0] tx_frame;
  logic [3:0] tx_index;
  logic tx_send;
  logic tx_ready;
  logic tx_started;

  function automatic [15:0] crc64(input logic [63:0] data);
    logic [15:0] crc;
    crc = 16'hffff;
    for (int byte_index = 0; byte_index < 8; byte_index++) begin
      crc = crc ^ {data[byte_index*8 +: 8], 8'h00};
      for (int bit_number = 0; bit_number < 8; bit_number++)
        crc = crc[15] ? (crc << 1) ^ 16'h1021 : crc << 1;
    end
    crc64 = crc;
  endfunction

  arty_a7_uart_rx #(.CLKS_PER_BIT(UART_CLKS_PER_BIT)) receiver (
      .clk, .rst_n, .rx(uart_rx), .valid(byte_valid), .data(byte_data)
  );
  arty_a7_qdf_uart_tx #(.CLKS_PER_BIT(UART_CLKS_PER_BIT)) transmitter (
      .clk, .rst_n, .send(tx_send), .data(tx_frame[7:0]), .ready(tx_ready), .tx(uart_tx)
  );

  // Register the forwarded clock: decoding a binary divider onto a pin can glitch.
  // At 100 MHz, pin updates precede the TT edge by 40 ns; response sampling is
  // 60 ns after it. External propagation must fit the board's validated budgets.
  assign tt_rst_n = rst_n && state != BOOT_RESET && enabled;
  // BOOT_HEADER through BOOT_TURN must release reset before loading IMEM.
  wire booting = state >= BOOT_HEADER && state <= BOOT_FINISH;
  assign tt_load = !running;
  assign host_drive = enabled && !booting && rst_n;
  assign host_select = state == SHIFT_COMMAND || state == WAIT_DONE || state == SHIFT_RESPONSE;
  assign host_step = state == SHIFT_COMMAND || state == SHIFT_RESPONSE;
  assign host_mosi = command[22];
  always_comb begin
    tt_ui = running ? {request, 7'b0} : 8'hff;
    case (state)
      BOOT_HEADER: tt_ui = 8'h00;
      BOOT_DATA: tt_ui = boot_index[0] ? imem[boot_index[6:1]][7:0] : imem[boot_index[6:1]][15:8];
      BOOT_VIEW: tt_ui = 8'h20;
      BOOT_ENABLE: tt_ui = 8'h30;
      default: ;
    endcase
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      phase <= 0;
      tt_clk <= 0;
    end else begin
      phase <= phase == 9 ? 4'd0 : phase + 1'b1;
      if (phase == 4) tt_clk <= 1;
      if (phase == 9) tt_clk <= 0;
    end
  end

  // Partial/corrupt UART requests never reach the pin engine. A gap discards an
  // incomplete frame; commands are accepted only with no outstanding response.
  always_ff @(posedge clk) begin
    if (!rst_n) begin
      rx_frame <= 0;
      rx_index <= 0;
      rx_gap <= 0;
      command_valid <= 0;
    end else begin
      if (command_take) command_valid <= 0;
      if (rx_index != 0) begin
        if (rx_gap == $clog2(RX_GAP_CLOCKS+1)'(RX_GAP_CLOCKS-1)) begin
          rx_index <= 0;
          rx_gap <= 0;
        end else rx_gap <= rx_gap + 1'b1;
      end
      if (byte_valid && state == IDLE && !command_valid) begin
        rx_gap <= 0;
        if (rx_index == 0) begin
          if (byte_data == 8'ha5) begin
            rx_frame[7:0] <= byte_data;
            rx_index <= 1;
          end
        end else begin
          rx_frame[rx_index*8 +: 8] <= byte_data;
          if (rx_index == 9) begin
            command_valid <= 1;
            rx_index <= 0;
          end else rx_index <= rx_index + 1'b1;
        end
      end
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state <= IDLE;
      enabled <= 0;
      running <= 0;
      request <= 0;
      loaded <= 0;
      boot_index <= 0;
      command <= 0;
      bit_index <= 0;
      wait_ticks <= 0;
      response <= 0;
      status <= 0;
      opcode <= 0;
      sequence_id <= 0;
      tx_frame <= 0;
      tx_index <= 0;
      tx_send <= 0;
      tx_started <= 0;
    end else begin
      tx_send <= 0;
      if (state == RESPOND) begin
        if (!tx_started) begin
          tx_frame <= {crc64({status, 8'h00, response, sequence_id, opcode, 8'h5a}),
                       status, 8'h00, response, sequence_id, opcode, 8'h5a};
          tx_index <= 0;
          tx_started <= 1;
        end else if (tx_ready && !tx_send) begin
          if (tx_index == 10) begin
            state <= IDLE;
            tx_started <= 0;
          end else begin
            tx_send <= 1;
            tx_index <= tx_index + 1'b1;
          end
        end else if (tx_send) tx_frame <= {8'h00, tx_frame[79:8]};
      end else if (tick) begin
        case (state)
          IDLE: if (command_valid) begin
            opcode <= rx_frame[15:8];
            sequence_id <= rx_frame[31:16];
            status <= 0;
            response <= 0;
            state <= RESPOND;
            if (crc64(rx_frame[63:0]) != rx_frame[79:64]) status <= 1;
            else case (rx_frame[15:8])
              8'h01: begin
                if (enabled || rx_frame[63:54] != 0) status <= 2;
                else begin
                  imem[rx_frame[53:48]] <= rx_frame[47:32];
                  loaded[rx_frame[53:48]] <= 1;
                end
              end
              8'h02: begin
                if (enabled || !(&loaded) || rx_frame[63:32] != 0) status <= 2;
                else begin
                  running <= 0;
                  request <= 0;
                  state <= BOOT_RESET;
                end
              end
              8'h03: begin
                if (!enabled || rx_frame[63:55] != 0) status <= 2;
                else begin
                  command <= rx_frame[54:32];
                  bit_index <= 22;
                  state <= SHIFT_COMMAND;
                end
              end
              8'h04: begin
                if (!enabled || running || rx_frame[63:32] != 0) status <= 2;
                else begin
                  running <= 1;
                  request <= 0;
                end
              end
              8'h05: begin
                if (!running || rx_frame[63:33] != 0) status <= 2;
                else request <= rx_frame[32];
              end
              default: status <= 2;
            endcase
          end
          BOOT_RESET: begin
            // Pins were released for a full TT clock before reset is released.
            enabled <= 1;
            state <= BOOT_HEADER;
          end
          BOOT_HEADER: begin boot_index <= 0; state <= BOOT_DATA; end
          BOOT_DATA: begin
            boot_index <= boot_index + 1'b1;
            if (boot_index == 127) state <= BOOT_VIEW;
          end
          BOOT_VIEW: state <= BOOT_ENABLE;
          BOOT_ENABLE: state <= BOOT_TURN;
          BOOT_TURN: state <= BOOT_FINISH;
          BOOT_FINISH: state <= RESPOND;
          SHIFT_COMMAND: begin
            command <= {command[21:0], 1'b0};
            if (bit_index == 0) begin
              wait_ticks <= 0;
              state <= WAIT_DONE;
            end else bit_index <= bit_index - 1'b1;
          end
          WAIT_DONE: begin
            if (host_done) begin
              bit_index <= 15;
              // First response bit is sampled BEFORE its first STEP edge.
              response <= {15'b0, host_miso};
              state <= SHIFT_RESPONSE;
            end else if (wait_ticks == $clog2(HOST_WAIT_TICKS+1)'(HOST_WAIT_TICKS-1)) begin
              status <= 3;
              running <= 0;
              request <= 0;
              state <= DESELECT;
            end else wait_ticks <= wait_ticks + 1'b1;
          end
          SHIFT_RESPONSE: begin
            if (bit_index == 0) state <= DESELECT;
            else begin
              response <= {response[14:0], host_miso};
              bit_index <= bit_index - 1'b1;
            end
          end
          DESELECT: state <= RESPOND;
          default: state <= IDLE;
        endcase
      end
    end
  end
endmodule
