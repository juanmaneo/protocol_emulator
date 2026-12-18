// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Port-only blackbox of the hardened pe_instruction_memory macro (scripts/librelane/tt_pe_imem.json),
// used as the LibreLane "vh" view (linter and synthesis). Ports match
// systemverilog/rtl/pe_instruction_memory.sv.
(* blackbox *)
module pe_instruction_memory (
    input  wire        clk,
    input  wire        write_enable,
    input  wire [5:0]  write_address,
    input  wire [15:0] write_data,
    input  wire [5:0]  read_address,
    output wire [15:0] read_data
);
endmodule
