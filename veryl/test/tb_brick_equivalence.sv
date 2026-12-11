// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
`timescale 1ns/1ps
// One deterministic, fixed-schedule bench, compiled separately against RTL and generated SV.
// No stimulus depends on DUT outputs. Checks use case equality, never an X-as-wildcard match.
module tb_brick_equivalence;
  localparam int CFG_BITS = 176;
  localparam int CYCLE_LIMIT = 2000;
  logic clk = 0;
  logic rst_n = 0;
  logic [7:0] pins_in = 0, pins_out;
  logic [5:0] pc, trap_pc;
  logic [15:0] trap_word;
  logic trap;
  logic imem_we = 0;
  logic [5:0] imem_addr = 0;
  logic [15:0] imem_data = 0;
  logic carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q;
  logic shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out;
  wire [7:0] links = {carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q,
                      shr_lo_out_f, shr_lo_out_q, flag_c_lo_out, flag_z_lo_out};
  // Flat stimulus permits variable bit selection on Icarus; the DUT port is packed 4x8.
  logic [31:0] ext_in = 0;
  logic [3:0][7:0] ext_out;
  logic [3:0] cfg_shift = 0, cfg_in = 0, cfg_update = 0;
  logic [3:0] etpu_busy, etpu_done;

  br_brick dut (
    .clk, .rst_n, .pins_in, .pins_out, .pc, .imem_we, .imem_addr, .imem_data,
    .trap, .trap_pc, .trap_word,
    .carry_lo_in(1'b0), .carry_hi_out, .zero_lo_in(1'b1), .zero_hi_out,
    .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0), .shl_hi_out_f, .shl_hi_out_q,
    .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0), .shr_lo_out_f, .shr_lo_out_q,
    .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0), .flag_c_lo_out, .flag_z_lo_out,
    .ext_in, .ext_out, .cfg_shift, .cfg_in, .cfg_update, .etpu_busy, .etpu_done
  );
  always #5 clk = ~clk;

  int scenario, tpu, port_b, bridge, control_bridge, control_bit;
  logic [6:0] base;
  logic [7:0] value_a, value_b, value_c, weight, activation, result;
  int cycle = 0, trace_fd, errors = 0;
  string trace_path;
  int nreq = 0, l1_hits = 0, l2_hits = 0, l3_hits = 0;
  int cpu_reads = 0, cpu_writes = 0, foreign_writes = 0;
  int done_count [4];
  int busy_count [4];
  int bridge_requests [4];
  int npins = 0;
  logic [7:0] pins_seen = 0;
  logic [7:0] pin_values [16];
  int pin_requests [16];
  int read_index = 0;
  logic pending_write = 0;

  task automatic check(input bit ok, input string message);
    if (!ok) begin
      $display("FAIL: case %0d cycle %0d: %s", scenario, cycle, message);
      errors++;
    end
  endtask

  // Monitors sample the pre-edge handshakes that the design actually accepts.
  always @(posedge clk) begin
    if (rst_n) begin
      if (dut.mem_req_valid && dut.mem_req_ready) begin
        pending_write = dut.mem_req_write;
        if (dut.mem_req_write) cpu_writes++;
        else cpu_reads++;
      end
      if (dut.mem_rsp_valid && !pending_write) begin
        case (read_index)
          0, 2, 3, 5: check(dut.mem_rsp_data === {24'd0, value_a}, "CPU load A data");
          1: check(dut.mem_rsp_data === {24'd0, value_b}, "CPU load B data");
          4: check(dut.mem_rsp_data === {24'd0, value_c}, "CPU load C data");
          6: check(dut.mem_rsp_data === 32'h31, "cached result sentinel before eTPU");
          7, 8: check(dut.mem_rsp_data === {24'd0, result}, "CPU load of eTPU result/coherence");
          default: check(0, "unexpected CPU read response");
        endcase
        read_index++;
      end
      for (int b = 0; b < 4; b++) begin
        if (dut.br_req_valid[b] && dut.br_req_ready[b]) begin
          nreq++;
          bridge_requests[b]++;
        end
        if (etpu_done[b]) done_count[b]++;
        if (etpu_busy[b]) busy_count[b]++;
        if (dut.snoop_valid[b] && dut.snoop_client[b] != 0) foreign_writes++;
      end
      if (dut.cache.g_l1[0].u_l1.req_fire && dut.cache.g_l1[0].u_l1.req_hit &&
          !dut.cache.g_l1[0].u_l1.req_write) l1_hits++;
      if (dut.cache.g_l2[0].u_l2.req_fire && dut.cache.g_l2[0].u_l2.req_hit &&
          !dut.cache.g_l2[0].u_l2.req_write) l2_hits++;
      if (dut.cache.u_l3.req_fire && dut.cache.u_l3.req_hit &&
          !dut.cache.u_l3.req_write) l3_hits++;
      if (pins_out !== pins_seen) begin
        check(npins < 16, "too many CPU output changes");
        if (npins < 16) begin
          pin_values[npins] = pins_out;
          pin_requests[npins] = nreq;
        end
        npins++;
        pins_seen = pins_out;
      end
    end
  end

  // Trace after NBA/combinational settling; stimulus is changed at edge +2 or later.
  // Binary preserves every individual X/Z, including inactive internal buses. Nothing is masked.
  always @(posedge clk) begin
    #1;
    cycle++;
    if (cycle > CYCLE_LIMIT) $fatal(1, "cycle watchdog");
    $fdisplay(trace_fd, "%0d %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b",
      cycle, rst_n, pins_in, imem_we, imem_addr, imem_data, ext_in,
      cfg_shift, cfg_in, cfg_update,
      pins_out, pc, trap, trap_pc, trap_word, links, ext_out, etpu_busy, etpu_done,
      dut.mem_req_valid, dut.mem_req_ready, dut.mem_req_write, dut.mem_req_addr,
      dut.mem_req_wdata, dut.mem_rsp_valid, dut.mem_rsp_data,
      dut.br_req_valid, dut.br_req_ready, dut.br_req_write, dut.br_req_addr,
      dut.br_req_wdata, dut.br_rsp_valid, dut.br_rsp_data,
      dut.snoop_valid, dut.snoop_addr, dut.snoop_client, dut.etpu_start, dut.etpu_sel);
    check((^{pins_out, pc, trap, trap_pc, trap_word, ext_out, etpu_busy, etpu_done}) !== 1'bx,
          "unknown reset-defined public output");
    // Link combinational outputs can depend on unwritten instruction memory during loading.
    // Once the pipeline has been filled from our complete program, they too must be known.
    if (cycle > 75) check((^links) !== 1'bx, "unknown link output after program/pipeline initialization");
  end

  task automatic tick;
    @(posedge clk);
    #2;
  endtask

  function automatic logic [15:0] prog_word(input int i);
    case (i)
      0: prog_word = 16'hC200 | {8'd0, value_a}; // ldi r1, A
      1: prog_word = 16'hF923;                  // st r1, 23
      2: prog_word = 16'hC400 | {8'd0, value_b};
      3: prog_word = 16'hFA45;                  // st r2, 45
      4: prog_word = 16'hF323;                  // ld r3, 23 (miss)
      5: prog_word = 16'h9600;                  // out r3
      6: prog_word = 16'hF445;                  // ld r4, 45 (miss)
      7: prog_word = 16'h9800;
      8: prog_word = 16'hF523;                  // ld r5, 23 (L3 hit)
      9: prog_word = 16'h9A00;
      10: prog_word = 16'hF523;                 // ld r5, 23 (L1 hit)
      11: prog_word = 16'hC200 | {8'd0, value_c};
      12: prog_word = 16'hF966;                 // st r1, 66
      13: prog_word = 16'hF366;                 // ld r3, 66 (miss)
      14: prog_word = 16'h9600;
      15: prog_word = 16'hF423;                 // ld r4, 23 (L2 hit)
      16: prog_word = 16'h9800;
      17: prog_word = 16'hC200 | {8'd0, weight};
      18: prog_word = 16'hF900 | {9'd0, base};
      19: prog_word = 16'hC400 | {8'd0, activation};
      20: prog_word = 16'hFA00 | {9'd0, (base + 7'd1)};
      21: prog_word = 16'hC631;
      22: prog_word = 16'hFB00 | {9'd0, (base + 7'd2)}; // stale result sentinel
      23: prog_word = 16'hF400 | {9'd0, (base + 7'd2)}; // populate all caches
      24: prog_word = 16'h9800;
      25: prog_word = 16'hCC77;
      26: prog_word = 16'h9C00;                 // marker: all setup stores complete
      27: prog_word = 16'hB800;                 // wait high pin 0
      28: prog_word = 16'hF700 | {9'd0, (base + 7'd2)};
      29: prog_word = 16'h9E00;
      30: prog_word = 16'hB900;                 // wait high pin 1
      31: prog_word = 16'hF700 | {9'd0, (base + 7'd2)};
      32: prog_word = 16'h9E00;
      33: prog_word = 16'hF080;                 // illegal LD reserved bit -> trap
      default: prog_word = 16'hE000;
    endcase
  endfunction

  // Direct routes on low bits control the eTPUs. High bits exercise both kinds of LUT output.
  function automatic logic [7:0] fabric_expected(input logic [7:0] x, input bit registered_in);
    fabric_expected = {x[4], x[7], !registered_in, (x[4] ^ x[5]), x[3:0]};
  endfunction

  task automatic check_fabric;
    for (int b = 0; b < 4; b++)
      check(ext_out[b] === fabric_expected(ext_in[8*b +: 8], ext_in[8*b + 6]),
            $sformatf("bridge %0d eFPGA routing/LUT output %h", b, ext_out[b]));
  endtask

  initial begin : main
    logic [CFG_BITS-1:0] config_word;
    logic [3:0] high_bits;
    logic [3:0] previous_reg;
    int product;
    check($value$plusargs("CASE=%d", scenario), "missing +CASE");
    check($value$plusargs("TRACE=%s", trace_path), "missing +TRACE");
    check(scenario >= 0 && scenario < 8, "CASE must be 0..7");
    trace_fd = $fopen(trace_path, "w");
    check(trace_fd != 0, "cannot open trace");
    tpu = scenario / 2;
    port_b = scenario % 2;
    bridge = port_b ? ((tpu % 2 == 0) ? 1 : 2) : ((tpu < 2) ? 0 : 3);
    control_bridge = (tpu < 2) ? 0 : 3;
    control_bit = (tpu % 2) * 2;
    base = 7'(bridge * 32);
    value_a = 8'h5A + 8'(scenario);
    value_b = 8'hC3 - 8'(scenario);
    value_c = 8'h96 + 8'(scenario);
    // Positive, negative, mixed-sign and ReLU-zero results; all fit the CPU output byte.
    case (scenario % 4)
      0: begin weight = 2; activation = 3; end
      1: begin weight = 8'hFE; activation = 3; end
      2: begin weight = 8'hFD; activation = 8'hFC; end
      3: begin weight = 7; activation = 5; end
    endcase
    product = int'($signed(weight)) * int'($signed(activation));
    result = product < 0 ? 8'd0 : 8'(product);
    for (int b = 0; b < 4; b++) begin
      done_count[b] = 0;
      busy_count[b] = 0;
      bridge_requests[b] = 0;
    end

    repeat (2) tick();
    for (int i = 0; i < 64; i++) begin
      imem_we = 1;
      imem_addr = 6'(i);
      imem_data = prog_word(i);
      tick();
    end
    imem_we = 0;
    rst_n = 1;
    check(ext_out === 32'd0, "fabric before configuration");
    config_word = '0;
    config_word[0 +: 16] = 16'h6666; // LUT0 XOR of external bits 4 and 5, combinational
    config_word[16 +: 4] = 4'd5;
    config_word[20 +: 4] = 4'd6;
    config_word[33 +: 16] = 16'h5555; // LUT1 inverted external bit 6, registered
    config_word[49 +: 4] = 4'd7;
    config_word[65] = 1;
    for (int j = 0; j < 4; j++) config_word[132 + 4*j +: 4] = 4'(j + 1);
    config_word[148 +: 4] = 4'd9;
    config_word[152 +: 4] = 4'd10;
    config_word[156 +: 4] = 4'd8;
    config_word[160 +: 4] = 4'd5;
    cfg_shift = '1;
    for (int i = CFG_BITS - 1; i >= 0; i--) begin
      cfg_in = {4{config_word[i]}};
      tick();
      check(ext_out === 32'd0, "scan shift changed active configuration before update");
    end
    cfg_shift = 0;
    cfg_update = '1;
    tick();
    cfg_update = 0;
    tick();
    check_fabric();
    for (int i = 0; i < 16; i++) begin
      for (int b = 0; b < 4; b++) begin
        previous_reg[b] = ext_in[8*b + 6];
        high_bits = 4'(i ^ (b * 3));
        ext_in[8*b +: 8] = {high_bits, 4'd0};
      end
      #1;
      for (int b = 0; b < 4; b++)
        check(ext_out[b] === fabric_expected(ext_in[8*b +: 8], previous_reg[b]),
              "registered LUT changed without a clock or combinational LUT/route failed");
      tick();
      check_fabric();
    end
    repeat (500) tick();
    check(pins_out === 8'h77 && npins == 7 && !trap, "CPU setup/marker deadline");
    check(pin_values[0] === value_a && pin_values[1] === value_b && pin_values[2] === value_a &&
          pin_values[3] === value_c && pin_values[4] === value_a && pin_values[5] === 8'h31 &&
          pin_values[6] === 8'h77, "CPU LD/ST output sequence");
    check(pin_requests[1] > pin_requests[0], "missing bridge miss traffic");
    check(pin_requests[2] == pin_requests[1], "L3 hit reached a bridge");
    check(pin_requests[4] == pin_requests[3], "L2 hit reached a bridge");
    check(l1_hits == 1 && l2_hits == 1 && l3_hits == 1, "L1/L2/L3 hit coverage before eTPU");
    check(etpu_busy === 4'd0 && etpu_done === 4'd0, "eTPU started before stimulus");

    ext_in[8*control_bridge + control_bit + 1] = 1'(port_b);
    ext_in[8*control_bridge + control_bit] = 1;
    repeat (100) tick();
    check(done_count[tpu] == 1 && busy_count[tpu] > 0 && etpu_busy === 4'd0, "first eTPU job deadline");
    pins_in = 1;
    repeat (300) tick();
    check(pins_out === result && npins == 8 && pin_values[7] === result && !trap,
          "CPU did not read coherent eTPU result");
    check(pin_requests[7] > pin_requests[6], "eTPU snoop did not invalidate cached sentinel");
    check(done_count[tpu] == 1, "held-high start retriggered eTPU");

    ext_in[8*control_bridge + control_bit] = 0;
    repeat (4) tick();
    ext_in[8*control_bridge + control_bit] = 1;
    repeat (100) tick();
    check(done_count[tpu] == 2, "second rising start did not run another eTPU job");
    pins_in = 3;
    repeat (200) tick();
    check(trap === 1'b1 && trap_pc === 6'd33 && trap_word === 16'hF080, "CPU illegal-word trap");
    check(pins_out === result && npins == 8, "second result changed or trapped CPU did not hold output");
    check(cpu_reads == 9 && read_index == 9 && cpu_writes == 6, "CPU read/write response coverage");
    check(foreign_writes == 8, "two eTPU jobs must commit four foreign halfword writes each");
    for (int b = 0; b < 4; b++) begin
      check(done_count[b] == ((b == tpu) ? 2 : 0), "unexpected eTPU done count");
      check((b == tpu) || busy_count[b] == 0, "unselected eTPU became busy");
    end
    check_fabric();
    $display("COVER case=%0d tpu=%0d port=%0d bridge=%0d cycles=%0d reads=%0d stores=%0d bridge_reqs=%0d,%0d,%0d,%0d hits=%0d,%0d,%0d foreign_writes=%0d busy=%0d done=%0d pins=%0d result=%02h trap=%02h:%04h",
      scenario, tpu, port_b, bridge, cycle, cpu_reads, cpu_writes,
      bridge_requests[0], bridge_requests[1], bridge_requests[2], bridge_requests[3],
      l1_hits, l2_hits, l3_hits, foreign_writes, busy_count[tpu], done_count[tpu], npins,
      result, trap_pc, trap_word);
    $fclose(trace_fd);
    if (errors != 0) $fatal(1, "%0d checks failed", errors);
    $display("PASS");
    $finish;
  end
endmodule
