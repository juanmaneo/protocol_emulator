// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Sends the board-specific SSD1331 power-up sequence. The OLED pins belong to this sequencer until
// arty_a7_oled_spi_demo starts, and the brick's program never drives them. The sequence is not in
// the 64-word instruction memory, so the program's words are free for its own work.
module arty_a7_oled_init #(
    parameter int unsigned POWER_WAIT_CYCLES = 2_000_000,
    parameter int unsigned RESET_CYCLES = 300,
    parameter int unsigned RESET_RECOVERY_CYCLES = 300,
    parameter int unsigned CLEAR_WAIT_CYCLES = 500_000,
    parameter int unsigned VCC_WAIT_CYCLES = 2_500_000,
    parameter int unsigned DISPLAY_WAIT_CYCLES = 10_000_000,
    parameter int unsigned SPI_HALF_PERIOD_CYCLES = 8
) (
    input  logic       clk,
    input  logic       rst_n,
    output logic       done,
    output logic [5:0] pins
);
  localparam int PIN_MOSI = 0;
  localparam int PIN_SCK = 1;
  localparam int PIN_CS_N = 2;

  localparam int PIN_VCC_EN = 5;
  localparam logic [5:0] IDLE_PINS = 6'b010110;
  localparam logic [11:0] RESET_LAST = 12'(RESET_CYCLES - 1);
  localparam logic [11:0] RESET_RECOVERY_LAST = 12'(RESET_RECOVERY_CYCLES - 1);
  localparam logic [23:0] POWER_WAIT_LAST = 24'(POWER_WAIT_CYCLES - 1);
  localparam logic [23:0] CLEAR_WAIT_LAST = 24'(CLEAR_WAIT_CYCLES - 1);
  localparam logic [23:0] VCC_WAIT_LAST = 24'(VCC_WAIT_CYCLES - 1);
  localparam logic [23:0] DISPLAY_WAIT_LAST = 24'(DISPLAY_WAIT_CYCLES - 1);
  localparam logic [2:0] SPI_HALF_PERIOD_LAST = 3'(SPI_HALF_PERIOD_CYCLES - 1);
  localparam logic [5:0] VCC_ENABLE_INDEX = 6'd43;
  localparam logic [5:0] DISPLAY_ON_INDEX = 6'd44;
  localparam logic [5:0] COLUMN_START_INDEX = 6'd45;
  localparam logic [5:0] WINDOW_END_INDEX = 6'd50;

  typedef enum logic [3:0] {
    ST_POWER_WAIT,
    ST_RESET_PULSE,
    ST_RESET_RECOVERY,
    ST_BYTE_START,
    ST_CLOCK_HIGH,
    ST_CLOCK_LOW,
    ST_BYTE_END,
    ST_CLEAR_WAIT,
    ST_VCC_WAIT,
    ST_DISPLAY_WAIT,
    ST_COMPLETE
  } state_t;

  // FPGA configuration sets flops to zero; keep this encoding so startup begins in the rail wait.
  (* fsm_encoding = "none" *) state_t state;
  logic [11:0] reset_count;
  logic [23:0] wait_count;
  logic [2:0] half_count;
  logic [5:0] byte_index;
  logic [2:0] bit_index;
  logic [6:0] shift_tail;
  logic [5:0] pins_reg;
  logic done_reg;
  logic [7:0] current_byte;

  always_comb begin
    pins = (!rst_n || state == ST_POWER_WAIT) ? IDLE_PINS : pins_reg;
    done = rst_n && done_reg;
  end

  assign current_byte = init_byte(byte_index);

  // Table 10 of the SSD1331 datasheet frames commands and their parameters with D/C# low.
  // After setting the window, pixel writes begin with D/C# high, with no Write RAM opcode.
  function automatic logic [7:0] init_byte(input logic [5:0] index);
    case (index)
      6'd0: init_byte = 8'hFD;
      6'd1: init_byte = 8'h12;
      6'd2: init_byte = 8'hAE;
      6'd3: init_byte = 8'hA0;
      6'd4: init_byte = 8'h72;
      6'd5: init_byte = 8'hA1;
      6'd6: init_byte = 8'h00;
      6'd7: init_byte = 8'hA2;
      6'd8: init_byte = 8'h00;
      6'd9: init_byte = 8'hA4;
      6'd10: init_byte = 8'hA8;
      6'd11: init_byte = 8'h3F;
      6'd12: init_byte = 8'hAD;
      6'd13: init_byte = 8'h8E;
      6'd14: init_byte = 8'hB0;
      6'd15: init_byte = 8'h0B;
      6'd16: init_byte = 8'hB1;
      6'd17: init_byte = 8'h31;
      6'd18: init_byte = 8'hB3;
      6'd19: init_byte = 8'hF0;
      6'd20: init_byte = 8'h8A;
      6'd21: init_byte = 8'h64;
      6'd22: init_byte = 8'h8B;
      6'd23: init_byte = 8'h78;
      6'd24: init_byte = 8'h8C;
      6'd25: init_byte = 8'h64;
      6'd26: init_byte = 8'hBB;
      6'd27: init_byte = 8'h3A;
      6'd28: init_byte = 8'hBE;
      6'd29: init_byte = 8'h3E;
      6'd30: init_byte = 8'h87;
      6'd31: init_byte = 8'h06;
      6'd32: init_byte = 8'h81;
      6'd33: init_byte = 8'h91;
      6'd34: init_byte = 8'h82;
      6'd35: init_byte = 8'h50;
      6'd36: init_byte = 8'h83;
      6'd37: init_byte = 8'h7D;
      6'd38: init_byte = 8'h2E;
      6'd39: init_byte = 8'h25;
      6'd40: init_byte = 8'h00;
      6'd41: init_byte = 8'h00;
      6'd42: init_byte = 8'h5F;
      6'd43: init_byte = 8'h3F;
      6'd44: init_byte = 8'hAF;
      6'd45: init_byte = 8'h15;
      6'd46: init_byte = 8'h00;
      6'd47: init_byte = 8'h5F;
      6'd48: init_byte = 8'h75;
      6'd49: init_byte = 8'h00;
      6'd50: init_byte = 8'h3F;
      default: init_byte = '0;
    endcase
  endfunction

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state       <= ST_POWER_WAIT;
      reset_count <= '0;
      wait_count  <= '0;
      half_count  <= '0;
      byte_index  <= '0;
      bit_index   <= '0;
      shift_tail  <= '0;
      pins_reg    <= IDLE_PINS;
      done_reg    <= 1'b0;
    end else begin
      case (state)
        ST_POWER_WAIT: begin
          if (wait_count == POWER_WAIT_LAST) begin
            wait_count <= '0;
            pins_reg <= 6'b000110;
            state <= ST_RESET_PULSE;
          end else begin
            wait_count <= wait_count + 24'd1;
          end
        end
        ST_RESET_PULSE: begin
          if (reset_count == RESET_LAST) begin
            reset_count <= '0;
            pins_reg <= IDLE_PINS;
            state <= ST_RESET_RECOVERY;
          end else begin
            reset_count <= reset_count + 12'd1;
          end
        end
        ST_RESET_RECOVERY: begin
          if (reset_count == RESET_RECOVERY_LAST) begin
            reset_count <= '0;
            byte_index <= '0;
            state <= ST_BYTE_START;
          end else begin
            reset_count <= reset_count + 12'd1;
          end
        end
        ST_BYTE_START: begin
          pins_reg[PIN_CS_N] <= 1'b0;
          pins_reg[PIN_MOSI] <= current_byte[7];
          pins_reg[PIN_SCK] <= 1'b1;
          shift_tail <= current_byte[6:0];
          bit_index <= 3'd7;
          half_count <= '0;
          state <= ST_CLOCK_HIGH;
        end
        ST_CLOCK_HIGH: begin
          if (half_count == SPI_HALF_PERIOD_LAST) begin
            half_count <= '0;
            pins_reg[PIN_SCK] <= 1'b0;
            if (bit_index != 3'd7) begin
              pins_reg[PIN_MOSI] <= shift_tail[6];
              shift_tail <= {shift_tail[5:0], 1'b0};
            end
            state <= ST_CLOCK_LOW;
          end else begin
            half_count <= half_count + 3'd1;
          end
        end
        ST_CLOCK_LOW: begin
          if (half_count == SPI_HALF_PERIOD_LAST) begin
            half_count <= '0;
            pins_reg[PIN_SCK] <= 1'b1;
            if (bit_index == 3'd0) begin
              state <= ST_BYTE_END;
            end else begin
              bit_index <= bit_index - 3'd1;
              state <= ST_CLOCK_HIGH;
            end
          end else begin
            half_count <= half_count + 3'd1;
          end
        end
        ST_BYTE_END: begin
          // Keep CS# asserted for a full 80 ns half-period after the final sample (tCSH >= 60 ns).
          if (half_count != SPI_HALF_PERIOD_LAST) begin
            half_count <= half_count + 3'd1;
          end else if (byte_index == VCC_ENABLE_INDEX) begin
            pins_reg[PIN_CS_N] <= 1'b1;
            wait_count <= '0;
            state <= ST_CLEAR_WAIT;
          end else if (byte_index == DISPLAY_ON_INDEX) begin
            pins_reg[PIN_CS_N] <= 1'b1;
            wait_count <= '0;
            state <= ST_DISPLAY_WAIT;
          end else if (byte_index == WINDOW_END_INDEX) begin
            pins_reg[PIN_CS_N] <= 1'b1;
            done_reg <= 1'b1;
            state <= ST_COMPLETE;
          end else begin
            byte_index <= byte_index + 6'd1;
            state <= ST_BYTE_START;
          end
        end
        // Digilent's OLEDrgb_Clear waits 5 ms before enabling panel VCC.
        ST_CLEAR_WAIT: begin
          if (wait_count == CLEAR_WAIT_LAST) begin
            wait_count <= '0;
            pins_reg[PIN_VCC_EN] <= 1'b1;
            state <= ST_VCC_WAIT;
          end else begin
            wait_count <= wait_count + 24'd1;
          end
        end
        ST_VCC_WAIT: begin
          if (wait_count == VCC_WAIT_LAST) begin
            wait_count <= '0;
            byte_index <= DISPLAY_ON_INDEX;
            state <= ST_BYTE_START;
          end else begin
            wait_count <= wait_count + 24'd1;
          end
        end
        ST_DISPLAY_WAIT: begin
          if (wait_count == DISPLAY_WAIT_LAST) begin
            wait_count <= '0;
            byte_index <= COLUMN_START_INDEX;
            state <= ST_BYTE_START;
          end else begin
            wait_count <= wait_count + 24'd1;
          end
        end
        ST_COMPLETE: begin
          pins_reg[PIN_CS_N] <= 1'b1;
          pins_reg[PIN_SCK] <= 1'b1;
        end
        default: begin
          state <= ST_POWER_WAIT;
        end
      endcase
    end
  end
endmodule
