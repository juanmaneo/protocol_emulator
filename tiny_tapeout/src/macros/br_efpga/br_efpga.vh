// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Port-only blackbox of the hardened br_efpga macro (scripts/librelane/tt_br_efpga.json), used as
// the LibreLane "vh" view (linter and synthesis). Ports match systemverilog/rtl/br_efpga.sv at its
// defaults. br_brick passes the parameters explicitly, so they are declared here; the macro is only
// valid at these values.
(* blackbox *)
module br_efpga #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 4,
    parameter int N_OUT = 8,
    parameter int N_INT_IN = 2,
    parameter int N_INT_OUT = 3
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
  // An undefined module is intentional: Verilator rejects it even with --Wno-fatal, unlike $error/$fatal.
  if (N_EXT != 8 || N_LUT != 4 || N_OUT != 8 || N_INT_IN != 2 || N_INT_OUT != 3) begin : g_unsupported_config
    br_efpga_unsupported_parameter_override u_unsupported_parameter_override ();
  end
endmodule
