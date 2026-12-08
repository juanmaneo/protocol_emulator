// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Tiny Tapeout top level: the protocol emulator core with a program loader.
// The loading procedure is in tiny_tapeout/docs/info.md, and the pinout is in
// tiny_tapeout/info.yaml. The core is held in reset while load is high, so ui_in is never
// read as pins_in during a load.
module tt_um_protocol_emulator (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       ena,
    input  logic [7:0] ui_in,
    output logic [7:0] uo_out,
    input  logic [7:0] uio_in,
    output logic [7:0] uio_out,
    output logic [7:0] uio_oe
);
  logic       load;
  logic       phase;
  logic [5:0] load_addr;
  logic [7:0] high_byte;

  assign load = uio_in[0];

  always_ff @(posedge clk) begin
    if (!rst_n || !load) begin
      phase     <= 1'b0;
      load_addr <= 6'd0;
    end else begin
      phase <= ~phase;
      if (!phase) high_byte <= ui_in;
      else load_addr <= load_addr + 6'd1;
    end
  end

  logic [7:0]  pins_out;
  logic [5:0]  pc;
  logic        trap;
  logic [5:0]  trap_pc;
  logic [15:0] trap_word;
  logic        mem_req_valid;
  logic        mem_req_write;
  logic [6:0]  mem_req_addr;
  logic [31:0] mem_req_wdata;

  // No memory on this chip: LD and ST are illegal, and the memory port is tied off.
  protocol_emulator #(
      .MEM_EN(1'b0)
  ) core (
      .clk      (clk),
      .rst_n    (rst_n && !load),
      .pins_in  (ui_in),
      .pins_out (pins_out),
      .pc       (pc),
      .imem_we  (load && phase),
      .imem_addr(load_addr),
      .imem_data({high_byte, ui_in}),
      .trap     (trap),
      .trap_pc  (trap_pc),
      .trap_word(trap_word),
      .mem_req_valid,
      .mem_req_write,
      .mem_req_addr,
      .mem_req_wdata,
      .mem_req_ready (1'b0),
      .mem_rsp_valid (1'b0),
      .mem_rsp_data  (32'd0)
  );

  assign uo_out  = pins_out;
  assign uio_out = {pc, trap, 1'b0};
  assign uio_oe  = 8'b1111_1110;

  wire _unused = &{ena, uio_in[7:1], trap_pc, trap_word, mem_req_valid, mem_req_write,
                   mem_req_addr, mem_req_wdata, 1'b0};
endmodule
