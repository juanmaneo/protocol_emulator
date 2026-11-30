// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps

// A deterministic SPI slave and free-running rolling capture for the FPGA demo. The core drives
// CS#, MOSI and SCK; an LFSR changes the MISO reply on each frame so the echoed MOSI data varies.
module arty_a7_spi_monitor (
    input  logic        clk,
    input  logic        rst_n,
    input  logic        enable,
    input  logic [2:0]  spi_out,
    output logic [7:0]  spi_in,
    output logic [3:0]  jc,
    output logic [927:0] trace_bus,
    output logic        trace_valid
);
  localparam int TRACE_SAMPLES = 232;

  logic spi_miso;
  logic [7:0] slave_reply;
  logic armed;
  logic prev_cs_n;
  logic prev_sck;
  logic [2:0] slave_bit;
  logic [7:0] sample_count;

  assign spi_in = {spi_miso, 7'b0};
  // JC pins 1..4 expose CS#, MOSI, SCK and the internal slave's MISO response.
  assign jc = {spi_miso, spi_out[1], spi_out[0], spi_out[2]};

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      spi_miso <= 1'b0;
      slave_reply <= 8'hA5;
      armed <= 1'b0;
      prev_cs_n <= 1'b1;
      prev_sck <= 1'b0;
      slave_bit <= '0;
      sample_count <= '0;
      trace_bus <= {TRACE_SAMPLES{4'b1000}};
      trace_valid <= 1'b0;
    end else if (!enable) begin
      spi_miso <= 1'b0;
      slave_reply <= 8'hA5;
      armed <= 1'b0;
      prev_cs_n <= 1'b1;
      prev_sck <= 1'b0;
      slave_bit <= '0;
      sample_count <= '0;
      trace_bus <= {TRACE_SAMPLES{4'b1000}};
      trace_valid <= 1'b0;
    end else begin
      trace_bus <= {{spi_out[2], spi_out[1], spi_out[0], spi_miso}, trace_bus[927:4]};
      if (!trace_valid) begin
        if (sample_count == 8'(TRACE_SAMPLES - 1)) begin
          trace_valid <= 1'b1;
        end else begin
          sample_count <= sample_count + 1'b1;
        end
      end

      prev_sck <= spi_out[1];
      if (!armed) begin
        if (spi_out[2]) begin
          armed <= 1'b1;
          prev_cs_n <= 1'b1;
        end
      end else begin
        prev_cs_n <= spi_out[2];

        if (prev_cs_n && !spi_out[2]) begin
          slave_bit <= '0;
          spi_miso <= slave_reply[7];
        end else if (!spi_out[2] && prev_sck && !spi_out[1]) begin
          if (slave_bit < 7) begin
            slave_bit <= slave_bit + 1'b1;
            spi_miso <= slave_reply[6 - slave_bit];
          end
        end

        if (!prev_cs_n && spi_out[2]) begin
          slave_reply <= {slave_reply[6:0],
                          slave_reply[7] ^ slave_reply[5] ^ slave_reply[4] ^ slave_reply[3]};
          spi_miso <= 1'b0;
        end
      end
    end
  end
endmodule
