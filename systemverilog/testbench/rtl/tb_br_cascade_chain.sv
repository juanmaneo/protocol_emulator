// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Public-port tests only: real bricks, arbiters, serial fabric client and PDK SRAM.
module tb_br_cascade_chain #(
    parameter int BRICKS = 2
);
  localparam int CFG_BITS = 176;
  logic clk;
  logic rst_n;
  logic [7:0] pins_in;
  logic feedback_out;
  wire [BRICKS-1:0][7:0] pins_out;
  wire [BRICKS-1:0][5:0] pc;
  logic imem_we;
  logic [5:0] imem_addr;
  logic [15:0] imem_data;
  wire [BRICKS-1:0] trap;
  // Flat views permit variable-rank stimulus with Icarus packed-array indexing.
  logic [BRICKS*32-1:0] ext_in;
  wire [BRICKS*32-1:0] ext_out;
  logic [BRICKS*4-1:0] cfg_shift;
  logic [BRICKS*4-1:0] cfg_in;
  logic [BRICKS*4-1:0] cfg_update;
  wire [BRICKS-1:0][3:0] etpu_busy;
  wire [BRICKS-1:0][3:0] etpu_done;
  wire brick_rst_n;
  wire cascade_advance;
  wire [BRICKS-1:0] cascade_ready;
  wire fault;
  wire fault_desync;
  wire [BRICKS-1:0] fault_trap;
  wire [BRICKS-1:0][5:0] fault_pc;
  wire [BRICKS-1:0][5:0] fault_trap_pc;
  wire [BRICKS-1:0][15:0] fault_trap_word;
  logic [15:0] program_words [0:63];

  always #5 clk = ~clk;

  br_cascade_chain #(.BRICKS(BRICKS)) dut (
      .clk, .rst_n, .pins_in(feedback_out ? {pins_in[7:1], pins_out[0][0]} : pins_in),
      .pins_out, .pc, .imem_we, .imem_addr, .imem_data,
      .trap, .ext_in, .ext_out, .cfg_shift, .cfg_in, .cfg_update,
      .etpu_busy, .etpu_done, .brick_rst_n, .fault, .fault_desync,
      .fault_trap, .fault_pc, .fault_trap_pc, .fault_trap_word,
      .cascade_advance, .cascade_ready
  );

  task automatic tick();
    @(posedge clk);
    #1;
  endtask

  task automatic check_reset();
    if (pc !== '0 || pins_out !== '0 || trap !== '0 || ext_out !== '0 ||
        etpu_busy !== '0 || etpu_done !== '0 || brick_rst_n !== 1'b0)
      $fatal(1, "FAIL: all real brick clients and CPUs must reset together");
  endtask

  task automatic reset();
    @(negedge clk);
    rst_n = 1'b0;
    pins_in = '0;
    feedback_out = 1'b0;
    ext_in = '0;
    cfg_shift = '0;
    cfg_in = '0;
    cfg_update = '0;
    tick();
    check_reset();
    if (fault !== 1'b0 || fault_desync !== 1'b0 || fault_trap !== '0 ||
        fault_pc !== '0 || fault_trap_pc !== '0 || fault_trap_word !== '0)
      $fatal(1, "FAIL: reset must also clear the external supervisor snapshot");
  endtask

  task automatic clear_program();
    for (int addr = 0; addr < 64; addr++) program_words[addr] = 16'hE000;
  endtask

  task automatic load();
    reset();
    for (int addr = 0; addr < 64; addr++) begin
      @(negedge clk);
      imem_we = 1'b1;
      imem_addr = 6'(addr);
      imem_data = program_words[addr];
    end
    @(negedge clk);
    imem_we = 1'b0;
    rst_n = 1'b1;
  endtask

  task automatic healthy();
    if (fault !== 1'b0 || trap !== '0 || brick_rst_n !== 1'b1)
      $fatal(1, "FAIL: aligned run unexpectedly stopped: fault=%b trap=%b pc=%h", fault, trap, pc);
    for (int rank = 1; rank < BRICKS; rank++) begin
      if (pc[rank] !== pc[0]) $fatal(1, "FAIL: healthy chain PCs differ");
    end
  endtask

  task automatic wait_pc(input logic [5:0] value);
    bit seen;
    seen = 1'b0;
    for (int cycle = 0; cycle < 200 && !seen; cycle++) begin
      tick();
      healthy();
      seen = pc[0] === value;
    end
    if (!seen) $fatal(1, "FAIL: program did not reach PC %0d; observed %h", value, pc);
  endtask

  task automatic memory_run();
    int stage;
    logic [7:0] previous;
    logic [7:0] expected;
    stage = 0;
    previous = '0;
    for (int cycle = 0; cycle < 180; cycle++) begin
      tick();
      healthy();
      if (pins_out[0] !== previous) begin
        if (stage >= 8) $fatal(1, "FAIL: extra output in balanced LD/ST sequence");
        expected = (stage == 7) ? 8'h5A : ((stage % 2 == 0) ? 8'hFF : 8'h00);
        if (pins_out[0] !== expected)
          $fatal(1, "FAIL: LD/ST byte output %0d: got %h expected %h", stage, pins_out[0], expected);
        for (int rank = 1; rank < BRICKS; rank++) begin
          if (pins_out[rank] !== ((stage == 7) ? 8'h00 : expected))
            $fatal(1, "FAIL: LD/ST byte output %0d mismatch at rank %0d", stage, rank);
        end
        previous = pins_out[0];
        stage++;
      end
    end
    if (stage != 8)
      $fatal(1, "FAIL: balanced LD/ST must expose all four loaded bytes and independent final data");
  endtask

  task automatic configure_client(input int rank);
    logic [CFG_BITS-1:0] config_word;
    logic [22:0] command_word;
    config_word = '0;
    config_word[132+:4] = 4'd4;  // ext_out[0] = ext_in[3], eTPU start
    config_word[136+:4] = 4'd13; // ext_out[1] = SRAM client's busy
    config_word[140+:4] = 4'd14; // ext_out[2] = SRAM client's response bit
    config_word[164+:4] = 4'd1;  // bit_in = ext_in[0]
    config_word[168+:4] = 4'd2;  // shift = ext_in[1]
    config_word[172+:4] = 4'd3;  // go = ext_in[2]
    for (int bit_index = CFG_BITS-1; bit_index >= 0; bit_index--) begin
      @(negedge clk);
      cfg_shift[rank*4] = 1'b1;
      cfg_in[rank*4] = config_word[bit_index];
    end
    @(negedge clk);
    cfg_shift[rank*4] = 1'b0;
    cfg_update[rank*4] = 1'b1;
    @(negedge clk);
    cfg_update[rank*4] = 1'b0;
    // Disjoint address: contention must be arbitration, not a software data race.
    command_word = {1'b1, 6'd60, 16'hBEEF};
    for (int bit_index = 22; bit_index >= 0; bit_index--) begin
      @(negedge clk);
      ext_in[rank*32+:2] = {1'b1, command_word[bit_index]};
    end
    @(negedge clk);
    ext_in[rank*32+:2] = '0;
    tick();
    healthy();
  endtask

  task automatic contention(input bit store);
    int unequal_ready;
    int busy_seen;
    for (int rank = 0; rank < BRICKS; rank++) begin
      unequal_ready = 0;
      busy_seen = 0;
      for (int phase = 0; phase < 12; phase++) begin
        clear_program();
        program_words[0] = 16'hC25A;
        program_words[1] = 16'hF904; // initialise both halves before contention
        program_words[2] = 16'hB800; // common WAIT while fabric is configured
        program_words[3] = store ? 16'hF904 : 16'hF104;
        program_words[4] = 16'hF104; // verify the stored value through a fresh load
        program_words[5] = 16'h9200;
        program_words[6] = 16'h8006;
        load();
        wait_pc(6'd4);
        configure_client(rank);
        @(negedge clk);
        pins_in[0] = 1'b1;
        repeat (phase) @(negedge clk);
        ext_in[rank*32+2] = 1'b1;
        for (int cycle = 0; cycle < 40; cycle++) begin
          tick();
          healthy();
          if (ext_out[rank*32+1] === 1'b1) busy_seen++;
          if (cascade_ready !== '0 && cascade_ready !== '1) begin
            unequal_ready++;
            if (cascade_advance !== 1'b0)
              $fatal(1, "FAIL: unequal memory readiness must hold all ranks");
          end
        end
        if (pins_out[0] !== 8'h5A)
          $fatal(1, "FAIL: contended memory access did not complete correctly");
        for (int upper = 1; upper < BRICKS; upper++) begin
          if (pins_out[upper] !== 8'h00)
            $fatal(1, "FAIL: contended upper-word load/store data mismatch");
        end
      end
      if (BRICKS > 1 && unequal_ready == 0)
        $fatal(1, "FAIL: phase sweep did not expose asymmetric %s contention at rank %0d",
               store ? "store" : "load", rank);
      if (busy_seen == 0)
        $fatal(1, "FAIL: real fabric SRAM client was never busy");
      $display("rank=%0d %s contention: %0d unequal-ready cycles, no divergence",
               rank, store ? "store" : "load", unequal_ready);
    end
  endtask

  task automatic accelerator_contention(input bit store);
    int unequal_ready;
    int busy_seen;
    int done_seen;
    for (int rank = 0; rank < BRICKS; rank++) begin
      unequal_ready = 0;
      for (int phase = 0; phase < 18; phase++) begin
        clear_program();
        program_words[0] = 16'hC202;
        program_words[1] = 16'hF900; // eTPU base = 2,0
        program_words[2] = 16'hC203;
        program_words[3] = 16'hF901; // eTPU stream = 3,0
        program_words[4] = 16'hC200;
        program_words[5] = 16'hF902; // result starts at zero on every rank
        program_words[6] = 16'hC25A;
        program_words[7] = 16'hF904; // disjoint CPU working word
        program_words[8] = 16'hB800;
        program_words[9] = store ? 16'hF904 : 16'hF104;
        program_words[10] = 16'hF104;
        program_words[11] = 16'h9200;
        program_words[12] = 16'hB900; // no padding: the preceding OUT must retire
        program_words[13] = 16'hF202;
        program_words[14] = 16'h9400;
        program_words[15] = 16'h800F;
        load();
        wait_pc(6'd10);
        configure_client(rank);
        @(negedge clk);
        pins_in[0] = 1'b1;
        repeat (phase) @(negedge clk);
        // Exercise all three real SRAM clients, but write disjoint addresses.
        ext_in[rank*32+2] = 1'b1;
        ext_in[rank*32+3] = 1'b1;
        busy_seen = 0;
        done_seen = 0;
        for (int cycle = 0; cycle < 90; cycle++) begin
          tick();
          healthy();
          if (etpu_busy[rank] != '0) busy_seen++;
          if (etpu_done[rank] != '0) done_seen++;
          if (cascade_ready !== '0 && cascade_ready !== '1) begin
            unequal_ready++;
            if (cascade_advance !== 1'b0)
              $fatal(1, "FAIL: eTPU contention must hold every CPU rank");
          end
        end
        if (busy_seen == 0 || done_seen != 1 || pins_out[0] !== 8'h5A)
          $fatal(1, "FAIL: accelerator contention rank=%0d phase=%0d busy=%0d done=%0d out=%h pc=%h",
                 rank, phase, busy_seen, done_seen, pins_out, pc);
        @(negedge clk);
        pins_in[1] = 1'b1;
        repeat (50) begin
          tick();
          healthy();
        end
        for (int checked_rank = 0; checked_rank < BRICKS; checked_rank++) begin
          if (pins_out[checked_rank] !== ((rank == 0 && checked_rank == 0) ? 8'd6 : 8'd0))
            $fatal(1, "FAIL: wrong committed accelerator result at rank %0d", checked_rank);
        end
      end
      if (BRICKS > 1 && unequal_ready == 0)
        $fatal(1, "FAIL: no asymmetric eTPU contention observed");
      $display("rank=%0d eTPU+eFPGA %s: %0d unequal-ready cycles, no divergence",
               rank, store ? "store" : "load", unequal_ready);
    end
  endtask

  task automatic output_handshake();
    int transitions;
    logic [7:0] previous;
    clear_program();
    program_words[0] = 16'hC201;
    program_words[1] = 16'h9200;
    program_words[2] = 16'hB800;
    program_words[3] = 16'hC45A;
    program_words[4] = 16'h9400;
    program_words[5] = 16'h8005;
    load();
    feedback_out = 1'b1;
    transitions = 0;
    previous = '0;
    repeat (80) begin
      tick();
      healthy();
      if (pins_out[0] !== previous) begin
        if (transitions > 1 || pins_out[0] !== ((transitions == 0) ? 8'd1 : 8'h5A))
          $fatal(1, "FAIL: wrong no-NOP output/WAIT handshake sequence");
        previous = pins_out[0];
        transitions++;
      end
    end
    if (transitions != 2 || pins_out[0] !== 8'h5A || pc[0] < 6'd5 || pc[0] > 6'd7)
      $fatal(1, "FAIL: real bricks deadlocked on output/WAIT feedback");

    // The first OUT must drain during a contended LD. The loaded OUT must
    // subsequently release WAIT-low, again without any padding instruction.
    for (int rank = 0; rank < BRICKS; rank++) begin
      for (int phase = 0; phase < 12; phase++) begin
        clear_program();
        program_words[0] = 16'hC240;
        program_words[1] = 16'hF904;
        program_words[2] = 16'hC201;
        program_words[3] = 16'hB900;
        program_words[4] = 16'h9200;
        program_words[5] = 16'hF104;
        program_words[6] = 16'h9200;
        program_words[7] = 16'hB000;
        program_words[8] = 16'hC45A;
        program_words[9] = 16'h9400;
        program_words[10] = 16'h800A;
        load();
        wait_pc(6'd5);
        configure_client(rank);
        @(negedge clk);
        feedback_out = 1'b1;
        pins_in[1] = 1'b1;
        repeat (phase) @(negedge clk);
        ext_in[rank*32+2] = 1'b1;
        repeat (100) begin
          tick();
          healthy();
        end
        if (pins_out[0] !== 8'h5A || pc[0] < 6'd10 || pc[0] > 6'd12)
          $fatal(1, "FAIL: contended load-dependent output/WAIT deadlock rank=%0d phase=%0d", rank, phase);
        for (int upper = 1; upper < BRICKS; upper++)
          if (pins_out[upper] !== 8'd0)
            $fatal(1, "FAIL: upper-rank load-dependent handshake data corrupted");
      end
    end
  endtask

  task automatic read_stored_word(output logic [BRICKS*32-1:0] words);
    clear_program();
    program_words[0] = 16'hF204;
    for (int byte_index = 0; byte_index < 4; byte_index++) begin
      program_words[1+10*byte_index] = 16'h9400;
      program_words[2+10*byte_index] = (byte_index % 2 == 0) ? 16'hB800 : 16'hB000;
      if (byte_index < 3)
        for (int shift_index = 0; shift_index < 8; shift_index++)
          program_words[3+10*byte_index+shift_index] = 16'h08D2;
    end
    load();
    words = '0;
    for (int byte_index = 0; byte_index < 4; byte_index++) begin
      wait_pc(6'(4+10*byte_index));
      repeat (2) tick(); // allow the older OUT to retire into the blocked WAIT
      healthy();
      for (int rank = 0; rank < BRICKS; rank++)
        words[rank*32+8*byte_index+:8] = pins_out[rank];
      @(negedge clk);
      pins_in[0] = (byte_index % 2 == 0);
    end
  endtask

  task automatic abort_halfword();
    logic [BRICKS*32-1:0] words;
    logic [31:0] replacement;
    int partial_seen [0:BRICKS-1];
    int old_seen;
    int full_seen;
    old_seen = 0;
    full_seen = 0;
    for (int rank = 0; rank < BRICKS; rank++) partial_seen[rank] = 0;
    for (int phase = 0; phase < 24; phase++) begin
      clear_program();
      program_words[0] = 16'hC401;
      program_words[1] = 16'h2682;
      program_words[2] = 16'hFA04; // establish all ones before each abort trial
      program_words[3] = 16'hB800;
      program_words[4] = 16'hC25A;
      program_words[5] = 16'hF904;
      program_words[6] = 16'hB900;
      load();
      wait_pc(6'd5);
      @(negedge clk);
      pins_in[0] = 1'b1;
      repeat (phase) tick();
      reset();
      // Only load the readback program after abort: do not rewrite the SRAM.
      read_stored_word(words);
      for (int rank = 0; rank < BRICKS; rank++) begin
        replacement = (rank == 0) ? 32'h0000005A : 32'h00000000;
        if (words[rank*32+:32] == 32'hFFFFFFFF) old_seen++;
        else if (words[rank*32+:32] == replacement) full_seen++;
        else if (words[rank*32+:32] == (32'hFFFF0000 | replacement)) partial_seen[rank]++;
        else $fatal(1, "FAIL: reset left an invalid halfword combination rank=%0d word=%h",
                    rank, words[rank*32+:32]);
      end
    end
    if (old_seen == 0 || full_seen == 0)
      $fatal(1, "FAIL: reset sweep did not cover both sides of store commitment");
    for (int rank = 0; rank < BRICKS; rank++)
      if (partial_seen[rank] == 0)
        $fatal(1, "FAIL: no committed-low/preserved-high halfword observed at rank %0d", rank);
  endtask

  initial begin
    clk = 1'b0;
    rst_n = 1'b0;
    pins_in = '0;
    feedback_out = 1'b0;
    imem_we = 1'b0;
    imem_addr = '0;
    imem_data = '0;
    ext_in = '0;
    cfg_shift = '0;
    cfg_in = '0;
    cfg_update = '0;

    clear_program();
    program_words[0] = 16'hC401;
    program_words[1] = 16'h2682; // all ones across the complete chain
    program_words[2] = 16'hFA04;
    program_words[3] = 16'hC400;
    program_words[4] = 16'hF204;
    program_words[5] = 16'h9400;
    // Read all four bytes, including the independently arbitrated high halfword.
    for (int byte_index = 0; byte_index < 3; byte_index++) begin
      program_words[6+10*byte_index] = 16'h9000; // zero separator: OUT r0
      for (int shift_index = 0; shift_index < 8; shift_index++)
        program_words[7+10*byte_index+shift_index] = 16'h08D2; // SHR r2
      program_words[15+10*byte_index] = 16'h9400;
    end
    program_words[36] = 16'hC25A;
    program_words[37] = 16'hF905;
    program_words[38] = 16'hC200;
    program_words[39] = 16'hF105;
    program_words[40] = 16'h9200;
    program_words[41] = 16'h8029;
    load();
    memory_run();

    // Sweep reset across request, grant, halfword and response phases of ST and LD.
    for (int phase = 0; phase < 48; phase++) begin
      load();
      repeat (phase) tick();
      reset();
      @(negedge clk);
      rst_n = 1'b1;
      memory_run();
    end

    clear_program();
    program_words[0] = 16'hC25A;
    program_words[1] = 16'h9200;
    program_words[2] = 16'hF080; // illegal MEM encoding, before following OUT
    program_words[3] = 16'hC2EE;
    program_words[4] = 16'h9200;
    load();
    repeat (20) tick();
    if (fault !== 1'b1 || fault_desync !== 1'b0 || fault_trap !== '1)
      $fatal(1, "FAIL: real CPU illegal instructions must stop the whole chain");
    for (int rank = 0; rank < BRICKS; rank++) begin
      if (fault_trap_pc[rank] !== 6'd2 || fault_trap_word[rank] !== 16'hF080)
        $fatal(1, "FAIL: supervisor lost real CPU trap instruction metadata");
    end
    check_reset();

    output_handshake();
    abort_halfword();
    contention(1'b0);
    contention(1'b1);
    accelerator_contention(1'b0);
    accelerator_contention(1'b1);
    reset();
    $display("PASS");
    $finish;
  end
endmodule
