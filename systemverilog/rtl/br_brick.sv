// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One Matriochki brick: a 32-bit CPU, one shared data SRAM, one eFPGA and one eTPU.
// The fourth SRAM-arbiter slot is tied off; active clients are CPU (0), eTPU (1), and eFPGA (2).
// The four-lane ext/config/status ports are retained for the current Tiny Tapeout loader interface.
// Only lane 0 is connected to hardware; lanes 1..3 are tied off, not additional brick blocks.
module br_brick #(
    parameter int N_EXT = 8,
    parameter int N_LUT = 4,
    parameter int N_OUT = 8,
    parameter int ACC_W = 32,
    parameter bit HAS_LO = 1'b0,
    parameter bit HAS_HI = 1'b0,
    parameter logic [5:0] ETPU_BASE_ADDR = 6'd0,
    parameter logic [5:0] ETPU_STREAM_ADDR = 6'd2,
    parameter logic [5:0] ETPU_STREAM_COUNT = 6'd2,
    parameter logic [5:0] ETPU_RESULT_ADDR = 6'd4
) (
    input  logic                  clk,
    input  logic                  rst_n,

    input  logic [7:0]            pins_in,
    output logic [7:0]            pins_out,
    output logic [5:0]            pc,
    input  logic                  imem_we,
    input  logic [5:0]            imem_addr,
    input  logic [15:0]           imem_data,
    output logic                  trap,
    output logic [5:0]            trap_pc,
    output logic [15:0]           trap_word,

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

    input  logic [3:0][N_EXT-1:0] ext_in,
    output logic [3:0][N_OUT-1:0] ext_out,
    input  logic [3:0]            cfg_shift,
    input  logic [3:0]            cfg_in,
    input  logic [3:0]            cfg_update,
    output logic [3:0]            etpu_busy,
    output logic [3:0]            etpu_done
);
  logic        cpu_mem_req_valid;
  logic        cpu_mem_req_write;
  logic [6:0]  cpu_mem_req_addr;
  logic [31:0] cpu_mem_req_wdata;
  logic        cpu_mem_req_ready;
  logic        cpu_mem_rsp_valid;
  logic [31:0] cpu_mem_rsp_data;

  logic        cpu_sram_req_valid;
  logic        cpu_sram_req_write;
  logic [5:0]  cpu_sram_req_addr;
  logic [15:0] cpu_sram_req_wdata;
  logic        cpu_sram_req_ready;
  logic        cpu_sram_rsp_valid;
  logic [15:0] cpu_sram_rsp_data;

  logic        etpu_req_valid;
  logic        etpu_req_write;
  logic [5:0]  etpu_req_addr;
  logic [15:0] etpu_req_wdata;
  logic        etpu_req_ready;
  logic        etpu_rsp_valid;
  logic [15:0] etpu_rsp_data;

  logic        efpga_req_valid;
  logic        efpga_req_write;
  logic [5:0]  efpga_req_addr;
  logic [15:0] efpga_req_wdata;
  logic        efpga_req_ready;
  logic        efpga_rsp_valid;
  logic [15:0] efpga_rsp_data;

  logic [3:0]       req_valid;
  logic [3:0]       req_write;
  logic [3:0][5:0]  req_addr;
  logic [3:0][15:0] req_wdata;
  logic [3:0]       req_ready;
  logic [3:0]       rsp_valid;
  logic [15:0]      rsp_data;
  logic             snoop_valid;
  logic [5:0]       snoop_addr;
  logic [1:0]       snoop_client;
  logic             sram_ce;
  logic             sram_we;
  logic [5:0]       sram_addr;
  logic [15:0]      sram_wdata;
  logic [15:0]      sram_rdata;

  logic [N_OUT-1:0] efpga_ext_out;
  logic [2:0]       efpga_int_out;
  logic [1:0]       efpga_int_in;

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
      .mem_req_valid(cpu_mem_req_valid),
      .mem_req_write(cpu_mem_req_write),
      .mem_req_addr(cpu_mem_req_addr),
      .mem_req_wdata(cpu_mem_req_wdata),
      .mem_req_ready(cpu_mem_req_ready),
      .mem_rsp_valid(cpu_mem_rsp_valid),
      .mem_rsp_data(cpu_mem_rsp_data),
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

  br_cpu_sram_client cpu_memory (
      .clk,
      .rst_n,
      .cpu_req_valid(cpu_mem_req_valid),
      .cpu_req_write(cpu_mem_req_write),
      .cpu_req_addr(cpu_mem_req_addr),
      .cpu_req_wdata(cpu_mem_req_wdata),
      .cpu_req_ready(cpu_mem_req_ready),
      .cpu_rsp_valid(cpu_mem_rsp_valid),
      .cpu_rsp_data(cpu_mem_rsp_data),
      .sram_req_valid(cpu_sram_req_valid),
      .sram_req_write(cpu_sram_req_write),
      .sram_req_addr(cpu_sram_req_addr),
      .sram_req_wdata(cpu_sram_req_wdata),
      .sram_req_ready(cpu_sram_req_ready),
      .sram_rsp_valid(cpu_sram_rsp_valid),
      .sram_rsp_data(cpu_sram_rsp_data)
  );

  br_efpga #(
      .N_EXT(N_EXT),
      .N_LUT(N_LUT),
      .N_OUT(N_OUT)
  ) fabric (
      .clk,
      .rst_n,
      .ext_in(ext_in[0]),
      .ext_out(efpga_ext_out),
      .int_in(efpga_int_in),
      .int_out(efpga_int_out),
      .cfg_shift(cfg_shift[0]),
      .cfg_in(cfg_in[0]),
      .cfg_update(cfg_update[0])
  );

  br_efpga_client efpga_memory (
      .clk,
      .rst_n,
      .bit_in(efpga_int_out[0]),
      .shift(efpga_int_out[1]),
      .go(efpga_int_out[2]),
      .busy(efpga_int_in[0]),
      .rsp_bit(efpga_int_in[1]),
      .req_valid(efpga_req_valid),
      .req_write(efpga_req_write),
      .req_addr(efpga_req_addr),
      .req_wdata(efpga_req_wdata),
      .req_ready(efpga_req_ready),
      .rsp_valid(efpga_rsp_valid),
      .rsp_data(efpga_rsp_data)
  );

  etpu_single #(
      .ACC_W(ACC_W)
  ) accelerator (
      .clk,
      .rst_n,
      .start(efpga_ext_out[0]),
      .base_addr(ETPU_BASE_ADDR),
      .stream_addr(ETPU_STREAM_ADDR),
      .stream_count(ETPU_STREAM_COUNT),
      .result_addr(ETPU_RESULT_ADDR),
      .busy(etpu_busy[0]),
      .done(etpu_done[0]),
      .req_valid(etpu_req_valid),
      .req_write(etpu_req_write),
      .req_addr(etpu_req_addr),
      .req_wdata(etpu_req_wdata),
      .req_ready(etpu_req_ready),
      .rsp_valid(etpu_rsp_valid),
      .rsp_data(etpu_rsp_data)
  );

  always_comb begin
    req_valid = {1'b0, efpga_req_valid, etpu_req_valid, cpu_sram_req_valid};
    req_write = {1'b0, efpga_req_write, etpu_req_write, cpu_sram_req_write};
    req_addr = '0;
    req_addr[0] = cpu_sram_req_addr;
    req_addr[1] = etpu_req_addr;
    req_addr[2] = efpga_req_addr;
    req_wdata = '0;
    req_wdata[0] = cpu_sram_req_wdata;
    req_wdata[1] = etpu_req_wdata;
    req_wdata[2] = efpga_req_wdata;
  end

  assign cpu_sram_req_ready = req_ready[0];
  assign etpu_req_ready = req_ready[1];
  assign efpga_req_ready = req_ready[2];
  assign cpu_sram_rsp_valid = rsp_valid[0];
  assign etpu_rsp_valid = rsp_valid[1];
  assign efpga_rsp_valid = rsp_valid[2];
  assign cpu_sram_rsp_data = rsp_data;
  assign etpu_rsp_data = rsp_data;
  assign efpga_rsp_data = rsp_data;

  br_sram_arbiter sram_arbiter (
      .clk,
      .rst_n,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client,
      .sram_ce,
      .sram_we,
      .sram_addr,
      .sram_wdata,
      .sram_rdata
  );

  br_sram_macro data_sram (
      .clk,
      .ce(sram_ce),
      .we(sram_we),
      .addr(sram_addr),
      .wdata(sram_wdata),
      .rdata(sram_rdata)
  );

  always_comb begin
    ext_out = '0;
    ext_out[0] = efpga_ext_out;
    etpu_busy[3:1] = '0;
    etpu_done[3:1] = '0;
  end

  wire _unused = &{
    snoop_valid, snoop_addr, snoop_client, ext_in[3:1], cfg_shift[3:1], cfg_in[3:1],
    cfg_update[3:1], req_ready[3], rsp_valid[3], 1'b0
  };
endmodule
