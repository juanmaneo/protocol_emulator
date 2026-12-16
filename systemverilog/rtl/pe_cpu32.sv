// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The 32-bit CPU with a shared fetch block (docs/architecture.md, "Target" and "Grid
// routing"). It is protocol_emulator at SLICES = 8 and nothing else: no logic of its own, so the
// core is not duplicated, and the Rust model (Cpu<8>, `protocol_emulator --slices 8`) stays the
// reference.
//
// Shared fetch block: there is ONE instruction memory, ONE decoder, ONE program counter and one
// set of pipeline latches for the whole CPU. Four 8-bit tiny-CPU datapaths run in lock-step from
// them, bits 7:0 (CPU 0) to bits 31:24 (CPU 3). Each tiny CPU is two 4-bit nibble slices
// (pe_alu_slice), so the datapath is eight slices joined by the core's `carry` vector. The core
// holds the registers, Q and the operand muxes as W = 32 bit vectors; slice k is the 4-bit part
// of them at bits 4k+3:4k.
//
// Slice k takes its carry in from carry[k], and carry[k+1] is its carry out:
//
//   carry[0]  carry in of CPU 0, from control (0, C or 1 by function)
//   carry[1]  nibble link inside CPU 0 (bit 3/4)
//   carry[2]  L1, CPU 0 -> CPU 1 (bit 7/8)
//   carry[3]  nibble link inside CPU 1 (bit 11/12)
//   carry[4]  L2, CPU 1 -> CPU 2 (bit 15/16)
//   carry[5]  nibble link inside CPU 2 (bit 19/20)
//   carry[6]  L3, CPU 2 -> CPU 3 (bit 23/24)
//   carry[7]  nibble link inside CPU 3 (bit 27/28)
//   carry[8]  carry out of CPU 3, the C flag
//
// The grid links L1 to L3 (docs/architecture.md, "Grid routing") sit at the byte boundaries 7/8,
// 15/16 and 23/24, where carry[2], carry[4] and carry[6] cross. The cache levels with the same
// names are a separate design. The zero flag is the NOR of all 32 result bits, and the flags (C, Z)
// reach the one control block, so every datapath takes the same branch. Shifts cross the slice
// boundaries, and the bit entering at either end of the word is 0.
//
// The pins stay 8 bits. OUT drives pins_out from bits 7:0 of its register, so the upper three bytes
// never reach a pin. IN and LDI write their 8-bit value zero-extended to 32 bits, so CPUs 1 to 3
// write zeros.
//
// Brick link: this 32-bit CPU is one brick of a wider CPU (protocol_emulator, "Brick link"). HAS_LO
// and HAS_HI say whether a brick sits below or above it. The link ports are passed straight through
// to the core. A stand-alone brick has both parameters clear. The instantiator then ties the link
// inputs to the single-CPU values (zero_lo_in 1, the others 0) and leaves the link outputs unused.
module pe_cpu32 #(
    parameter bit HAS_LO = 1'b0,
    parameter bit HAS_HI = 1'b0,
    parameter bit CASCADE_SYNC = 1'b0
) (
    input  logic        clk,
    input  logic        rst_n,
    input  logic [7:0]  pins_in,
    output logic [7:0]  pins_out,
    output logic [5:0]  pc,
    // Instruction memory write port, shared by the four datapaths. It is not reset, so the whole
    // image must be loaded.
    input  logic        imem_we,
    input  logic [5:0]  imem_addr,
    input  logic [15:0] imem_data,
    // Set by an illegal instruction in EX. The CPU then stops and holds its state.
    output logic        trap,
    output logic [5:0]  trap_pc,
    output logic [15:0] trap_word,
    // Memory port, the CPU side of the grid cache hierarchy (pe_cache_hier).
    output logic        mem_req_valid,
    output logic        mem_req_write,
    output logic [6:0]  mem_req_addr,
    output logic [31:0] mem_req_wdata,
    input  logic        mem_req_ready,
    input  logic        mem_rsp_valid,
    input  logic [31:0] mem_rsp_data,
    // Brick link, as protocol_emulator.
    input  logic        carry_lo_in,
    output logic        carry_hi_out,
    input  logic        zero_lo_in,
    output logic        zero_hi_out,
    input  logic        shl_lo_in_f,
    input  logic        shl_lo_in_q,
    output logic        shl_hi_out_f,
    output logic        shl_hi_out_q,
    input  logic        shr_hi_in_f,
    input  logic        shr_hi_in_q,
    output logic        shr_lo_out_f,
    output logic        shr_lo_out_q,
    input  logic        flag_c_hi_in,
    input  logic        flag_z_hi_in,
    output logic        flag_c_lo_out,
    output logic        flag_z_lo_out,
    input  logic        cascade_advance = 1'b1,
    output logic        cascade_ready,
    output logic        cascade_trap_pending,
    output logic [5:0]  cascade_trap_pc,
    output logic [15:0] cascade_trap_word
);
  // Eight 4-bit slices: four 8-bit tiny CPUs of two nibbles each.
  localparam int SLICES = 8;

  protocol_emulator #(
      .SLICES(SLICES),
      .HAS_LO(HAS_LO),
      .HAS_HI(HAS_HI),
      .CASCADE_SYNC(CASCADE_SYNC)
  ) u_core (
      .clk,
      .rst_n,
      .pins_in,
      .pins_out,
      .pc,
      .imem_we,
      .imem_addr,
      .imem_data,
      .trap,
      .trap_pc,
      .trap_word,
      .mem_req_valid,
      .mem_req_write,
      .mem_req_addr,
      .mem_req_wdata,
      .mem_req_ready,
      .mem_rsp_valid,
      .mem_rsp_data,
      .carry_lo_in,
      .carry_hi_out,
      .zero_lo_in,
      .zero_hi_out,
      .shl_lo_in_f,
      .shl_lo_in_q,
      .shl_hi_out_f,
      .shl_hi_out_q,
      .shr_hi_in_f,
      .shr_hi_in_q,
      .shr_lo_out_f,
      .shr_lo_out_q,
      .flag_c_hi_in,
      .flag_z_hi_in,
      .flag_c_lo_out,
      .flag_z_lo_out,
      .cascade_advance,
      .cascade_ready,
      .cascade_trap_pending,
      .cascade_trap_pc,
      .cascade_trap_word
  );
endmodule
