// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Tiny Tapeout top level: one Matriochki brick (br_brick: the 32-bit CPU, its cache hierarchy, four
// bridges with their eFPGAs and four eTPUs) behind a byte-wide command loader. The protocol is in
// tiny_tapeout/docs/info.md, and the pinout is in tiny_tapeout/info.yaml.
//
// Run mode (uio_in[0] low): ui_in is pins_in and also ext_in of all four eFPGAs, uo_out is the
// output selected by out_sel (pins_out after reset), uio_out[7:1] = {pc, trap}.
//
// Load mode (uio_in[0] high): the whole brick is held in reset, so ui_in is never read as pins_in,
// and ui_in carries a command stream. A header byte starts each command:
//   0x00         IMEM: 128 data bytes, one per clock, high byte then low byte of words 0 to 63.
//   0x10 | b     eFPGA chain of bridge b: 22 data bytes, each held for 8 clocks and sampled on the
//                first; bit 7 first, byte 0 first, so the first bit sent ends at chain bit 175.
//   0x20 | s     out_sel = s, no data.
//   other        no-op, one clock.
// The next byte after the last data byte is a new header. Dropping load aborts a command.
//
// eFPGA update. br_efpga's reset clears its active configuration, and the brick is in reset
// during load, so cfg_update cannot take effect then. A chain only shifts during load (the chain
// itself has no reset), and every fully shifted chain is marked valid; on the first clock after
// load falls, cfg_update is pulsed for every valid chain. A configuration therefore survives later
// loads (it is re-applied each time load falls) until rst_n or a new header for that bridge.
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
  // br_efpga with the br_brick defaults (N_EXT 8, N_LUT 4, N_OUT 8): see rtl/br_efpga.sv.
  localparam int CFG_BITS = 176;
  localparam logic [7:0] IMEM_LAST = 8'd127;
  localparam logic [7:0] CFG_LAST = 8'(CFG_BITS - 1);

  logic       load;
  logic       load_q;
  logic       busy;       // a data-carrying command is in progress; the next byte is not a header
  logic       cmd_cfg;    // 1 = eFPGA chain, 0 = IMEM
  logic [1:0] cmd_b;      // bridge of the eFPGA chain
  logic [7:0] cnt;        // IMEM: byte index (word = cnt[6:1]); eFPGA: bit index
  logic [7:0] high_byte;
  logic [6:0] cfg_sreg;   // bits 6:0 of the current eFPGA byte, bit 6 next
  logic [3:0] cfg_valid;
  logic [3:0] out_sel;
  logic       last;
  logic       cfg_bit;

  assign load = uio_in[0];
  assign last = cnt == (cmd_cfg ? CFG_LAST : IMEM_LAST);
  // Bit 7 of each eFPGA byte goes straight from ui_in on its first clock; bits 6:0 follow from
  // cfg_sreg on the next seven.
  assign cfg_bit = (cnt[2:0] == 3'd0) ? ui_in[7] : cfg_sreg[6];

  always_ff @(posedge clk) begin
    if (!rst_n || !load) begin
      busy <= 1'b0;
      cnt  <= 8'd0;
    end else if (!busy) begin
      busy    <= (ui_in == 8'h00) || (ui_in[7:2] == 6'b0001_00);
      cmd_cfg <= ui_in[4];
      cmd_b   <= ui_in[1:0];
      cnt     <= 8'd0;
    end else begin
      busy <= !last;
      cnt  <= cnt + 8'd1;
      if (!cmd_cfg && !cnt[0]) high_byte <= ui_in;
      if (cmd_cfg) cfg_sreg <= (cnt[2:0] == 3'd0) ? ui_in[6:0] : {cfg_sreg[5:0], 1'b0};
    end
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      load_q    <= 1'b0;
      cfg_valid <= 4'd0;
      out_sel   <= 4'd0;
    end else begin
      load_q <= load;
      if (load && !busy && ui_in[7:2] == 6'b0001_00) cfg_valid[ui_in[1:0]] <= 1'b0;
      if (load && busy && cmd_cfg && last) cfg_valid[cmd_b] <= 1'b1;
      if (load && !busy && ui_in[7:4] == 4'h2) out_sel <= ui_in[3:0];
    end
  end

  logic [3:0] cfg_shift;
  logic [3:0] cfg_update;

  assign cfg_shift = {4{load && busy && cmd_cfg}} & (4'b0001 << cmd_b);
  assign cfg_update = cfg_valid & {4{load_q && !load}};

  logic [7:0]      pins_out;
  logic [5:0]      pc;
  logic            trap;
  logic [5:0]      trap_pc;
  logic [15:0]     trap_word;
  logic [3:0][7:0] ext_out;
  logic [3:0]      etpu_busy;
  logic [3:0]      etpu_done;
  logic            link_carry;
  logic            link_zero;
  logic            link_shl_f;
  logic            link_shl_q;
  logic            link_shr_f;
  logic            link_shr_q;
  logic            link_flag_c;
  logic            link_flag_z;

  br_brick brick (
      .clk,
      .rst_n        (rst_n && !load),
      .pins_in      (ui_in),
      .pins_out,
      .pc,
      .imem_we      (load && busy && !cmd_cfg && cnt[0]),
      .imem_addr    (cnt[6:1]),
      .imem_data    ({high_byte, ui_in}),
      .trap,
      .trap_pc,
      .trap_word,
      // One brick: the link inputs take their single-CPU values, and the outputs are unused.
      .carry_lo_in  (1'b0),
      .carry_hi_out (link_carry),
      .zero_lo_in   (1'b1),
      .zero_hi_out  (link_zero),
      .shl_lo_in_f  (1'b0),
      .shl_lo_in_q  (1'b0),
      .shl_hi_out_f (link_shl_f),
      .shl_hi_out_q (link_shl_q),
      .shr_hi_in_f  (1'b0),
      .shr_hi_in_q  (1'b0),
      .shr_lo_out_f (link_shr_f),
      .shr_lo_out_q (link_shr_q),
      .flag_c_hi_in (1'b0),
      .flag_z_hi_in (1'b0),
      .flag_c_lo_out(link_flag_c),
      .flag_z_lo_out(link_flag_z),
      // Every eFPGA sees the pins; only the selected chain shifts, so cfg_in can be shared.
      .ext_in       ({4{ui_in}}),
      .ext_out,
      .cfg_shift,
      .cfg_in       ({4{cfg_bit}}),
      .cfg_update,
      .etpu_busy,
      .etpu_done
  );

  // Output views, index = out_sel: 0 pins_out, 1-4 ext_out[0-3], 5 {etpu_busy, etpu_done},
  // 6 trap_pc, 7 trap_word[15:8], 8 trap_word[7:0], 9-15 zero.
  logic [15:0][7:0] view;

  assign view = {{7{8'h00}}, trap_word[7:0], trap_word[15:8], {2'b00, trap_pc}, {etpu_busy, etpu_done}, ext_out,
                 pins_out};
  assign uo_out = view[out_sel];

  assign uio_out = {pc, trap, 1'b0};
  assign uio_oe  = 8'b1111_1110;

  wire _unused = &{ena, uio_in[7:1], link_carry, link_zero, link_shl_f, link_shl_q, link_shr_f,
                   link_shr_q, link_flag_c, link_flag_z, 1'b0};
endmodule
