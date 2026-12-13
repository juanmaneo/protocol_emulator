// SPDX-License-Identifier: Apache-2.0
// Blackbox view of the hardened br_bridge macro for the brick flow (scripts/librelane/br_brick.json).
// Signal ports are those of target/librelane/macros/br_bridge/br_bridge.blackbox.v. The VPWR and VGND
// pins are left out because br_etpu_grid does not connect them; the flow ties them to the power grid
// through PDN_MACRO_CONNECTIONS.
// The parameters are those of systemverilog/rtl/br_bridge.sv, which br_etpu_grid overrides; the generated blackbox
// has none, so Yosys would reject the override. The bodies are empty: the LEF, GDS and liberty files
// of the macro supply the implementation.
/* verilator lint_off UNUSEDPARAM */
module br_bridge #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 4,
    parameter int N_OUT = 8,
    parameter int CPU_CACHE_LINES = 2
) (
  input clk,
  input rst_n,
  input [7:0] ext_in,
  output [7:0] ext_out,
  input cfg_shift,
  input cfg_in,
  input cfg_update,
  input [2:0] req_valid,
  input [2:0] req_write,
  input [17:0] req_addr,
  input [47:0] req_wdata,
  output [2:0] req_ready,
  output [3:0] rsp_valid,
  output [15:0] rsp_data,
  output snoop_valid,
  output [5:0] snoop_addr,
  output [1:0] snoop_client
);
endmodule
/* verilator lint_on UNUSEDPARAM */
