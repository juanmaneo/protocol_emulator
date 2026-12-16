// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Runs one listing on the 32-bit CPU memory port: pe_cpu32 on pe_cache_hier and four real br_bridge
// instances (eFPGA unconfigured and idle), simulated with the PDK behavioural macro model
// (-DFUNCTIONAL). Clients 1 to 3 of every bridge are idle.
//
// Usage: vvp -n tb_pe_mem_run.vvp +HEX=<file> [+CYCLES=<steps>] [+PINS=<hex>]
// The listing is read as protocol_emulator reads it: one hex word per line, `#` starts a comment,
// and an optional 0x prefix is accepted. The rest of instruction memory is NOP. CYCLES defaults to
// 200 and PINS to 00.
//
// The output is the events of `protocol_emulator --slices 8 --events` for the same listing, one per
// line, then PASS. A step is a cycle in which the CPU is not waiting for memory, and the run stops
// after CYCLES steps or at a trap. Rust completes a memory access in its one EX step, so the events
// and the step count match Rust, though the cache hierarchy stalls the CPU for several cycles per
// access. On a trap the Rust diagnostic is printed on stderr, as the Rust CLI prints it.
//
// Memory is not zeroed at power-up here, while the Rust model reads 0 from unwritten words. A load
// from a word that was never stored is a failure, so a listing must store before it loads.
//
// Inputs change 1 time unit after a rising edge, and the checks sample at that point. Failures
// print FAIL and no PASS line.
module tb_pe_mem_run;
  import pe_pkg::*;

  // iverilog's file descriptor for stderr.
  localparam int STDERR = 32'h8000_0002;
  localparam int DEFAULT_CYCLES = 200;
  // Cycles one memory access may stall the CPU before the run fails.
  localparam int STALL_LIMIT = 10000;

  logic        clk = 1'b0;
  logic        rst_n = 1'b0;
  logic [7:0]  pins_in = 8'h00;
  logic [7:0]  pins_out;
  logic [5:0]  pc;
  logic        imem_we = 1'b0;
  logic [5:0]  imem_addr = 6'd0;
  logic [15:0] imem_data = 16'h0000;
  logic        trap;
  logic [5:0]  trap_pc;
  logic [15:0] trap_word;

  logic        mem_req_valid;
  logic        mem_req_write;
  logic [6:0]  mem_req_addr;
  logic [31:0] mem_req_wdata;
  logic        mem_req_ready;
  logic        mem_rsp_valid;
  logic [31:0] mem_rsp_data;

  logic [3:0]       br_req_valid;
  logic [3:0]       br_req_write;
  logic [3:0][5:0]  br_req_addr;
  logic [3:0][15:0] br_req_wdata;
  logic [3:0][2:0]  bridge_ready;
  logic [3:0][3:0]  bridge_rsp_valid;
  logic [3:0]       br_req_ready;
  logic [3:0]       br_rsp_valid;
  logic [3:0][15:0] br_rsp_data;
  logic [3:0]       snoop_valid;
  logic [3:0][5:0]  snoop_addr;
  logic [3:0][1:0]  snoop_client;

  always #5 clk = ~clk;

  // Stand-alone CPU: no brick below or above, so the link takes its single-CPU values.
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f, shr_lo_out_q;
  logic flag_c_lo_out, flag_z_lo_out;
  wire  _unused_link = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f,
                         shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};

  wire unused_cascade_ready_0;
  wire unused_cascade_trap_pending_0;
  wire [5:0] unused_cascade_trap_pc_0;
  wire [15:0] unused_cascade_trap_word_0;
  pe_cpu32 cpu (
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
      .cascade_advance(1'b1),
      .cascade_ready(unused_cascade_ready_0),
      .cascade_trap_pending(unused_cascade_trap_pending_0),
      .cascade_trap_pc(unused_cascade_trap_pc_0),
      .cascade_trap_word(unused_cascade_trap_word_0),
      .mem_req_valid,
      .mem_req_write,
      .mem_req_addr,
      .mem_req_wdata,
      .mem_req_ready,
      .mem_rsp_valid,
      .mem_rsp_data,
      .carry_lo_in (1'b0),
      .carry_hi_out,
      .zero_lo_in  (1'b1),
      .zero_hi_out,
      .shl_lo_in_f (1'b0),
      .shl_lo_in_q (1'b0),
      .shl_hi_out_f,
      .shl_hi_out_q,
      .shr_hi_in_f (1'b0),
      .shr_hi_in_q (1'b0),
      .shr_lo_out_f,
      .shr_lo_out_q,
      .flag_c_hi_in(1'b0),
      .flag_z_hi_in(1'b0),
      .flag_c_lo_out,
      .flag_z_lo_out
  );

  pe_cache_hier cache (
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

  for (genvar b = 0; b < 4; b++) begin : g_br
    logic [7:0] ext_out;

    br_bridge u_bridge (
        .clk,
        .rst_n,
        .ext_in      (8'd0),
        .ext_out     (ext_out),
        .cfg_shift   (1'b0),
        .cfg_in      (1'b0),
        .cfg_update  (1'b0),
        .req_valid   ({2'b00, br_req_valid[b]}),
        .req_write   ({2'b00, br_req_write[b]}),
        .req_addr    ({6'd0, 6'd0, br_req_addr[b]}),
        .req_wdata   ({32'd0, br_req_wdata[b]}),
        .req_ready   (bridge_ready[b]),
        .rsp_valid   (bridge_rsp_valid[b]),
        .rsp_data    (br_rsp_data[b]),
        .snoop_valid (snoop_valid[b]),
        .snoop_addr  (snoop_addr[b]),
        .snoop_client(snoop_client[b])
    );

    assign br_req_ready[b] = bridge_ready[b][0];
    assign br_rsp_valid[b] = bridge_rsp_valid[b][0];
  end

  // One uppercase hex digit as an ASCII byte. iverilog's %X prints lower case, and the events must
  // match the Rust output byte for byte.
  function automatic logic [7:0] hex_digit(input logic [3:0] n);
    hex_digit = (n < 4'd10) ? (8'h30 + {4'b0, n}) : (8'h37 + {4'b0, n});
  endfunction

  // The low `digits` hex digits of v, most significant first.
  function automatic string hex(input logic [31:0] v, input int digits);
    hex = "";
    for (int i = digits - 1; i >= 0; i--) hex = $sformatf("%s%c", hex, hex_digit(v[4*i +: 4]));
  endfunction

  function automatic bit is_space(input logic [7:0] ch);
    is_space = (ch == 8'h20) || (ch == 8'h09) || (ch == 8'h0D);
  endfunction

  // The value of a hex digit, or 16 if ch is not one. Both cases are accepted, as in Rust.
  function automatic logic [4:0] hex_value(input logic [7:0] ch);
    if (ch >= 8'h30 && ch <= 8'h39) hex_value = 5'(ch - 8'h30);
    else if (ch >= 8'h41 && ch <= 8'h46) hex_value = 5'(ch - 8'h37);
    else if (ch >= 8'h61 && ch <= 8'h66) hex_value = 5'(ch - 8'h57);
    else hex_value = 5'd16;
  endfunction

  // Parses one listing line the way protocol_emulator's load_hex does. ok is 0 if the line is
  // malformed. has_word is set if the line holds a word, and word is that word.
  task automatic parse_line(input string text, output bit ok, output bit has_word,
                            output logic [15:0] word);
    int          first;
    int          last;
    int          digits;
    bit          prefixed;
    logic [15:0] v;
    logic [4:0]  nibble;
    ok       = 1'b1;
    has_word = 1'b0;
    word     = 16'h0000;
    v        = 16'h0000;
    digits   = 0;
    prefixed = 1'b0;
    last     = 0;
    while (last < text.len() && text[last] != 8'h23) last++;
    first = 0;
    while (first < last && is_space(text[first])) first++;
    while (last > first && is_space(text[last-1])) last--;
    if (last - first >= 2 && text[first] == 8'h30 && text[first+1] == 8'h78) begin
      first    += 2;
      prefixed  = 1'b1;
    end
    for (int i = first; i < last; i++) begin
      nibble = hex_value(text[i]);
      if (digits == 4 || nibble == 5'd16) begin
        ok = 1'b0;
        return;
      end
      v = {v[11:0], nibble[3:0]};
      digits++;
    end
    if (digits == 0) begin
      ok = !prefixed;
      return;
    end
    has_word = 1'b1;
    word     = v;
  endtask

  logic [15:0] prog [0:IMEM_WORDS-1];
  int          errors = 0;
  int          cycles = DEFAULT_CYCLES;
  // Steps the CPU has taken, which is what Rust counts, and consecutive cycles stalled on memory.
  int          steps = 0;
  int          mem_wait = 0;

  task automatic fail(input string msg);
    $fatal(1, "FAIL: %s", msg);
  endtask

  // Reads the listing at path into prog. Words after the listing stay NOP.
  task automatic load_program(input string path);
    int          fd;
    int          c;
    int          lineno = 0;
    int          n = 0;
    string       line;
    bit          ok;
    bit          has_word;
    logic [15:0] word;
    for (int i = 0; i < IMEM_WORDS; i++) prog[i] = NOP_WORD;
    fd = $fopen(path, "r");
    if (fd == 0) begin
      fail($sformatf("cannot read %s", path));
      return;
    end
    forever begin
      line = "";
      c    = $fgetc(fd);
      while (c != -1 && c != 10) begin
        line = $sformatf("%s%c", line, c[7:0]);
        c    = $fgetc(fd);
      end
      if (c == -1 && line.len() == 0) break;
      lineno++;
      parse_line(line, ok, has_word, word);
      if (!ok) fail($sformatf("%s:%0d: malformed word", path, lineno));
      else if (has_word) begin
        if (n < IMEM_WORDS) prog[n] = word;
        else fail("program longer than instruction memory");
        n++;
      end
      if (c == -1) break;
    end
    $fclose(fd);
  endtask

  // Set while the CPU waits for memory. Rust completes the access in one step, so the cycles of
  // the wait are not counted.
  wire mem_stall = cpu.u_core.mem_op && !cpu.u_core.mem_done;

  // Accepted request, recorded for the event line of its completion.
  logic [6:0]  acc_addr;
  logic [31:0] acc_wdata;

  // Event monitor, sampled just before each edge, as in protocol_emulator's write_events: the pin
  // write (OUT in MEM), the memory access that completes in EX, then the trap.
  always @(posedge clk) begin
    if (rst_n && !trap) begin
      if (cpu.u_core.exmem_out_v) $display("out %s", hex(32'(cpu.u_core.exmem_out), 2));
      if (mem_req_valid && mem_req_ready) begin
        acc_addr  <= mem_req_addr;
        acc_wdata <= mem_req_wdata;
      end
      if (cpu.u_core.mem_done) begin
        if (cpu.u_core.mem_st) $display("st %s %s", hex(32'(acc_addr), 2), hex(acc_wdata, 8));
        else begin
          if ($isunknown(mem_rsp_data))
            fail($sformatf("load from %s, a word that was never stored", hex(32'(acc_addr), 2)));
          else $display("ld %s %s", hex(32'(acc_addr), 2), hex(mem_rsp_data, 8));
        end
      end
      if (cpu.u_core.idex_v && cpu.u_core.illegal)
        $display("trap %s %s", hex(32'(cpu.u_core.idex_pc), 2), hex(32'(cpu.u_core.idex_word), 4));

      if (mem_stall) begin
        mem_wait++;
        if (mem_wait == STALL_LIMIT) fail("a memory access never completed");
      end else begin
        mem_wait = 0;
        steps++;
      end
    end
  end

  // Stall monitor. A stalled instruction must not change pc, pins_out or the registers. An
  // instruction that was in MEM when the stall began still completes: its OUT writes pins_out at
  // the first stalled edge, and its register write lands one cycle later. So a transition is
  // checked only once the stall has lasted three cycles. stall_hist holds the stall flag of the
  // three previous cycles, newest in bit 0.
  logic [2:0]                stall_hist = 3'b000;
  logic [5:0]                hold_pc;
  logic [7:0]                hold_pins;
  logic [NUM_REGS-1:0][31:0] hold_regs;

  always @(posedge clk) begin
    if (rst_n && !trap) begin
      if (&stall_hist && (pc !== hold_pc || pins_out !== hold_pins || cpu.u_core.regs !== hold_regs))
        fail("state changed while the CPU was stalled");
      stall_hist <= {stall_hist[1:0], cpu.u_core.stall};
      hold_pc    <= pc;
      hold_pins  <= pins_out;
      hold_regs  <= cpu.u_core.regs;
    end else begin
      stall_hist <= 3'b000;
    end
  end

  // Holds reset while the image is written into instruction memory, one word per cycle, then
  // releases reset.
  task automatic reset_and_load();
    rst_n = 1'b0;
    for (int i = 0; i < IMEM_WORDS; i++) begin
      @(posedge clk);
      #1;
      imem_we   = 1'b1;
      imem_addr = 6'(i);
      imem_data = prog[i];
    end
    @(posedge clk);
    #1;
    imem_we = 1'b0;
    rst_n   = 1'b1;
  endtask

  initial begin : main
    string      hex_path;
    logic [7:0] pins_arg;
    if (!$value$plusargs("HEX=%s", hex_path)) begin
      $fatal(1, "FAIL: usage: +HEX=<file> [+CYCLES=<steps>] [+PINS=<hex>]");
    end
    void'($value$plusargs("CYCLES=%d", cycles));
    pins_arg = 8'h00;
    void'($value$plusargs("PINS=%h", pins_arg));
    pins_in = pins_arg;
    load_program(hex_path);
    if (errors == 0) begin
      reset_and_load();
      while (!trap && steps < cycles && errors == 0) begin
        @(posedge clk);
        #1;
      end
    end
    if (trap)
      $fdisplay(STDERR, "protocol_emulator: illegal instruction 0x%s at pc 0x%s", hex(trap_word, 4),
                hex(trap_pc, 2));
    if (errors == 0) $display("PASS");
    else $fatal(1, "FAIL: %0d errors", errors);
    $finish(0);
  end
endmodule
