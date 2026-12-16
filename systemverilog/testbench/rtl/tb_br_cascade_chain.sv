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
  wire fault;
  wire fault_desync;
  wire [BRICKS-1:0] fault_trap;
  wire [BRICKS-1:0][5:0] fault_pc;
  wire [BRICKS-1:0][5:0] fault_trap_pc;
  wire [BRICKS-1:0][15:0] fault_trap_word;
  logic [15:0] program_words [0:63];

  always #5 clk = ~clk;

  br_cascade_chain #(.BRICKS(BRICKS)) dut (
      .clk, .rst_n, .pins_in, .pins_out, .pc, .imem_we, .imem_addr, .imem_data,
      .trap, .ext_in, .ext_out, .cfg_shift, .cfg_in, .cfg_update,
      .etpu_busy, .etpu_done, .brick_rst_n, .fault, .fault_desync,
      .fault_trap, .fault_pc, .fault_trap_pc, .fault_trap_word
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
    config_word[136+:4] = 4'd13; // ext_out[1] = SRAM client's busy
    config_word[140+:4] = 4'd14; // ext_out[2] = SRAM client's response bit
    config_word[164+:4] = 4'd1;  // bit_in = ext_in[0]
    config_word[168+:4] = 4'd2;  // shift = ext_in[1]
    config_word[172+:4] = 4'd3;  // go = ext_in[2]; eTPU start remains zero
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
    int detected;
    int busy_seen;
    for (int rank = 0; rank < BRICKS; rank++) begin
      detected = 0;
      busy_seen = 0;
      for (int phase = 0; phase < 12; phase++) begin
        clear_program();
        program_words[0] = 16'hC25A;
        program_words[1] = 16'hF904; // initialise both halves before contention
        program_words[2] = 16'hB800; // common WAIT while fabric is configured
        program_words[3] = store ? 16'hF904 : 16'hF104;
        program_words[4] = 16'h9200;
        program_words[5] = 16'h8005;
        load();
        wait_pc(6'd4);
        configure_client(rank);
        @(negedge clk);
        pins_in[0] = 1'b1;
        repeat (phase) @(negedge clk);
        ext_in[rank*32+2] = 1'b1;
        for (int cycle = 0; cycle < 40; cycle++) begin
          tick();
          if (ext_out[rank*32+1] === 1'b1) busy_seen++;
        end
        if (fault === 1'b1) begin
          if (fault_desync !== 1'b1 || fault_trap !== '0)
            $fatal(1, "FAIL: asymmetric SRAM contention must report PC desync, not trap");
          if (fault_pc[0] === fault_pc[BRICKS-1] && BRICKS == 2)
            $fatal(1, "FAIL: fault snapshot must preserve the unequal PCs before reset");
          check_reset();
          detected++;
          repeat (8) tick();
          if (fault !== 1'b1 || fault_desync !== 1'b1)
            $fatal(1, "FAIL: desync must remain sticky until external reset");
        end else begin
          healthy();
          if (pins_out[0] !== 8'h5A)
            $fatal(1, "FAIL: noncolliding SRAM phase must complete CPU memory operation");
        end
      end
      if (BRICKS > 1 && detected == 0)
        $fatal(1, "FAIL: phase sweep did not expose asymmetric %s contention at rank %0d",
               store ? "store" : "load", rank);
      if (busy_seen == 0)
        $fatal(1, "FAIL: real fabric SRAM client was never busy");
      $display("rank=%0d %s contention: %0d/12 phases detected (not lockstep)",
               rank, store ? "store" : "load", detected);
    end
  endtask

  initial begin
    clk = 1'b0;
    rst_n = 1'b0;
    pins_in = '0;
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
    for (int phase = 0; phase < 28; phase++) begin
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

    contention(1'b0);
    contention(1'b1);
    reset();
    $display("PASS");
    $finish;
  end
endmodule
