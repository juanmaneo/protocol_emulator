// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The same public-port checks run against each elaborated RTL and synthesized edge.
module tb_br_cascade_edge #(
    parameter bit HAS_LO = 1'b0,
    parameter bit HAS_HI = 1'b0
);
  logic       clk;
  logic [3:0] brick_up;
  logic [3:0] brick_down;
  logic [3:0] brick_lo_in;
  logic [3:0] brick_hi_in;
  logic [3:0] lo_rx;
  logic [3:0] lo_tx;
  logic [3:0] hi_rx;
  logic [3:0] hi_tx;

  initial begin
    clk = 1'b0;
    forever #5 clk = ~clk;
  end

`ifdef SYNTH_NETLIST
  br_cascade_edge dut (
`else
  br_cascade_edge #(
      .HAS_LO(HAS_LO),
      .HAS_HI(HAS_HI)
  ) dut (
`endif
      .carry_hi_out (brick_up[0]),
      .zero_hi_out  (brick_up[1]),
      .shl_hi_out_f (brick_up[2]),
      .shl_hi_out_q (brick_up[3]),
      .shr_lo_out_f (brick_down[0]),
      .shr_lo_out_q (brick_down[1]),
      .flag_c_lo_out(brick_down[2]),
      .flag_z_lo_out(brick_down[3]),
      .carry_lo_in  (brick_lo_in[0]),
      .zero_lo_in   (brick_lo_in[1]),
      .shl_lo_in_f  (brick_lo_in[2]),
      .shl_lo_in_q  (brick_lo_in[3]),
      .shr_hi_in_f  (brick_hi_in[0]),
      .shr_hi_in_q  (brick_hi_in[1]),
      .flag_c_hi_in (brick_hi_in[2]),
      .flag_z_hi_in (brick_hi_in[3]),
      .lo_rx,
      .lo_tx,
      .hi_rx,
      .hi_tx
  );

  task automatic check_ports();
    if (brick_lo_in !== (HAS_LO ? lo_rx : 4'b0010))
      $fatal(1, "FAIL: low-side receive mapping/tie-off for HAS_LO=%b", HAS_LO);
    if (brick_hi_in !== (HAS_HI ? hi_rx : 4'b0000))
      $fatal(1, "FAIL: high-side receive mapping/tie-off for HAS_HI=%b", HAS_HI);
    if (lo_tx !== (HAS_LO ? brick_down : 4'b0000))
      $fatal(1, "FAIL: low-side transmit direction/mapping for HAS_LO=%b", HAS_LO);
    if (hi_tx !== (HAS_HI ? brick_up : 4'b0000))
      $fatal(1, "FAIL: high-side transmit direction/mapping for HAS_HI=%b", HAS_HI);
  endtask

  initial begin
    brick_up = '0;
    brick_down = '0;
    lo_rx = '0;
    hi_rx = '0;
    for (int pattern = 0; pattern < 65536; pattern++) begin
      @(negedge clk);
      {brick_up, brick_down, lo_rx, hi_rx} = 16'(pattern);
      // Check before the next rising edge: the adapter cannot consume a cycle.
      #1;
      check_ports();
      @(posedge clk);
      #1;
      check_ports();
    end

    @(negedge clk);
    brick_up = 4'bxz01;
    brick_down = 4'bz10x;
    lo_rx = 4'bx1z0;
    hi_rx = 4'b0zx1;
    #1;
    check_ports();
    @(posedge clk);
    #1;
    check_ports();
    $display("PASS");
    $finish;
  end
endmodule
