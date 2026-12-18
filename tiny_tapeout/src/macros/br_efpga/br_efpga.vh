// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Port-only blackbox of the hardened br_efpga macro (scripts/librelane/tt_br_efpga.json), used as
// the LibreLane "vh" view (linter and synthesis). Ports match systemverilog/rtl/br_efpga.sv at its
// defaults. br_brick passes the parameters explicitly, so they are declared here; the macro is only
// valid at these values.
(* blackbox *)
module br_efpga #(
    parameter N_EXT = 8,
    parameter N_LUT = 4,
    parameter N_OUT = 8,
    parameter N_INT_IN = 2,
    parameter N_INT_OUT = 3
) (
    input  wire       clk,
    input  wire       rst_n,
    input  wire [7:0] ext_in,
    output wire [7:0] ext_out,
    input  wire [1:0] int_in,
    output wire [2:0] int_out,
    input  wire       cfg_shift,
    input  wire       cfg_in,
    input  wire       cfg_update
);
endmodule
