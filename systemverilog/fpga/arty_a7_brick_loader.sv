// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Command loader for the Arty brick. It has the byte protocol of
// tiny_tapeout/src/tt_um_protocol_emulator.sv, with byte_valid and byte_data (from
// arty_a7_uart_rx) in place of one ui_in byte per clock. While load is high the brick is held in
// reset, and the stream holds commands. A header byte starts each command:
//   0x00         IMEM: 128 data bytes, high then low byte of words 0 to 63.
//   0x10 | b     eFPGA chain of bridge b: 22 data bytes, bit 7 of byte 0 first. Each byte is shifted
//                into the chain over 8 clocks, so the data bytes must be at least 8 clocks apart.
//   0x20 | s     out_sel = s, no data.
//   other        no-op.
// The next byte after the last data byte is a header. Dropping load aborts a command. Each chain's
// cfg_valid is set when its last bit is shifted, and cleared by its header. When load falls, the
// valid chains are pulsed on cfg_update, on the first clock the brick is out of reset.
module arty_a7_brick_loader (
    input  logic        clk,
    input  logic        rst_n,
    input  logic        load,
    input  logic        byte_valid,
    input  logic [7:0]  byte_data,
    output logic        imem_we,
    output logic [5:0]  imem_addr,
    output logic [15:0] imem_data,
    output logic [3:0]  cfg_shift,
    output logic        cfg_bit,
    output logic [3:0]  cfg_update,
    output logic [3:0]  out_sel,
    output logic        program_loaded
);
  localparam logic [7:0] IMEM_LAST = 8'd127;
  localparam logic [7:0] CFG_LAST = 8'd21;

  logic       load_q;
  logic       busy;
  logic       cmd_cfg;
  logic [1:0] cmd_b;
  logic [7:0] cnt;
  logic [7:0] high_byte;
  logic [7:0] sh;
  logic [2:0] sh_idx;
  logic       shifting;
  logic [3:0] cfg_valid;
  logic       last;
  logic       imem_header;
  logic       cfg_header;
  logic       out_header;

  assign last = cnt == (cmd_cfg ? CFG_LAST : IMEM_LAST);
  assign imem_header = byte_data == 8'h00;
  assign cfg_header = byte_data[7:2] == 6'b0001_00;
  assign out_header = byte_data[7:4] == 4'h2;

  assign imem_we = rst_n && load && byte_valid && busy && !cmd_cfg && cnt[0];
  assign imem_addr = cnt[6:1];
  assign imem_data = {high_byte, byte_data};
  assign cfg_shift = {4{load && shifting}} & (4'b0001 << cmd_b);
  assign cfg_bit = sh[7];
  assign cfg_update = cfg_valid & {4{load_q && !load}};

  always_ff @(posedge clk) begin
    if (!rst_n || !load) begin
      busy <= 1'b0;
      cnt <= '0;
      sh <= '0;
      shifting <= 1'b0;
    end else begin
      if (shifting) begin
        sh <= {sh[6:0], 1'b0};
        sh_idx <= sh_idx + 1'b1;
        if (sh_idx == 3'd7) shifting <= 1'b0;
      end

      if (byte_valid) begin
        if (!busy) begin
          busy <= imem_header || cfg_header;
          cmd_cfg <= byte_data[4];
          cmd_b <= byte_data[1:0];
          cnt <= '0;
        end else begin
          busy <= !last;
          cnt <= cnt + 1'b1;
          if (cmd_cfg) begin
            sh <= byte_data;
            sh_idx <= '0;
            shifting <= 1'b1;
          end else if (!cnt[0]) begin
            high_byte <= byte_data;
          end
        end
      end
    end
  end

  // A replacement header invalidates the old image before any word is overwritten. Only the
  // accepted final write makes it executable again. BTN0 preserves validity, not an aborted load.
  // The declaration initial value describes FPGA configuration state, not a runtime reset.
  /* verilator lint_off PROCASSINIT */
  logic loaded = 1'b0;
  /* verilator lint_on PROCASSINIT */
  assign program_loaded = loaded;

  always_ff @(posedge clk) begin
    if (rst_n && load && byte_valid) begin
      if (!busy && imem_header) loaded <= 1'b0;
      else if (imem_we && last) loaded <= 1'b1;
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      load_q <= 1'b0;
      cfg_valid <= '0;
      out_sel <= '0;
    end else begin
      load_q <= load;
      if (load && byte_valid && !busy) begin
        if (cfg_header) cfg_valid[byte_data[1:0]] <= 1'b0;
        if (out_header) out_sel <= byte_data[3:0];
      end
      if (load && shifting && !busy && sh_idx == 3'd7) cfg_valid[cmd_b] <= 1'b1;
    end
  end
endmodule
