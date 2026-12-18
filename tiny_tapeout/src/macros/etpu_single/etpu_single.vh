// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Port-only blackbox of the hardened etpu_single macro (scripts/librelane/tt_etpu_single.json), used
// as the LibreLane "vh" view (linter and synthesis). Ports match systemverilog/rtl/etpu_single.sv.
// br_brick passes ACC_W explicitly, so it is declared here; the macro is only valid at 32.
(* blackbox *)
module etpu_single #(
    parameter int ACC_W = 32
) (
    input  wire        clk,
    input  wire        rst_n,
    input  wire        start,
    input  wire [5:0]  base_addr,
    input  wire [5:0]  stream_addr,
    input  wire [5:0]  stream_count,
    input  wire [5:0]  result_addr,
    output wire        busy,
    output wire        done,
    output wire        req_valid,
    output wire        req_write,
    output wire [5:0]  req_addr,
    output wire [15:0] req_wdata,
    input  wire        req_ready,
    input  wire        rsp_valid,
    input  wire [15:0] rsp_data
);
  // An undefined module is intentional: Verilator rejects it even with --Wno-fatal, unlike $error/$fatal.
  if (ACC_W != 32) begin : g_unsupported_config
    etpu_single_unsupported_parameter_override u_unsupported_parameter_override ();
  end
endmodule
