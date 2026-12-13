// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Single-port bridge SRAM model, 64 words of 16 bits. An access takes effect on the rising edge
// that ends its cycle, and rdata holds the word read or written during the following cycle. A
// write is write-through, so rdata is the new word. The hardware version is systemverilog/rtl/br_sram_macro.sv,
// which wraps the IHP CMOS5L macro RM_IHPSG13_1P_64x16_c2 (see docs/verification.md). This model
// is the reference for that wrapper's tests.
module br_sram #(
    parameter int WORDS = 64,
    parameter int WIDTH = 16
) (
    input  logic                       clk,
    input  logic                       ce,
    input  logic                       we,
    input  logic [$clog2(WORDS)-1:0]   addr,
    input  logic [WIDTH-1:0]           wdata,
    output logic [WIDTH-1:0]           rdata
);
  logic [WIDTH-1:0] mem [WORDS];

  always_ff @(posedge clk) begin
    if (ce) begin
      if (we) begin
        mem[addr] <= wdata;
        rdata <= wdata;
      end else begin
        rdata <= mem[addr];
      end
    end
  end
endmodule
