// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Real CPUs and arithmetic edges; a pulse-response memory below the public CPU API.
module tb_pe_cascade_control #(
    parameter int BRICKS = 2
);
  logic clk;
  logic rst_n;
  logic permit;
  logic feedback_out;
  logic imem_we;
  logic [5:0] imem_addr;
  logic [BRICKS*16-1:0] imem_data;
  logic [BRICKS*8-1:0] pins_in;
  wire [BRICKS-1:0][7:0] pins_out;
  wire [BRICKS-1:0][5:0] pc;
  wire [BRICKS-1:0] ready;
  wire [BRICKS-1:0] pending;
  wire [BRICKS-1:0][5:0] pending_pc;
  wire [BRICKS-1:0][15:0] pending_word;
  wire [BRICKS-1:0] req_valid;
  wire [BRICKS-1:0] req_write;
  wire [BRICKS-1:0][6:0] req_addr;
  wire [BRICKS-1:0][31:0] req_data;
  wire [BRICKS-1:0] req_ready;
  logic [BRICKS-1:0] rsp_valid;
  logic [BRICKS-1:0][31:0] rsp_data;
  wire [BRICKS-1:0][3:0] up;
  wire [BRICKS-1:0][3:0] down;
  wire brick_rst_n;
  wire automatic_advance;
  wire advance = automatic_advance && permit;
  wire fault;
  wire fault_desync;
  wire [BRICKS-1:0] fault_trap;
  wire [BRICKS-1:0][5:0] fault_pc;
  wire [BRICKS-1:0][5:0] fault_trap_pc;
  wire [BRICKS-1:0][15:0] fault_trap_word;
  wire unused_endpoints = &{1'b0, up[BRICKS-1], down[0], fault_pc};
  logic [15:0] program_words [0:BRICKS-1][0:63];
  logic [31:0] stored [0:BRICKS-1];
  logic [31:0] response [0:BRICKS-1];
  logic [39:0] blocked_request [0:BRICKS-1];
  bit blocked [0:BRICKS-1];
  bit busy [0:BRICKS-1];
  int remaining [0:BRICKS-1];
  int reads [0:BRICKS-1];
  int writes [0:BRICKS-1];
  int cycle_count;
  int latency_scale;
  int unequal_cycles;
  int pulse_while_held;

  always #5 clk = ~clk;

  br_cascade_supervisor #(.BRICKS(BRICKS)) supervisor (
      .clk, .rst_n, .brick_pc(pc), .brick_trap(pending),
      .brick_trap_pc(pending_pc), .brick_trap_word(pending_word),
      .brick_ready(ready), .cascade_advance(automatic_advance), .brick_rst_n,
      .fault, .fault_desync, .fault_trap, .fault_pc, .fault_trap_pc, .fault_trap_word
  );

  for (genvar rank = 0; rank < BRICKS; rank++) begin : g_cpu
    wire [3:0] lo_rx;
    wire [3:0] hi_rx;
    wire [3:0] lo_in;
    wire [3:0] hi_in;
    wire [3:0] hi_out;
    wire [3:0] lo_out;
    wire unused_trap;
    wire [5:0] unused_trap_pc;
    wire [15:0] unused_trap_word;
    if (rank == 0) begin : g_low_endpoint
      assign lo_rx = '0;
    end else begin : g_low_neighbor
      assign lo_rx = up[rank-1];
    end
    if (rank == BRICKS-1) begin : g_high_endpoint
      assign hi_rx = '0;
    end else begin : g_high_neighbor
      assign hi_rx = down[rank+1];
    end
    br_cascade_edge #(.HAS_LO(rank > 0), .HAS_HI(rank < BRICKS-1)) edge_adapter (
        .carry_hi_out(hi_out[0]), .zero_hi_out(hi_out[1]),
        .shl_hi_out_f(hi_out[2]), .shl_hi_out_q(hi_out[3]),
        .shr_lo_out_f(lo_out[0]), .shr_lo_out_q(lo_out[1]),
        .flag_c_lo_out(lo_out[2]), .flag_z_lo_out(lo_out[3]),
        .carry_lo_in(lo_in[0]), .zero_lo_in(lo_in[1]),
        .shl_lo_in_f(lo_in[2]), .shl_lo_in_q(lo_in[3]),
        .shr_hi_in_f(hi_in[0]), .shr_hi_in_q(hi_in[1]),
        .flag_c_hi_in(hi_in[2]), .flag_z_hi_in(hi_in[3]),
        .lo_rx, .hi_rx, .lo_tx(down[rank]), .hi_tx(up[rank])
    );
    pe_cpu32 #(.HAS_LO(rank > 0), .HAS_HI(rank < BRICKS-1), .CASCADE_SYNC(1'b1)) cpu (
        .clk, .rst_n(brick_rst_n),
        .pins_in(feedback_out ? {pins_in[rank*8+1+:7], pins_out[0][0]} : pins_in[rank*8+:8]),
        .pins_out(pins_out[rank]), .pc(pc[rank]), .imem_we, .imem_addr,
        .imem_data(imem_data[rank*16+:16]), .trap(unused_trap),
        .trap_pc(unused_trap_pc), .trap_word(unused_trap_word),
        .mem_req_valid(req_valid[rank]), .mem_req_write(req_write[rank]),
        .mem_req_addr(req_addr[rank]), .mem_req_wdata(req_data[rank]),
        .mem_req_ready(req_ready[rank]), .mem_rsp_valid(rsp_valid[rank]),
        .mem_rsp_data(rsp_data[rank]), .cascade_advance(advance),
        .cascade_ready(ready[rank]), .cascade_trap_pending(pending[rank]),
        .cascade_trap_pc(pending_pc[rank]), .cascade_trap_word(pending_word[rank]),
        .carry_lo_in(lo_in[0]), .zero_lo_in(lo_in[1]),
        .shl_lo_in_f(lo_in[2]), .shl_lo_in_q(lo_in[3]),
        .shr_hi_in_f(hi_in[0]), .shr_hi_in_q(hi_in[1]),
        .flag_c_hi_in(hi_in[2]), .flag_z_hi_in(hi_in[3]),
        .carry_hi_out(hi_out[0]), .zero_hi_out(hi_out[1]),
        .shl_hi_out_f(hi_out[2]), .shl_hi_out_q(hi_out[3]),
        .shr_lo_out_f(lo_out[0]), .shr_lo_out_q(lo_out[1]),
        .flag_c_lo_out(lo_out[2]), .flag_z_lo_out(lo_out[3])
    );
    assign req_ready[rank] = brick_rst_n && !busy[rank] &&
        (cycle_count % (rank+3) == rank);
  end

  // This memory commits writes on acceptance, pulses completion once, then poisons
  // the bus. Reset cancels transport but deliberately does not erase committed data.
  always @(posedge clk) begin
    if (!rst_n) begin
      cycle_count <= 0;
      unequal_cycles <= 0;
      pulse_while_held <= 0;
      for (int rank = 0; rank < BRICKS; rank++) begin
        reads[rank] <= 0;
        writes[rank] <= 0;
      end
    end else begin
      cycle_count <= cycle_count + 1;
      if (brick_rst_n && ready != '0 && ready != '1) unequal_cycles <= unequal_cycles + 1;
      if (brick_rst_n && !advance && rsp_valid != '0) pulse_while_held <= pulse_while_held + 1;
    end
    for (int rank = 0; rank < BRICKS; rank++) begin
      rsp_valid[rank] <= 1'b0;
      rsp_data[rank] <= 32'hDEADBEEF;
      if (!brick_rst_n) begin
        busy[rank] <= 1'b0;
        blocked[rank] <= 1'b0;
        remaining[rank] <= 0;
      end else begin
        if (blocked[rank] && (!req_valid[rank] ||
            {req_write[rank], req_addr[rank], req_data[rank]} !== blocked_request[rank]))
          $fatal(1, "FAIL: request changed before acceptance at rank %0d", rank);
        blocked[rank] <= req_valid[rank] && !req_ready[rank];
        blocked_request[rank] <= {req_write[rank], req_addr[rank], req_data[rank]};
        if (req_valid[rank] && req_ready[rank]) begin
          if (busy[rank]) $fatal(1, "FAIL: second outstanding memory request");
          busy[rank] <= 1'b1;
          remaining[rank] <= 3 + rank*latency_scale;
          if (req_write[rank]) begin
            if (req_addr[rank] !== 7'd1) $fatal(1, "FAIL: wrong store address");
            stored[rank] <= req_data[rank];
            writes[rank] <= writes[rank] + 1;
            response[rank] <= '0;
          end else begin
            reads[rank] <= reads[rank] + 1;
            case (req_addr[rank])
              7'd0: response[rank] <= 32'h12345640 + 32'(rank);
              7'd2: response[rank] <= 32'hA5C3E780 + 32'(rank);
              default: $fatal(1, "FAIL: unexpected load address");
            endcase
          end
        end else if (busy[rank]) begin
          if (remaining[rank] == 0) begin
            rsp_valid[rank] <= 1'b1;
            rsp_data[rank] <= response[rank];
            busy[rank] <= 1'b0;
          end else remaining[rank] <= remaining[rank] - 1;
        end
      end
    end
  end

  task automatic tick();
    logic [BRICKS-1:0][5:0] old_pc;

    bit held;
    @(posedge clk);
    old_pc = pc;

    held = brick_rst_n && !advance;
    #1;
    if (held && pc !== old_pc)
      $fatal(1, "FAIL: EX advanced while held");
    if (!fault && brick_rst_n) begin
      for (int rank = 1; rank < BRICKS; rank++)
        if (pc[rank] !== pc[0]) $fatal(1, "FAIL: silent architectural divergence");
    end
  endtask

  task automatic clear_program();
    for (int rank = 0; rank < BRICKS; rank++)
      for (int addr = 0; addr < 64; addr++) program_words[rank][addr] = 16'hE000;
  endtask

  task automatic emit(input logic [5:0] addr, input logic [15:0] word_value);
    for (int rank = 0; rank < BRICKS; rank++) program_words[rank][addr] = word_value;
  endtask

  task automatic reset();
    @(negedge clk);
    rst_n = 1'b0;
    permit = 1'b1;
    feedback_out = 1'b0;
    pins_in = '0;
    tick();
    if (pc !== '0 || pins_out !== '0 || fault !== 1'b0 || rsp_valid !== '0)
      $fatal(1, "FAIL: reset did not clear all ranks and pending responses");
  endtask

  task automatic load();
    reset();
    for (int addr = 0; addr < 64; addr++) begin
      @(negedge clk);
      imem_we = 1'b1;
      imem_addr = 6'(addr);
      for (int rank = 0; rank < BRICKS; rank++)
        imem_data[rank*16+:16] = program_words[rank][addr];
    end
    @(negedge clk);
    imem_we = 1'b0;
    rst_n = 1'b1;
  endtask

  task automatic wait_pc(input logic [5:0] value);
    bit seen;
    seen = 1'b0;
    for (int cycle = 0; cycle < 300 && !seen; cycle++) begin
      tick();
      if (fault) $fatal(1, "FAIL: unexpected coordinator fault");
      seen = pc[0] === value;
    end
    if (!seen) $fatal(1, "FAIL: did not reach PC %0d", value);
  endtask

  task automatic memory_program();
    clear_program();
    emit(0, 16'hF100);
    emit(1, 16'hF901);
    emit(2, 16'h9200);
    emit(3, 16'hF202);
    emit(4, 16'h9400);
    emit(5, 16'h8005);
  endtask

  task automatic check_memory();
    bit first_seen;
    first_seen = 1'b0;
    repeat (220) begin
      tick();
      if (fault) $fatal(1, "FAIL: unequal memory latency caused a fault");
      if (pins_out[0] == 8'h40) first_seen = 1'b1;
    end
    for (int rank = 0; rank < BRICKS; rank++) begin
      if (reads[rank] != 2 || writes[rank] != 1 ||
          stored[rank] !== 32'h12345640 + 32'(rank) ||
          pins_out[rank] !== 8'h80 + 8'(rank))
        $fatal(1, "FAIL: response retention/exactly-once LD/ST rank=%0d reads=%0d writes=%0d stored=%h out=%h",
               rank, reads[rank], writes[rank], stored[rank], pins_out[rank]);
    end
    if (!first_seen || pulse_while_held == 0 || (BRICKS > 1 && unequal_cycles == 0))
      $fatal(1, "FAIL: missing response-pulse, output or unequal-latency coverage");
  endtask

  task automatic output_handshake(input bit memory);
    int transitions;
    int blocked_output;
    logic [7:0] previous;
    clear_program();
    emit(0, 16'hC201);
    emit(1, 16'h9200);
    if (memory) begin
      emit(2, 16'hF100);
      emit(3, 16'h9200);
      emit(4, 16'hB000); // WAIT low: the preceding loaded OUT must retire first
      emit(5, 16'hF901);
      emit(6, 16'hC45A);
      emit(7, 16'h9400);
      emit(8, 16'h8008);
    end else begin
      emit(2, 16'hB800); // WAIT high: no NOP between OUT and feedback WAIT
      emit(3, 16'hC45A);
      emit(4, 16'h9400);
      emit(5, 16'h8005);
    end
    load();
    feedback_out = 1'b1;
    transitions = 0;
    blocked_output = 0;
    previous = '0;
    repeat (180) begin
      tick();
      if (fault) $fatal(1, "FAIL: output/WAIT feedback caused a fault");
      if (memory && pins_out[0] == 8'd1 && pc[0] == 6'd4 && !advance)
        blocked_output++;
      if (pins_out[0] !== previous) begin
        if ((transitions == 0 && pins_out[0] !== 8'd1) ||
            (memory && transitions == 1 && pins_out[0] !== 8'h40) ||
            (transitions == (memory ? 2 : 1) && pins_out[0] !== 8'h5A) ||
            transitions > (memory ? 2 : 1))
          $fatal(1, "FAIL: wrong/extra OUT retirement during feedback handshake");
        previous = pins_out[0];
        transitions++;
      end
    end
    if (transitions != (memory ? 3 : 2) || pins_out[0] !== 8'h5A ||
        pc[0] < (memory ? 6'd8 : 6'd5) || pc[0] > (memory ? 6'd10 : 6'd7))
      $fatal(1, "FAIL: no-NOP OUT/WAIT deadlock: memory=%b out=%h pc=%h ready=%b",
             memory, pins_out, pc, ready);
    if (memory) begin
      if (blocked_output == 0) $fatal(1, "FAIL: no output retirement during blocked memory");
      for (int rank = 0; rank < BRICKS; rank++)
        if (reads[rank] != 1 || writes[rank] != 1 ||
            stored[rank] !== 32'h12345640 + 32'(rank))
          $fatal(1, "FAIL: draining older WB corrupted a held load/store operand");
    end
  endtask

  initial begin
    clk = 1'b0;
    rst_n = 1'b0;
    permit = 1'b1;
    feedback_out = 1'b0;
    imem_we = 1'b0;
    imem_addr = '0;
    imem_data = '0;
    pins_in = '0;
    latency_scale = 13;
    for (int rank = 0; rank < BRICKS; rank++) stored[rank] = '0;

    output_handshake(1'b0);
    output_handshake(1'b1);
    memory_program();
    load();
    check_memory();
    load();
    wait_pc(6'd2);
    @(negedge clk);
    permit = 1'b0;
    repeat (90) tick();
    if (ready !== '1 || req_valid !== '0 || pulse_while_held == 0)
      $fatal(1, "FAIL: frozen CPU did not service and retain its memory response");
    for (int rank = 0; rank < BRICKS; rank++)
      if (reads[rank] != 1 || writes[rank] != 0)
        $fatal(1, "FAIL: transport repeated a request during long common hold");
    @(negedge clk);
    permit = 1'b1;
    check_memory();
    // Reset before acceptance, while waiting, on response and after completion.
    for (int phase = 0; phase < 130; phase++) begin
      load();
      repeat (phase) tick();
      reset();
      @(negedge clk);
      rst_n = 1'b1;
      check_memory();
    end

    clear_program();
    emit(0, 16'hC201);
    emit(1, 16'h0808); // Q = r1
    emit(2, 16'h0907); // Q <<= 1
    emit(3, 16'h0482); // r2 = Q
    emit(4, 16'h9400);
    emit(5, 16'h8005);
    load();
    wait_pc(6'd4);
    @(negedge clk);
    permit = 1'b0;
    repeat (19) tick();
    @(negedge clk);
    permit = 1'b1;
    repeat (20) tick();
    if (pins_out[0] !== 8'd2) $fatal(1, "FAIL: held Q shift executed more than once");
    for (int rank = 1; rank < BRICKS; rank++)
      if (pins_out[rank] !== 8'd0) $fatal(1, "FAIL: held Q shift leaked to upper ranks");

    clear_program();
    emit(0, 16'hD005);
    emit(1, 16'hC25A);
    emit(2, 16'h9200);
    emit(3, 16'h8003);
    load();
    wait_pc(6'd2);
    @(negedge clk);
    permit = 1'b0;
    repeat (12) tick();
    if (ready !== '1) $fatal(1, "FAIL: DLY countdown did not finish while held");
    repeat (12) begin
      tick();
      if (ready !== '1) $fatal(1, "FAIL: completed DLY restarted during hold");
    end
    @(negedge clk);
    permit = 1'b1;
    tick();
    if (pc[0] !== 6'd3) $fatal(1, "FAIL: completed DLY not immediately advanced");
    repeat (12) tick();
    if (pins_out[0] !== 8'h5A) $fatal(1, "FAIL: DLY lost following writeback");

    clear_program();
    emit(0, 16'hB800);
    emit(1, 16'hC25A);
    emit(2, 16'h9200);
    emit(3, 16'h8003);
    load();
    wait_pc(6'd2);
    for (int rank = 0; rank < BRICKS; rank++) begin
      @(negedge clk);
      pins_in[rank*8] = 1'b1;
      if (rank < BRICKS-1) begin
        repeat (3) tick();
        if (pc[0] !== 6'd2) $fatal(1, "FAIL: WAIT ignored an unready rank");
        @(negedge clk);
        pins_in[rank*8] = 1'b0;
        tick();
        if (ready[rank] !== 1'b0) $fatal(1, "FAIL: WAIT readiness latched an old pin level");
        @(negedge clk);
        pins_in[rank*8] = 1'b1;
      end
    end
    repeat (16) tick();
    if (pins_out[0] !== 8'h5A || fault) $fatal(1, "FAIL: common WAIT did not finish");

    for (int taken_case = 0; taken_case < 2; taken_case++) begin
      clear_program();
      emit(0, 16'h8A04);
      emit(1, 16'hC211);
      emit(2, 16'h8005);
      emit(4, 16'hC222);
      emit(5, 16'h9200);
      emit(6, 16'h8006);
      load();
      pins_in = taken_case == 0 ? '0 : {BRICKS{8'h01}};
      repeat (30) tick();
      if (fault || pins_out[0] !== (taken_case == 0 ? 8'h11 : 8'h22))
        $fatal(1, "FAIL: pin branch outcome mismatch");
    end

    if (BRICKS > 1) begin
      clear_program();
      emit(0, 16'h8A04);
      emit(1, 16'h8001);
      emit(4, 16'h8004);
      load();
      pins_in[0] = 1'b1;
      repeat (20) tick();
      if (!fault || !fault_desync || fault_trap !== '0 || pins_out !== '0)
        $fatal(1, "FAIL: inconsistent branch inputs diverged without a sticky reset fault");
    end

    // Each rank in turn traps with a peer STORE in EX. Common reset must veto
    // its acceptance, pending OUT and younger work, but retain the earlier store.
    for (int trapping_rank = 0; trapping_rank < BRICKS; trapping_rank++) begin
      clear_program();
      emit(0, 16'hF100);
      emit(1, 16'hF901);
      emit(2, 16'h9200);
      emit(3, 16'hF901);
      emit(4, 16'hC2EE);
      emit(5, 16'h9200);
      program_words[trapping_rank][3] = 16'hF080;
      load();
      repeat (180) tick();
      if (!fault || fault_desync || fault_trap !== (BRICKS'(1) << trapping_rank) ||
          fault_trap_pc[trapping_rank] !== 6'd3 || fault_trap_word[trapping_rank] !== 16'hF080 ||
          brick_rst_n || pins_out !== '0 || req_valid !== '0)
        $fatal(1, "FAIL: precommit trap did not veto and reset every rank");
      for (int rank = 0; rank < BRICKS; rank++)
        if (writes[rank] != 1 || stored[rank] !== 32'h12345640 + 32'(rank))
          $fatal(1, "FAIL: trapping edge accepted a store or erased an earlier commit");
    end
    $display("PASS");
    $finish;
  end
endmodule
