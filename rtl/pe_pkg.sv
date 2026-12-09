// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Constants of the protocol emulator ISA. The specification is docs/isa.md.
// Every value is listed even when a module uses only some of them.
/* verilator lint_off UNUSEDPARAM */
package pe_pkg;
  localparam int IMEM_WORDS = 64;
  localparam int NUM_REGS = 8;
  localparam logic [15:0] NOP_WORD = 16'hE000;

  // ALU function, word bits 14:12.
  localparam logic [2:0] ALU_ADD = 3'd0;
  localparam logic [2:0] ALU_ADC = 3'd1;
  localparam logic [2:0] ALU_SUB = 3'd2;
  localparam logic [2:0] ALU_SBC = 3'd3;
  localparam logic [2:0] ALU_AND = 3'd4;
  localparam logic [2:0] ALU_OR = 3'd5;
  localparam logic [2:0] ALU_XOR = 3'd6;
  localparam logic [2:0] ALU_ANDN = 3'd7;

  // Source operands, word bits 11:9.
  localparam logic [2:0] SRC_AQ = 3'd0;
  localparam logic [2:0] SRC_AB = 3'd1;
  localparam logic [2:0] SRC_ZQ = 3'd2;
  localparam logic [2:0] SRC_ZB = 3'd3;
  localparam logic [2:0] SRC_ZA = 3'd4;

  // Destinations, word bits 8:6.
  localparam logic [2:0] DST_Q = 3'd0;
  localparam logic [2:0] DST_NOP = 3'd1;
  localparam logic [2:0] DST_RAM = 3'd2;
  localparam logic [2:0] DST_RAMSHR = 3'd3;
  localparam logic [2:0] DST_RAMSHL = 3'd4;

  // Control sub-opcode, word bits 14:12 when bit 15 is set.
  localparam logic [2:0] CTL_JMP = 3'd0;
  localparam logic [2:0] CTL_OUT = 3'd1;
  localparam logic [2:0] CTL_IN = 3'd2;
  localparam logic [2:0] CTL_WAIT = 3'd3;
  localparam logic [2:0] CTL_LDI = 3'd4;
  localparam logic [2:0] CTL_DLY = 3'd5;
  localparam logic [2:0] CTL_NOP = 3'd6;
  // LD and ST, both with bit 15 set: bit 11 = ST (0 for LD), bits 10:8 = Rn, bit 7 = 0,
  // bits 6:0 = word address. Illegal when MEM_EN is clear in protocol_emulator.
  localparam logic [2:0] CTL_MEM = 3'd7;

  // Jump condition, word bits 11:9 of JMP.
  localparam logic [2:0] COND_ALWAYS = 3'd0;
  localparam logic [2:0] COND_Z = 3'd1;
  localparam logic [2:0] COND_NZ = 3'd2;
  localparam logic [2:0] COND_C = 3'd3;
  localparam logic [2:0] COND_NC = 3'd4;
  localparam logic [2:0] COND_PIN_HI = 3'd5;
  localparam logic [2:0] COND_PIN_LO = 3'd6;
  localparam logic [2:0] COND_RESERVED = 3'd7;

  // Write-back value of an EX result, chosen per nibble (pe_nibble), word bits from the destination.
  localparam logic [2:0] WB_NONE = 3'd0;
  localparam logic [2:0] WB_ALU = 3'd1;
  localparam logic [2:0] WB_SHR = 3'd2;
  localparam logic [2:0] WB_SHL = 3'd3;
  localparam logic [2:0] WB_IMM = 3'd4;
  localparam logic [2:0] WB_MEM = 3'd5;

  // Next value of Q in EX: hold, the ALU result, or Q shifted right or left.
  localparam logic [1:0] Q_HOLD = 2'd0;
  localparam logic [1:0] Q_ALU = 2'd1;
  localparam logic [1:0] Q_SHR = 2'd2;
  localparam logic [1:0] Q_SHL = 2'd3;
endpackage
/* verilator lint_on UNUSEDPARAM */
