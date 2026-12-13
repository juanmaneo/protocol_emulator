// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Maps the br_sram interface onto the IHP CMOS5L macro RM_IHPSG13_1P_64x16_c2. The macro has
// separate enables. A_DLY is "MANDATORY setting: Tie to 1" in the datasheet, so it is tied
// high here. A_MEN and A_REN follow ce and A_WEN follows we, so a write is the datasheet's
// "Write-Through" mode (MEN, REN and WEN high), and A_DOUT then holds the word written, as in
// br_sram. The datasheet text does not state that output clearly (its timing diagram is hard to
// read in text form), so the value comes from the PDK functional model (dr_r <= A_DIN in
// write-through mode). br_efpga_client's write readback depends on it.
// The macro registers its read output: A_DOUT holds the word of an access during the following
// cycle. Clock-to-data is 5.05 ns worst case (wc_1d08V_125C), about half a cycle at 96 MHz, so
// the caller must capture it with its own flop before using it, as br_sram_arbiter does.
module br_sram_macro (
    input  logic        clk,
    input  logic        ce,
    input  logic        we,
    input  logic [5:0]  addr,
    input  logic [15:0] wdata,
    output logic [15:0] rdata
);
  RM_IHPSG13_1P_64x16_c2 u_macro (
      .A_CLK (clk),
      .A_MEN (ce),
      .A_WEN (we),
      .A_REN (ce),
      .A_ADDR(addr),
      .A_DIN (wdata),
      .A_DLY (1'b1),
      .A_DOUT(rdata)
  );
endmodule
