// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_br_cascade_supervisor #(
    parameter int BRICKS = 3
);
  logic clk;
  logic rst_n;
  logic [BRICKS*6-1:0] brick_pc;
  logic [BRICKS-1:0] brick_trap;
  logic [BRICKS*6-1:0] brick_trap_pc;
  logic [BRICKS*16-1:0] brick_trap_word;
  logic [BRICKS-1:0] brick_ready;
  wire cascade_advance;
  wire brick_rst_n;
  wire fault;
  wire fault_desync;
  wire [BRICKS-1:0] fault_trap;
  wire [BRICKS*6-1:0] fault_pc;
  wire [BRICKS*6-1:0] fault_trap_pc;
  wire [BRICKS*16-1:0] fault_trap_word;

  always #5 clk = ~clk;

`ifdef SYNTH_NETLIST
  br_cascade_supervisor dut (
`else
  br_cascade_supervisor #(.BRICKS(BRICKS)) dut (
`endif
      .clk, .rst_n, .brick_pc, .brick_trap, .brick_trap_pc, .brick_trap_word,
      .brick_ready, .cascade_advance,
      .brick_rst_n, .fault, .fault_desync, .fault_trap, .fault_pc,
      .fault_trap_pc, .fault_trap_word
  );

  task automatic tick();
    @(posedge clk);
    #1;
  endtask

  task automatic reset();
    @(negedge clk);
    rst_n = 1'b0;
    tick();
    if ({brick_rst_n, fault, fault_desync, fault_trap, fault_pc,
         fault_trap_pc, fault_trap_word} !== '0)
      $fatal(1, "FAIL: external reset must clear the entire fault snapshot and stop bricks");
    @(negedge clk);
    brick_pc = '0;
    brick_trap = '0;
    rst_n = 1'b1;
    tick();
    if (brick_rst_n !== 1'b1 || fault !== 1'b0)
      $fatal(1, "FAIL: common reset release must resume an aligned chain");
  endtask

  initial begin
    clk = 1'b0;
    rst_n = 1'b0;
    brick_pc = '0;
    brick_trap = '0;
    brick_trap_pc = '0;
    brick_trap_word = '0;
    brick_ready = '1;
    reset();
    for (int mask = 0; mask < (1 << BRICKS); mask++) begin
      @(negedge clk);
      brick_ready = BRICKS'(mask);
      tick();
      if (cascade_advance !== (&brick_ready) || fault !== 1'b0 || brick_rst_n !== 1'b1)
        $fatal(1, "FAIL: only unanimous readiness may advance; a stall is not a fault");
    end
    brick_ready = '1;
    for (int cycle = 0; cycle < 64; cycle++) begin
      @(negedge clk);
      for (int rank = 0; rank < BRICKS; rank++) brick_pc[rank*6+:6] = 6'(cycle);
      tick();
      if (fault !== 1'b0 || brick_rst_n !== 1'b1)
        $fatal(1, "FAIL: identical public PCs must not trip the supervisor");
    end

    // Every rank can independently stop the chain; metadata survives brick reset.
    for (int rank = 0; rank < BRICKS; rank++) begin
      reset();
      @(negedge clk);
      brick_trap[rank] = 1'b1;
      brick_trap_pc[rank*6+:6] = 6'd17;
      brick_trap_word[rank*16+:16] = 16'hF080;
      #1;
      if (cascade_advance !== 1'b0 || brick_rst_n !== 1'b0)
        $fatal(1, "FAIL: pending trap must veto advancement before the next edge");
      tick();
      if (fault !== 1'b1 || fault_desync !== 1'b0 || fault_trap !== brick_trap ||
          fault_pc !== brick_pc || fault_trap_pc !== brick_trap_pc ||
          fault_trap_word !== brick_trap_word || brick_rst_n !== 1'b0)
        $fatal(1, "FAIL: rank %0d trap must stop every brick and capture first-fault metadata", rank);
      @(negedge clk);
      brick_trap = '0;
      brick_pc = '1;
      brick_trap_pc = '0;
      brick_trap_word = '0;
      tick();
      if (fault !== 1'b1 || fault_desync !== 1'b0 ||
          fault_trap !== (BRICKS'(1) << rank) || fault_pc !== '0 ||
          fault_trap_pc[rank*6+:6] !== 6'd17 ||
          fault_trap_word[rank*16+:16] !== 16'hF080 || brick_rst_n !== 1'b0)
        $fatal(1, "FAIL: first trap snapshot must remain sticky after inputs change");
    end

    if (BRICKS > 1) begin
      for (int rank = 1; rank < BRICKS; rank++) begin
        reset();
        @(negedge clk);
        brick_pc[rank*6+:6] = 6'd7;
        tick();
        if (fault !== 1'b1 || fault_desync !== 1'b1 || fault_trap !== '0 ||
            fault_pc !== brick_pc || brick_rst_n !== 1'b0)
          $fatal(1, "FAIL: unequal PC at rank %0d must capture desync and stop", rank);
      end
      reset();
      @(negedge clk);
      brick_pc[(BRICKS-1)*6+:6] = 6'd8;
      brick_trap[0] = 1'b1;
      tick();
      if (fault_desync !== 1'b1 || fault_trap[0] !== 1'b1)
        $fatal(1, "FAIL: simultaneous trap and desync must retain both causes");
    end
    // Reset wins even while fault causes are still present.
    reset();
    $display("PASS");
    $finish;
  end
endmodule
