// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Tiny Tapeout top level: one Matriochki brick (32-bit CPU, shared SRAM, one eFPGA and one eTPU)
// behind a byte-wide command loader. The protocol is in docs/info.md, and the pinout
// is in tiny_tapeout/info.yaml.
//
// Run mode (uio_in[0] low): ui_in is pins_in and, one clock later, the eFPGA's external input bus;
// uo_out is the output selected by out_sel (pins_out after reset). With the host disabled, uio_out[7:1] =
// {pc, trap}; host mode replaces pc[4:0] debug pins as described below.
//
// Load mode (uio_in[0] high): CPU/eFPGA/eTPU are held in reset, so ui_in is not read as pins_in,
// and ui_in carries a command stream. A header byte starts each command:
//   0x00         IMEM: 128 data bytes, one per clock, high byte then low byte of words 0 to 63.
//   0x10 | b     eFPGA chain lane b: 22 data bytes, each held for 8 clocks and sampled on the
//                first; bit 7 first, byte 0 first. Lane 0 is the only physical eFPGA; lanes 1-3
//                remain accepted by the loader for compatibility but have no hardware effect.
//   0x20 | s     out_sel = s, no data.
//   0x30 / 0x31 enable / disable the independent serial SRAM host port, no data.
//   other        no-op, one clock.
// The next byte after the last data byte is a new header. Dropping load aborts a loader command.
//
// Host mode (opt-in, retained across loads): uio[2] select, [3] step, [4] serial input;
// uio[5] done, [6] serial output, [7] pc[5]. This never borrows ui_in or uo_out, so QDF's
// output wires and request input remain independent. With select high, 23 step edges shift
// {write, physical_addr[5:0], data[15:0]} MSB first. Stop stepping until done, then read
// 16 response bits MSB first, sampling before each step edge. All inputs are synchronous to
// clk; step is a clock enable, not a separate clock. Deselect to finish/abort; a granted write cannot
// be undone. The host can preload while load holds the CPU reset, or access SRAM during run.
//
// eFPGA update. br_efpga's reset clears its active configuration, and the brick is in reset
// during load, so cfg_update cannot take effect then. A chain only shifts during load (the chain
// itself has no reset), and every fully shifted chain is marked valid; on the first clock after
// load falls, cfg_update is pulsed for each valid lane. The physical brick connects lane 0 only.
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
  // br_efpga with the br_brick defaults (N_EXT 8, N_LUT 4, N_OUT 8): see systemverilog/rtl/br_efpga.sv.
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

  typedef enum logic [1:0] {
    HOST_COMMAND,
    HOST_WAIT,
    HOST_RESPONSE
  } host_state_t;

  host_state_t host_state;
  logic        host_mode;
  logic        host_select;
  logic        host_shift;
  logic        host_go;
  logic        host_done;
  logic [4:0]  host_count;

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
      host_mode <= 1'b0;
    end else begin
      load_q <= load;
      if (load && !busy && ui_in[7:2] == 6'b0001_00) cfg_valid[ui_in[1:0]] <= 1'b0;
      if (load && busy && cmd_cfg && last) cfg_valid[cmd_b] <= 1'b1;
      if (load && !busy && ui_in[7:4] == 4'h2) out_sel <= ui_in[3:0];
      if (load && !busy && ui_in[7:1] == 7'b0011000) host_mode <= !ui_in[0];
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
  logic [3:0][7:0] brick_ext_in;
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

  assign host_select = host_mode && uio_in[2];
  assign host_shift = host_select && uio_in[3] && (host_state != HOST_WAIT);
  assign host_go = host_shift && (host_state == HOST_COMMAND) && (host_count == 5'd22);
  assign host_done = host_select && (host_state == HOST_RESPONSE);

  // The client captures the final command bit and go together. Its busy rises on that edge,
  // then falls only after the arbiter's registered SRAM response has been captured.
  always_ff @(posedge clk) begin
    if (!rst_n || !host_select) begin
      host_state <= HOST_COMMAND;
      host_count <= 5'd0;
    end else begin
      case (host_state)
        HOST_COMMAND: if (host_shift) begin
          if (host_count == 5'd22) host_state <= HOST_WAIT;
          else host_count <= host_count + 5'd1;
        end
        HOST_WAIT: if (!ext_out[1][0]) host_state <= HOST_RESPONSE;
        HOST_RESPONSE: ;
        default: host_state <= HOST_COMMAND;
      endcase
    end
  end

  // ui_in is registered before the eFPGA. Unregistered, its input delay plus the fabric's mux
  // levels plus the output delay of uo_out (or the route to the eTPU start capture) misses
  // 10.4 ns at the slow corner. The CPU keeps the direct pins_in, so its traces do not change.
  logic [7:0] ext_in_q;

  always_ff @(posedge clk) begin
    if (!rst_n) ext_in_q <= 8'd0;
    else ext_in_q <= ui_in;
  end

  // Lane 0 is the registered external input bus; lane 1 is an internal serial sideband,
  // not a second eFPGA. The independent reset keeps only the SRAM path alive during load.
  assign brick_ext_in = {16'd0, 4'd0, host_select, host_go, host_shift, uio_in[4], ext_in_q};

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  br_brick #(
      .SRAM_HOST(1'b1)
  ) brick (
      .clk,
      .rst_n        (rst_n && !load),
      .pins_in      (ui_in),
      .pins_out,
      .pc,
      .imem_we      (rst_n && load && busy && !cmd_cfg && cnt[0]),
      .imem_addr    (cnt[6:1]),
      .imem_data    ({high_byte, ui_in}),
      .trap,
      .trap_pc,
      .trap_word,
      .cascade_advance(1'b1),
      .cascade_ready(unused_cascade_ready_0),
      .cascade_trap_pending(unused_cascade_trap_pending_0),
      .cascade_trap_pc(unused_cascade_trap_pc_0),
      .cascade_trap_word(unused_cascade_trap_word_0),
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
      // The four-lane loader wiring is retained, but br_brick connects only lane 0 to its eFPGA.
      .ext_in       (brick_ext_in),
      .ext_out,
      .cfg_shift,
      .cfg_in       ({rst_n, {3{cfg_bit}}}),
      .cfg_update,
      .etpu_busy,
      .etpu_done
  );

  // Output views, index = out_sel: 0 pins_out, 1-4 ext_out[0-3] (only 1 is physical),
  // 5 {etpu_busy, etpu_done}
  // 6 trap_pc, 7 trap_word[15:8], 8 trap_word[7:0], 9-15 zero.
  logic [15:0][7:0] view;

  // Legacy views 2..4 stay zero, including the internal host response on lane 1.
  assign view = {{7{8'h00}}, trap_word[7:0], trap_word[15:8], {2'b00, trap_pc},
                 {etpu_busy, etpu_done}, 24'd0, ext_out[0], pins_out};
  assign uo_out = view[out_sel];

  assign uio_out = host_mode ? {pc[5], ext_out[1][1], host_done, 3'b000, trap, 1'b0}
                            : {pc, trap, 1'b0};
  assign uio_oe  = host_mode ? 8'b1110_0010 : 8'b1111_1110;

  wire _unused = &{ena, uio_in[7:5], uio_in[1], ext_out[3:2], ext_out[1][7:2], link_carry,
                   link_zero, link_shl_f, link_shl_q, link_shr_f, link_shr_q, link_flag_c,
                   link_flag_z, 1'b0};
endmodule
