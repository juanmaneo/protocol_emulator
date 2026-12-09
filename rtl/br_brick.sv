// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One Matriochki brick (docs/architecture.md, "Matriochki" and "Target"): a 32-bit CPU (pe_cpu32),
// its L1/L2/L3 cache hierarchy (pe_cache_hier) and the fabric of four bridges with four eTPUs
// (br_etpu_grid). Wiring:
//   CPU memory port      -> cache CPU port
//   cache client 0 (br_req_*, br_rsp_*) of bridge b  <->  grid CPU port (req_*, rsp_*) of bridge b
//   grid snoop_*         -> cache snoop_*
// The cache's four client-0 ports are the four bridges' CPU ports, so each bridge sees the brick's
// CPU through its cache, as the grid does on its own.
//
// Brick link. HAS_LO and HAS_HI are passed to the CPU, and the CPU's link ports are passed through
// unchanged (see protocol_emulator, "Brick link"). A stand-alone brick keeps both clear and ties
// the link inputs to the single-CPU values, which is done in the bench.
//
// eTPU job control (option (a): the fabric drives start and sel). Each eTPU's start and sel come
// from two output bits of the eFPGA of one bridge. The bit choice is a decision for the user, not
// fixed by the docs (docs/architecture.md and docs/STATUS.md do not name the bits):
//   eTPU 0: start = ext_out[0][0], sel = ext_out[0][1]   (bridge 0, North, holds port a)
//   eTPU 1: start = ext_out[0][2], sel = ext_out[0][3]   (bridge 0, North, holds port a)
//   eTPU 2: start = ext_out[3][0], sel = ext_out[3][1]   (bridge 3, South, holds port a)
//   eTPU 3: start = ext_out[3][2], sel = ext_out[3][3]   (bridge 3, South, holds port a)
// Each eTPU is started by the bridge that holds its port a, so sel = 0 runs the job from that
// bridge's SRAM. Bridges 1 and 2 drive no eTPU control; their ext_out bits are free for the
// fabric's own use. start is a level: etpu_dual takes a rising edge, so the fabric holds start high
// for one job and must drop it before the next one.
//
// Job parameters. All four eTPUs share the four SRAM addresses below (six bits, 16-bit words of the
// bridge that runs the job). The defaults put the job in words 0 to 7 of its bridge: operand rows
// at words 0 and 1, the stream at words 2 and 3, and the four result halves at words 4 to 7. The CPU
// words 0 to 3 of every bridge (CPU addresses 32b+0 to 32b+3, with b the bridge) share those SRAM
// words, so a program that uses them must not expect the job to leave them alone.
//
// MEM_EN is not a parameter here. pe_cpu32 has no MEM_EN (it is protocol_emulator at SLICES = 8,
// with MEM_EN left at its default of 1), and that module is not edited for this brick, so the
// memory port is always on.
module br_brick #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 4,
    parameter int N_OUT = 8,
    parameter int CPU_CACHE_LINES = 2,
    parameter int ACC_W = 32,
    parameter int L1_LINES = 1,
    parameter int L2_LINES = 2,
    parameter int L3_LINES = 4,
    parameter bit HAS_LO = 1'b0,
    parameter bit HAS_HI = 1'b0,
    parameter logic [5:0] ETPU_BASE_ADDR = 6'd0,
    parameter logic [5:0] ETPU_STREAM_ADDR = 6'd2,
    parameter logic [5:0] ETPU_STREAM_COUNT = 6'd2,
    parameter logic [5:0] ETPU_RESULT_ADDR = 6'd4
) (
    input  logic                  clk,
    input  logic                  rst_n,

    // CPU pins and instruction memory, as pe_cpu32.
    input  logic [7:0]            pins_in,
    output logic [7:0]            pins_out,
    output logic [5:0]            pc,
    input  logic                  imem_we,
    input  logic [5:0]            imem_addr,
    input  logic [15:0]           imem_data,
    output logic                  trap,
    output logic [5:0]            trap_pc,
    output logic [15:0]           trap_word,

    // Brick link, as pe_cpu32 (see protocol_emulator, "Brick link").
    input  logic                  carry_lo_in,
    output logic                  carry_hi_out,
    input  logic                  zero_lo_in,
    output logic                  zero_hi_out,
    input  logic                  shl_lo_in_f,
    input  logic                  shl_lo_in_q,
    output logic                  shl_hi_out_f,
    output logic                  shl_hi_out_q,
    input  logic                  shr_hi_in_f,
    input  logic                  shr_hi_in_q,
    output logic                  shr_lo_out_f,
    output logic                  shr_lo_out_q,
    input  logic                  flag_c_hi_in,
    input  logic                  flag_z_hi_in,
    output logic                  flag_c_lo_out,
    output logic                  flag_z_lo_out,

    // eFPGA pins of each bridge b (index b): external inputs, external outputs, and the serial
    // configuration chain of br_efpga.
    input  logic [3:0][N_EXT-1:0] ext_in,
    output logic [3:0][N_OUT-1:0] ext_out,
    input  logic [3:0]            cfg_shift,
    input  logic [3:0]            cfg_in,
    input  logic [3:0]            cfg_update,

    // eTPU status, index k for eTPU k.
    output logic [3:0]            etpu_busy,
    output logic [3:0]            etpu_done
);
  logic        mem_req_valid;
  logic        mem_req_write;
  logic [6:0]  mem_req_addr;
  logic [31:0] mem_req_wdata;
  logic        mem_req_ready;
  logic        mem_rsp_valid;
  logic [31:0] mem_rsp_data;

  logic [3:0]        br_req_valid;
  logic [3:0]        br_req_write;
  logic [3:0][5:0]   br_req_addr;
  logic [3:0][15:0]  br_req_wdata;
  logic [3:0]        br_req_ready;
  logic [3:0]        br_rsp_valid;
  logic [3:0][15:0]  br_rsp_data;

  logic [3:0]        snoop_valid;
  logic [3:0][5:0]   snoop_addr;
  logic [3:0][1:0]   snoop_client;

  logic [3:0]        etpu_start;
  logic [3:0]        etpu_sel;

  assign etpu_start = {ext_out[3][2], ext_out[3][0], ext_out[0][2], ext_out[0][0]};
  assign etpu_sel = {ext_out[3][3], ext_out[3][1], ext_out[0][3], ext_out[0][1]};

  pe_cpu32 #(
      .HAS_LO(HAS_LO),
      .HAS_HI(HAS_HI)
  ) cpu (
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
      .flag_z_lo_out
  );

  pe_cache_hier #(
      .L1_LINES(L1_LINES),
      .L2_LINES(L2_LINES),
      .L3_LINES(L3_LINES)
  ) cache (
      .clk,
      .rst_n,
      .req_valid (mem_req_valid),
      .req_write (mem_req_write),
      .req_addr  (mem_req_addr),
      .req_wdata (mem_req_wdata),
      .req_ready (mem_req_ready),
      .rsp_valid (mem_rsp_valid),
      .rsp_data  (mem_rsp_data),
      .br_req_valid,
      .br_req_write,
      .br_req_addr,
      .br_req_wdata,
      .br_req_ready,
      .br_rsp_valid,
      .br_rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client
  );

  br_etpu_grid #(
      .N_EXT(N_EXT),
      .N_LUT(N_LUT),
      .N_OUT(N_OUT),
      .CPU_CACHE_LINES(CPU_CACHE_LINES),
      .ACC_W(ACC_W)
  ) fabric (
      .clk,
      .rst_n,
      .ext_in,
      .ext_out,
      .cfg_shift,
      .cfg_in,
      .cfg_update,
      .req_valid  (br_req_valid),
      .req_write  (br_req_write),
      .req_addr   (br_req_addr),
      .req_wdata  (br_req_wdata),
      .req_ready  (br_req_ready),
      .rsp_valid  (br_rsp_valid),
      .rsp_data   (br_rsp_data),
      .snoop_valid,
      .snoop_addr,
      .snoop_client,
      .etpu_start,
      .etpu_sel,
      .etpu_base_addr   ({4{ETPU_BASE_ADDR}}),
      .etpu_stream_addr ({4{ETPU_STREAM_ADDR}}),
      .etpu_stream_count({4{ETPU_STREAM_COUNT}}),
      .etpu_result_addr ({4{ETPU_RESULT_ADDR}}),
      .etpu_busy,
      .etpu_done
  );
endmodule
