// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Diagnostic stages only. Uses real CPU instructions, caches, bridges and SRAM.
// See README.md for the source list, mask overrides and behavioural SRAM selection.
module tb_br_stage #(
    parameter logic [3:0] BRIDGE_MASK = 4'h0,
    parameter logic [3:0] ETPU_MASK = 4'h0
);
  localparam bit FULL = BRIDGE_MASK == 4'hf && ETPU_MASK == 4'hf;
  localparam int LIMIT = 3000;
  localparam int CFG_BITS = 4 * 33 + 11 * 4;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [7:0] pins_in = '0;
  wire [7:0] pins_out;
  wire [5:0] pc, trap_pc;
  wire [15:0] trap_word;
  wire trap;
  logic imem_we = 1'b0;
  logic [5:0] imem_addr = '0;
  logic [15:0] imem_data = '0;
  wire [3:0][7:0] ext_in;
  wire [3:0][7:0] ext_out;
  logic [3:0] cfg_shift = '0, cfg_in = '0, cfg_update = '0;
  logic [3:0] etpu_start = '0, etpu_sel = '0;
  wire [3:0] etpu_busy, etpu_done;
  wire carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q;
  wire shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out;
  int w_accepts = 0, w_job_writes = 0, job_done = 0, job_busy = 0;
  int compared_cycles = 0;
  int result_writes [4];
  bit saw_compute = 1'b0;

  always #5 clk = ~clk;
  // The production brick will route these through configured eFPGA outputs.
  assign ext_in[0] = {4'b0, etpu_sel[1], etpu_start[1], etpu_sel[0], etpu_start[0]};
  assign ext_in[1] = 8'ha5;
  assign ext_in[2] = 8'h5a;
  assign ext_in[3] = {4'b0, etpu_sel[3], etpu_start[3], etpu_sel[2], etpu_start[2]};

  br_stage #(.BRIDGE_MASK(BRIDGE_MASK), .ETPU_MASK(ETPU_MASK)) dut (
      .clk, .rst_n, .pins_in, .pins_out, .pc,
      .imem_we, .imem_addr, .imem_data, .trap, .trap_pc, .trap_word,
      .carry_lo_in(1'b0), .carry_hi_out, .zero_lo_in(1'b1), .zero_hi_out,
      .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0), .shl_hi_out_f, .shl_hi_out_q,
      .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0), .shr_lo_out_f, .shr_lo_out_q,
      .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0), .flag_c_lo_out, .flag_z_lo_out,
      .ext_in, .ext_out, .cfg_shift, .cfg_in, .cfg_update,
      .etpu_start, .etpu_sel, .etpu_busy, .etpu_done
  );

  if (FULL) begin : g_reference
    wire [7:0] ref_pins;
    wire [5:0] ref_pc, ref_trap_pc;
    wire [15:0] ref_trap_word;
    wire ref_trap;
    wire [3:0][7:0] ref_ext;
    wire [3:0] ref_busy, ref_done;
    wire [7:0] ref_link;
    wire unused_cascade_ready_0;
    wire unused_cascade_trap_pending_0;
    wire [5:0] unused_cascade_trap_pc_0;
    wire [15:0] unused_cascade_trap_word_0;
    br_brick reference (
        .clk, .rst_n, .pins_in, .pins_out(ref_pins), .pc(ref_pc),
        .imem_we, .imem_addr, .imem_data,
        .trap(ref_trap), .trap_pc(ref_trap_pc), .trap_word(ref_trap_word),
        .cascade_advance(1'b1), .cascade_ready(unused_cascade_ready_0), .cascade_trap_pending(unused_cascade_trap_pending_0),
        .cascade_trap_pc(unused_cascade_trap_pc_0), .cascade_trap_word(unused_cascade_trap_word_0),
        .carry_lo_in(1'b0), .carry_hi_out(ref_link[0]),
        .zero_lo_in(1'b1), .zero_hi_out(ref_link[1]),
        .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0),
        .shl_hi_out_f(ref_link[2]), .shl_hi_out_q(ref_link[3]),
        .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0),
        .shr_lo_out_f(ref_link[4]), .shr_lo_out_q(ref_link[5]),
        .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0),
        .flag_c_lo_out(ref_link[6]), .flag_z_lo_out(ref_link[7]),
        .ext_in, .ext_out(ref_ext), .cfg_shift, .cfg_in, .cfg_update,
        .etpu_busy(ref_busy), .etpu_done(ref_done)
    );
    for (genvar b = 0; b < 4; b++) begin : g_check_sram
      wire ce = dut.fabric.g_bridge[b].g_present.bridge.sram_ce;
      wire we = dut.fabric.g_bridge[b].g_present.bridge.sram_we;
      wire [5:0] addr = dut.fabric.g_bridge[b].g_present.bridge.sram_addr;
      wire [15:0] data = dut.fabric.g_bridge[b].g_present.bridge.sram_wdata;
      always @(posedge clk) begin
        if (rst_n) begin
          if ({ce, we, addr, data} !==
              {reference.fabric.g_bridge[b].bridge.sram_ce,
               reference.fabric.g_bridge[b].bridge.sram_we,
               reference.fabric.g_bridge[b].bridge.sram_addr,
               reference.fabric.g_bridge[b].bridge.sram_wdata})
            $fatal(1, "SRAM interface mismatch on bridge %0d", b);
          if (ce && we && dut.snoop_client[b] != 0 &&
              (addr < 4 || addr > 7 || data !== ((addr == 4) ? 16'd6 : 16'd0)))
            $fatal(1, "incorrect eTPU result bridge=%0d addr=%0d data=%h", b, addr, data);
        end
      end
    end
    always @(posedge clk) begin
      if (rst_n) begin
        if ({pins_out, pc, trap, trap_pc, trap_word, ext_out, etpu_busy, etpu_done,
             flag_z_lo_out, flag_c_lo_out, shr_lo_out_q, shr_lo_out_f,
             shl_hi_out_q, shl_hi_out_f, zero_hi_out, carry_hi_out} !==
            {ref_pins, ref_pc, ref_trap, ref_trap_pc, ref_trap_word, ref_ext,
             ref_busy, ref_done, ref_link})
          $fatal(1, "full stage differs from production outputs at pc=%0d", pc);
        if ({dut.br_req_valid, dut.br_req_write, dut.br_req_addr, dut.br_req_wdata,
             dut.br_req_ready, dut.br_rsp_valid, dut.snoop_valid,
             dut.snoop_addr, dut.snoop_client} !==
            {reference.br_req_valid, reference.br_req_write, reference.br_req_addr,
             reference.br_req_wdata, reference.br_req_ready, reference.br_rsp_valid,
             reference.snoop_valid, reference.snoop_addr, reference.snoop_client})
          $fatal(1, "full stage differs from production fabric transactions");
        for (int b = 0; b < 4; b++) begin
          if (dut.br_rsp_valid[b] && dut.br_rsp_data[b] !== reference.br_rsp_data[b])
            $fatal(1, "full stage differs from production response data bridge %0d", b);
        end
        compared_cycles = compared_cycles + 1;
      end
    end
  end

  always @(posedge clk) begin
    if (rst_n) begin
      if (trap) $fatal(1, "unexpected CPU trap pc=%0d word=%h", trap_pc, trap_word);
      if (pins_out == 8'h02) saw_compute = 1'b1;
      if (dut.br_req_valid[2] && dut.br_req_ready[2]) w_accepts = w_accepts + 1;
      if (dut.snoop_valid[2] && dut.snoop_client[2] == 2'd1)
        w_job_writes = w_job_writes + 1;
      if (etpu_done[1]) job_done = job_done + 1;
      if (etpu_busy[1]) job_busy = job_busy + 1;
      for (int b = 0; b < 4; b++) begin
        if (dut.snoop_valid[b] && dut.snoop_client[b] != 0)
          result_writes[b] = result_writes[b] + 1;
        if (!BRIDGE_MASK[b] &&
            {dut.br_req_ready[b], dut.br_rsp_valid[b], dut.br_rsp_data[b], ext_out[b],
             dut.snoop_valid[b], dut.snoop_addr[b], dut.snoop_client[b]} !== '0)
          $fatal(1, "absent bridge %0d is not deterministically inactive", b);
        if (!ETPU_MASK[b] &&
            {etpu_busy[b], etpu_done[b], dut.fabric.pt_req_valid[b],
             dut.fabric.pt_req_write[b], dut.fabric.pt_req_addr[b],
             dut.fabric.pt_req_wdata[b]} !== '0)
          $fatal(1, "absent eTPU %0d is not deterministically inactive", b);
      end
    end
  end

  function automatic logic [15:0] prog_word(input int i);
    case (i)
      0: prog_word = 16'hB800; // wait high pin 0: configure eFPGA first
      1: prog_word = 16'hC202; // ldi r1, 2
      2: prog_word = 16'h9200; // out r1: also reached in CPU-only stage
      // Full stage initializes the other three SRAMs through the real CPU as well.
      3: prog_word = FULL ? 16'hF900 : 16'hE000; // N operand rows
      4: prog_word = FULL ? 16'hC403 : 16'hE000; // ldi r2, 3
      5: prog_word = FULL ? 16'hFA01 : 16'hE000; // N stream
      6: prog_word = FULL ? 16'hF920 : 16'hE000; // E operand rows
      7: prog_word = FULL ? 16'hFA21 : 16'hE000; // E stream
      8: prog_word = FULL ? 16'hF960 : 16'hE000; // S operand rows
      9: prog_word = FULL ? 16'hFA61 : 16'hE000; // S stream
      10: prog_word = 16'hF940; // st r1, 40: West word 0, SRAM words 0/1
      11: prog_word = 16'hC403; // ldi r2, 3
      12: prog_word = 16'hFA41; // st r2, 41: West word 1, SRAM words 2/3
      13: prog_word = 16'hF340; // ld r3, 40 through all cache levels
      14: prog_word = 16'h9600; // out r3
      15: prog_word = 16'hCC77; // ldi r6, 77
      16: prog_word = 16'h9C00; // out r6: memory setup complete
      17: prog_word = 16'hB900; // wait high pin 1: bench starts NW job
      18: prog_word = ETPU_MASK[1] ? 16'hF742 : 16'hF740;
      19: prog_word = 16'h9E00; // out r7: job result 6, or stored value 2
      20: prog_word = 16'h8014; // jmp 20
      default: prog_word = 16'hE000;
    endcase
  endfunction

  task automatic wait_pins(input logic [7:0] value);
    int n;
    n = 0;
    while (pins_out !== value && n < LIMIT) begin
      @(negedge clk);
      n++;
    end
    if (pins_out !== value) $fatal(1, "timeout waiting for pins %h, got %h pc=%0d", value, pins_out, pc);
  endtask

  task automatic configure_fabric;
    logic [CFG_BITS-1:0] image;
    image = '0;
    // ext_out[0..3] select ext_in[0..3]; internal adapter outputs remain zero.
    for (int p = 0; p < 4; p++) image[132+4*p+:4] = 4'(p+1);
    cfg_shift = '1;
    for (int i = CFG_BITS-1; i >= 0; i--) begin
      cfg_in = {4{image[i]}};
      @(negedge clk);
    end
    cfg_shift = '0;
    cfg_update = '1;
    @(negedge clk);
    cfg_update = '0;
    @(negedge clk);
    if (BRIDGE_MASK[2] && ext_out[2] !== 8'h0a)
      $fatal(1, "West eFPGA configuration/pins were not live");
  endtask

  initial begin : run
    int n, selected_bridge, writes_before;
    for (int b = 0; b < 4; b++) result_writes[b] = 0;
    if (!((BRIDGE_MASK == 0 && ETPU_MASK == 0) ||
          (BRIDGE_MASK == 4 && (ETPU_MASK == 0 || ETPU_MASK == 2)) || FULL))
      $fatal(1, "bench supports only the four documented staging masks");
    for (int i = 0; i < 64; i++) begin
      @(negedge clk);
      imem_we = 1'b1;
      imem_addr = 6'(i);
      imem_data = prog_word(i);
    end
    @(negedge clk);
    imem_we = 1'b0;
    rst_n = 1'b1;
    configure_fabric();
    // Assert all absent controls too: their status and requests must stay zero.
    etpu_start = ~ETPU_MASK;
    etpu_sel = ~ETPU_MASK;
    pins_in[0] = 1'b1;
    wait_pins(8'h02);
    if (!BRIDGE_MASK[2]) begin
      repeat (150) @(negedge clk);
      if (!saw_compute || dut.br_req_valid !== 4'h4 || dut.br_req_ready !== 0 ||
          dut.mem_rsp_valid !== 0 || pins_out !== 8'h02 || w_accepts != 0)
        $fatal(1, "CPU-only stage did not compute then stall on missing West memory");
      $display("PASS masks=%h/%h: CPU compute, real cache miss stalled; no fake memory", BRIDGE_MASK, ETPU_MASK);
    end else begin
      wait_pins(8'h77);
      if (w_accepts != 6) $fatal(1, "West expected 6 halfword accepts (2 stores+load), got %0d", w_accepts);
      if (ETPU_MASK[1]) begin
        etpu_sel[1] = 1'b1;
        etpu_start[1] = 1'b1;
        n = 0;
        while (job_done == 0 && n < LIMIT) begin
          @(negedge clk);
          n++;
        end
        if (job_done != 1 || job_busy == 0 || w_job_writes != 4)
          $fatal(1, "NW port-b job failed: done=%0d busy=%0d writes=%0d", job_done, job_busy, w_job_writes);
        // Holding start high must not retrigger.
        repeat (30) @(negedge clk);
        if (job_done != 1 || etpu_busy[1]) $fatal(1, "held start retriggered the job");
      end
      pins_in[1] = 1'b1;
      wait_pins(ETPU_MASK[1] ? 8'h06 : 8'h02);
      repeat (20) @(negedge clk);
      if (FULL) begin
        // Exercise every dual-port mapping, not just the staged NW/West connection.
        // Every bridge contains the same 2 x 3 job; all four result halves are checked above.
        for (int k = 0; k < 4; k++) begin
          for (int p = 0; p < 2; p++) begin
            selected_bridge = (p == 0) ? ((k < 2) ? 0 : 3) : ((k % 2 == 0) ? 1 : 2);
            writes_before = result_writes[selected_bridge];
            etpu_start = '0;
            @(negedge clk);
            etpu_sel[k] = 1'(p);
            etpu_start[k] = 1'b1;
            n = 0;
            @(negedge clk);
            while (!etpu_done[k] && n < LIMIT) begin
              @(negedge clk);
              n++;
            end
            if (!etpu_done[k]) $fatal(1, "full job timeout eTPU=%0d port=%0d", k, p);
            if (result_writes[selected_bridge] - writes_before != 4)
              $fatal(1, "eTPU=%0d port=%0d did not write four halves to bridge=%0d", k, p, selected_bridge);
            $display("PASS full eTPU=%0d port=%0d result=6/0/0/0", k, p);
          end
        end
        etpu_start = '0;
        repeat (10) @(negedge clk);
      end
      $display("PASS masks=%h/%h: West LD/ST, eFPGA pins, NW done=%0d port-b writes=%0d, production compare=%0d cycles",
               BRIDGE_MASK, ETPU_MASK, job_done, w_job_writes, compared_cycles);
      if (ETPU_MASK == 2) begin
        // Re-start on missing N/port a. It must remain blocked, not receive a fake grant.
        etpu_start[1] = 1'b0;
        @(negedge clk);
        etpu_sel[1] = 1'b0;
        etpu_start[1] = 1'b1;
        repeat (80) @(negedge clk);
        if (!etpu_busy[1] || job_done != 1 || dut.fabric.pt_req_valid[1][0] !== 1'b1 ||
            dut.fabric.pt_req_ready[1][0] !== 0 || dut.fabric.pt_rsp_valid[1][0] !== 0 ||
            dut.fabric.pt_rsp_data[1][0] !== 0)
          $fatal(1, "missing North port did not remain deterministically blocked");
        $display("PASS NW missing port-a backpressure: busy, no grant/response");
      end
    end
    $finish;
  end

  initial begin
    repeat (10000) @(negedge clk);
    $fatal(1, "global test timeout");
  end
endmodule
