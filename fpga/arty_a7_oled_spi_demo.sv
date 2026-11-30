// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// Renders a stable snapshot of the latest JC SPI frame on the SSD1331. The OLED is driven
// independently of the protocol core so the core can exercise a separate SPI bus at the same time.
module arty_a7_oled_spi_demo #(
    parameter int unsigned HALF_PERIOD_CYCLES = 8,
    parameter int unsigned REFRESH_WAIT_CYCLES = 8_000_000
) (
    input  logic         clk,
    input  logic         rst_n,
    input  logic         start,
    input  logic [927:0] trace_bus,
    output logic         started,
    output logic [5:0]   pins
);
  localparam logic [5:0] OLED_IDLE = 6'b110110;
  localparam int unsigned SCREEN_WIDTH = 96;
  localparam int unsigned SCREEN_HEIGHT = 64;
  localparam int unsigned PIXELS_LAST = SCREEN_WIDTH * SCREEN_HEIGHT - 1;
  localparam logic [3:0] HALF_PERIOD_LAST = 4'(HALF_PERIOD_CYCLES - 1);

  localparam int REFRESH_COUNT_WIDTH = $clog2(REFRESH_WAIT_CYCLES + 1);

  typedef enum logic [2:0] {WAIT_START, SETUP, CLOCK_LOW, CLOCK_HIGH, REFRESH_WAIT} state_t;
  state_t state;

  logic [6:0] pixel_x;
  logic [5:0] pixel_y;
  logic [12:0] pixel_index;
  logic [7:0] pixel_low_byte;
  logic [6:0] byte_shift;
  logic [3:0] bit_index;
  logic byte_low;
  logic [3:0] half_count;
  logic [5:0] pins_reg;

  logic [6:0] next_x;
  logic [5:0] next_y;
  logic [7:0] next_sample_index;
  logic [7:0] next_previous_index;
  logic [7:0] trace_sample_index_reg;
  logic [7:0] previous_sample_index_reg;
  logic [3:0] trace_sample_reg;
  logic [3:0] previous_trace_sample_reg;
  logic [3:0] selected_trace_sample;
  logic [3:0] selected_previous_trace_sample;
  logic [15:0] next_pixel_color;
  logic [6:0] next_sample_delta;
  logic [6:0] trace_left;
  logic [927:0] trace_snapshot;
  logic [REFRESH_COUNT_WIDTH-1:0] refresh_count;

  assign pins = pins_reg;

  function automatic logic [7:0] title_char(input integer index);
    case (index)
      0: title_char = 8'h53;  // S
      1: title_char = 8'h50;  // P
      2: title_char = 8'h49;  // I
      3: title_char = 8'h20;
      4: title_char = 8'h44;  // D
      5: title_char = 8'h45;  // E
      6: title_char = 8'h4D;  // M
      7: title_char = 8'h4F;  // O
      default: title_char = 8'h20;
    endcase
  endfunction

  function automatic logic [7:0] signal_char(input integer signal, input integer index);
    case (signal)
      0: begin
        case (index)
          0: signal_char = 8'h43;  // C
          1: signal_char = 8'h53;  // S
          default: signal_char = 8'h20;
        endcase
      end
      1: begin
        case (index)
          0: signal_char = 8'h53;  // S
          1: signal_char = 8'h43;  // C
          2: signal_char = 8'h4B;  // K
          default: signal_char = 8'h20;
        endcase
      end
      2: begin
        case (index)
          0: signal_char = 8'h4D;  // M
          1: signal_char = 8'h4F;  // O
          2: signal_char = 8'h53;  // S
          3: signal_char = 8'h49;  // I
          default: signal_char = 8'h20;
        endcase
      end
      default: begin
        case (index)
          0: signal_char = 8'h4D;  // M
          1: signal_char = 8'h49;  // I
          2: signal_char = 8'h53;  // S
          3: signal_char = 8'h4F;  // O
          default: signal_char = 8'h20;
        endcase
      end
    endcase
  endfunction

  function automatic logic [2:0] glyph_row(input logic [7:0] code, input integer row);
    case (code)
      8'h43: begin  // C
        case (row)
          0: glyph_row = 3'b111;
          1: glyph_row = 3'b100;
          2: glyph_row = 3'b100;
          3: glyph_row = 3'b100;
          default: glyph_row = 3'b111;
        endcase
      end
      8'h44: begin  // D
        case (row)
          0: glyph_row = 3'b110;
          1: glyph_row = 3'b101;
          2: glyph_row = 3'b101;
          3: glyph_row = 3'b101;
          default: glyph_row = 3'b110;
        endcase
      end
      8'h45: begin  // E
        case (row)
          0: glyph_row = 3'b111;
          1: glyph_row = 3'b100;
          2: glyph_row = 3'b110;
          3: glyph_row = 3'b100;
          default: glyph_row = 3'b111;
        endcase
      end
      8'h49: begin  // I
        case (row)
          0: glyph_row = 3'b111;
          1: glyph_row = 3'b010;
          2: glyph_row = 3'b010;
          3: glyph_row = 3'b010;
          default: glyph_row = 3'b111;
        endcase
      end
      8'h4B: begin  // K
        case (row)
          0: glyph_row = 3'b101;
          1: glyph_row = 3'b101;
          2: glyph_row = 3'b110;
          3: glyph_row = 3'b101;
          default: glyph_row = 3'b101;
        endcase
      end
      8'h4D: begin  // M
        case (row)
          0: glyph_row = 3'b101;
          1: glyph_row = 3'b111;
          2: glyph_row = 3'b111;
          3: glyph_row = 3'b101;
          default: glyph_row = 3'b101;
        endcase
      end
      8'h4F: begin  // O
        case (row)
          0: glyph_row = 3'b111;
          1: glyph_row = 3'b101;
          2: glyph_row = 3'b101;
          3: glyph_row = 3'b101;
          default: glyph_row = 3'b111;
        endcase
      end
      8'h50: begin  // P
        case (row)
          0: glyph_row = 3'b110;
          1: glyph_row = 3'b101;
          2: glyph_row = 3'b110;
          3: glyph_row = 3'b100;
          default: glyph_row = 3'b100;
        endcase
      end
      8'h53: begin  // S
        case (row)
          0: glyph_row = 3'b111;
          1: glyph_row = 3'b100;
          2: glyph_row = 3'b111;
          3: glyph_row = 3'b001;
          default: glyph_row = 3'b111;
        endcase
      end
      default: glyph_row = 3'b000;
    endcase
  endfunction

  function automatic logic text_pixel(input logic [6:0] x, input logic [5:0] y);
    logic [7:0] code;
    logic [2:0] row_bits;
    integer base_x;
    integer base_y;
    integer char_index;
    integer char_row;
    integer char_col;
    integer label;
    begin
      text_pixel = 1'b0;
      code = 8'h20;
      base_x = 0;
      base_y = 0;
      char_index = 0;
      char_row = 0;
      char_col = 0;
      label = -1;

      if (y >= 2 && y < 7 && x >= 4 && x < 36) begin
        base_x = 4;
        base_y = 2;
        char_index = (int'(x) - base_x) / 4;
        code = title_char(char_index);
      end else if (y >= 14 && y < 19 && x >= 2 && x < 10) begin
        base_x = 2;
        base_y = 14;
        char_index = (int'(x) - base_x) / 4;
        label = 0;
        code = signal_char(label, char_index);
      end else if (y >= 26 && y < 31 && x >= 2 && x < 14) begin
        base_x = 2;
        base_y = 26;
        char_index = (int'(x) - base_x) / 4;
        label = 1;
        code = signal_char(label, char_index);
      end else if (y >= 38 && y < 43 && x >= 2 && x < 18) begin
        base_x = 2;
        base_y = 38;
        char_index = (int'(x) - base_x) / 4;
        label = 2;
        code = signal_char(label, char_index);
      end else if (y >= 50 && y < 55 && x >= 2 && x < 18) begin
        base_x = 2;
        base_y = 50;
        char_index = (int'(x) - base_x) / 4;
        label = 3;
        code = signal_char(label, char_index);
      end

      if (base_y == 2 || label != -1) begin
        char_row = int'(y) - base_y;
        char_col = (int'(x) - base_x) % 4;
        if (char_row >= 0 && char_row < 5 && char_col >= 0 && char_col < 3) begin
          row_bits = glyph_row(code, char_row);
          text_pixel = row_bits[2-char_col];
        end
      end
    end
  endfunction

  function automatic logic [15:0] signal_color(input integer signal);
    case (signal)
      0: signal_color = 16'h07FF;  // CS#: cyan
      1: signal_color = 16'hFFE0;  // SCK: yellow
      2: signal_color = 16'h07E0;  // MOSI: green
      default: signal_color = 16'hF81F;  // MISO: magenta
    endcase
  endfunction

  function automatic logic [15:0] pixel_color(
      input logic [6:0] x,
      input logic [5:0] y,
      input logic [3:0] current_sample,
      input logic [3:0] previous_sample
  );
    integer signal;
    integer center_y;
    logic [1:0] bit_number;
    logic current_level;
    logic previous_level;

    begin
      pixel_color = 16'h0000;
      if (text_pixel(x, y)) begin
        pixel_color = 16'hFFFF;
      end else if (x >= 22 && x < 96) begin
        signal = -1;
        center_y = 0;
        bit_number = 2'd0;
        if (y >= 14 && y <= 20) begin
          signal = 0;
          center_y = 17;
          bit_number = 2'd3;
        end else if (y >= 26 && y <= 32) begin
          signal = 1;
          center_y = 29;
          bit_number = 2'd2;
        end else if (y >= 38 && y <= 44) begin
          signal = 2;
          center_y = 41;
          bit_number = 2'd1;
        end else if (y >= 50 && y <= 56) begin
          signal = 3;
          center_y = 53;
          bit_number = 2'd0;
        end

        if (signal >= 0) begin
          current_level = current_sample[bit_number];
          previous_level = previous_sample[bit_number];

          if (int'(y) == ((current_level) ? center_y - 3 : center_y + 3)
              || (current_level != previous_level && int'(y) >= center_y - 3
                  && int'(y) <= center_y + 3)) begin
            pixel_color = signal_color(signal);
          end
        end
      end
    end
  endfunction

  function automatic logic [7:0] sample_index_for_delta(input logic [6:0] delta);
    logic [7:0] scaled_delta;
    begin
      scaled_delta = 8'(delta);
      sample_index_for_delta = scaled_delta + (scaled_delta << 1) + (scaled_delta / 8'd6);
    end
  endfunction

  always_comb begin
    if (pixel_x == 7'(SCREEN_WIDTH - 1)) begin
      next_x = '0;
      next_y = pixel_y + 1'b1;
    end else begin
      next_x = pixel_x + 1'b1;
      next_y = pixel_y;
    end
    // Map the full rolling capture across the 74-pixel plot at about 3.16 samples per column.
    trace_left = 7'd22;
    next_sample_delta = (next_x < trace_left) ? 7'd0 : next_x - trace_left;
    next_sample_index = sample_index_for_delta(next_sample_delta);
    next_previous_index = (next_sample_delta == 0)
                              ? 8'd0
                              : sample_index_for_delta(next_sample_delta - 1'b1);
    selected_trace_sample = trace_snapshot[{trace_sample_index_reg, 2'b00} +: 4];
    selected_previous_trace_sample = trace_snapshot[{previous_sample_index_reg, 2'b00} +: 4];
    next_pixel_color = pixel_color(next_x, next_y, trace_sample_reg, previous_trace_sample_reg);
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state <= WAIT_START;
      started <= 1'b0;
      pins_reg <= OLED_IDLE;
      pixel_x <= '0;
      pixel_y <= '0;
      pixel_index <= '0;
      trace_sample_index_reg <= '0;
      previous_sample_index_reg <= '0;
      trace_sample_reg <= '0;
      previous_trace_sample_reg <= '0;
      pixel_low_byte <= '0;
      byte_shift <= '0;
      bit_index <= '0;
      byte_low <= 1'b0;
      half_count <= '0;
      trace_snapshot <= '0;
      refresh_count <= '0;
    end else begin
      trace_sample_index_reg <= next_sample_index;
      previous_sample_index_reg <= next_previous_index;
      trace_sample_reg <= selected_trace_sample;
      previous_trace_sample_reg <= selected_previous_trace_sample;
      case (state)
        WAIT_START: begin
          pins_reg <= OLED_IDLE;
          if (start) begin
            trace_snapshot <= trace_bus;
            started <= 1'b1;
            pixel_x <= '0;
            pixel_y <= '0;
            pixel_index <= '0;
            pixel_low_byte <= '0;
            byte_shift <= '0;
            bit_index <= 4'd7;
            byte_low <= 1'b0;
            half_count <= '0;
            pins_reg[2] <= 1'b0;
            pins_reg[3] <= 1'b1;
            pins_reg[0] <= 1'b0;
            state <= SETUP;
          end
        end
        SETUP: begin
          if (half_count == HALF_PERIOD_LAST) begin
            half_count <= '0;
            pins_reg[1] <= 1'b0;
            state <= CLOCK_LOW;
          end else begin
            half_count <= half_count + 1'b1;
          end
        end
        CLOCK_LOW: begin
          if (half_count == HALF_PERIOD_LAST) begin
            half_count <= '0;
            pins_reg[1] <= 1'b1;
            state <= CLOCK_HIGH;
          end else begin
            half_count <= half_count + 1'b1;
          end
        end
        CLOCK_HIGH: begin
          if (half_count == HALF_PERIOD_LAST) begin
            half_count <= '0;
            if (bit_index != 0) begin
              bit_index <= bit_index - 1'b1;
              byte_shift <= {byte_shift[5:0], 1'b0};
              pins_reg[0] <= byte_shift[6];
              pins_reg[1] <= 1'b0;
              state <= CLOCK_LOW;
            end else if (!byte_low) begin
              byte_low <= 1'b1;
              byte_shift <= pixel_low_byte[6:0];
              bit_index <= 4'd7;
              pins_reg[0] <= pixel_low_byte[7];
              pins_reg[1] <= 1'b0;
              state <= CLOCK_LOW;
            end else if (pixel_index == 13'(PIXELS_LAST)) begin
              pins_reg[2] <= 1'b1;
              pins_reg[1] <= 1'b1;
              refresh_count <= '0;
              state <= REFRESH_WAIT;
            end else begin
              pixel_x <= next_x;
              pixel_y <= next_y;
              pixel_index <= pixel_index + 1'b1;
              pixel_low_byte <= next_pixel_color[7:0];
              byte_shift <= next_pixel_color[14:8];
              bit_index <= 4'd7;
              byte_low <= 1'b0;
              pins_reg[0] <= next_pixel_color[15];
              pins_reg[1] <= 1'b0;
              state <= CLOCK_LOW;
            end
          end else begin
            half_count <= half_count + 1'b1;
          end
        end
        REFRESH_WAIT: begin
          if (refresh_count == REFRESH_COUNT_WIDTH'(REFRESH_WAIT_CYCLES - 1)) begin
            // Keep the scale fixed; the next valid rolling window supplies fresh bus activity.
            state <= WAIT_START;
          end else begin
            refresh_count <= refresh_count + 1'b1;
          end
        end
        default: begin
          state <= WAIT_START;
          pins_reg <= OLED_IDLE;
        end
      endcase
    end
  end
endmodule
