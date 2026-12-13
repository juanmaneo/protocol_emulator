// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// FPGA replacement for systemverilog/rtl/br_sram_macro.sv, which wraps the IHP macro RM_IHPSG13_1P_64x16_c2. That
// macro exists only in the ASIC flow, so the FPGA source list uses this file instead, under the same
// module name and ports. The behaviour is that of systemverilog/rtl/br_sram.sv, the reference model: a write takes
// effect on the rising edge that ends its cycle and rdata then holds the word written (write-through);
// a read returns the word in the following cycle, and rdata holds its value while ce is low.
// Vivado infers a block or distributed RAM from the array. The array starts at zero, as Xilinx RAM
// does by default, so simulation starts from the same state as the board.
module br_sram_macro (
    input  logic        clk,
    input  logic        ce,
    input  logic        we,
    input  logic [5:0]  addr,
    input  logic [15:0] wdata,
    output logic [15:0] rdata
);
  logic [15:0] mem [64];

  initial begin
    for (int i = 0; i < 64; i++) mem[i] = '0;
  end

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
