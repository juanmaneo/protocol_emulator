// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_macro;
  logic clk = 0;
  logic men = 0, wen = 0, ren = 0;
  logic [5:0] addr = 0;
  logic [15:0] data = 0;
  wire [15:0] actual, expected;
  logic [15:0] scoreboard [64];
  logic [15:0] held;
  integer seed = 72419;
  integer checks = 0;
  always #5 clk = ~clk;

  RM_IHPSG13_1P_64x16_c2 generated(
    .A_CLK_i(clk), .A_MEN_i(men), .A_WEN_i(wen), .A_REN_i(ren),
    .A_ADDR_i(addr), .A_DIN_i(data), .A_DLY_i(1'b1), .output__(actual)
  );
  reference_RM_IHPSG13_1P_64x16_c2 native(
    .A_CLK(clk), .A_MEN(men), .A_WEN(wen), .A_REN(ren),
    .A_ADDR(addr), .A_DIN(data), .A_DLY(1'b1), .A_DOUT(expected)
  );
  task automatic tick;
    if (men && wen) begin
      scoreboard[addr] = data;
      if (ren) held = data;
    end else if (men && ren) held = scoreboard[addr];
    @(posedge clk); #1;
    if (actual !== expected || actual !== held)
      $fatal(1, "FAIL: SRAM controls=%b addr=%0d actual=%h native=%h expected=%h",
             {men,wen,ren}, addr, actual, expected, held);
    checks++;
    @(negedge clk); #1;
  endtask
  initial begin
    // Neither the storage nor the held output is initialized or reset.
    tick();
    men=1; ren=1; addr=17; tick();
    if (!$isunknown(actual)) $fatal(1, "FAIL: unwritten SRAM did not remain X");
    for(int i=0;i<64;i++) begin
      addr=6'(i); data=16'($random(seed)); wen=1; ren=1; tick();
    end
    for(int i=0;i<1024;i++) begin
      {men,wen,ren}=3'(i); addr=6'($random(seed)); data=16'($random(seed)); tick();
    end
    $display("PASS: SRAM binding %0d four-state/control comparisons",checks);
    $display("PASS"); $finish;
  end
endmodule
