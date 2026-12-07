// SPDX-License-Identifier: Apache-2.0
// Port-only blackbox of the IHP SG13CMOS5L SRAM macro RM_IHPSG13_1P_64x16_c2, used as the
// LibreLane "vh" view (linter and synthesis). Ports match
// libs.ref/sg13cmos5l_sram/verilog/RM_IHPSG13_1P_64x16_c2.v and the macro LEF/liberty.
(* blackbox *)
module RM_IHPSG13_1P_64x16_c2 (
    input  wire        A_CLK,
    input  wire        A_MEN,
    input  wire        A_WEN,
    input  wire        A_REN,
    input  wire [5:0]  A_ADDR,
    input  wire [15:0] A_DIN,
    input  wire        A_DLY,
    output wire [15:0] A_DOUT
);
endmodule
