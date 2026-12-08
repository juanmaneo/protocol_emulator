// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Drives the same random accesses into br_sram (the model) and br_sram_macro (the CMOS5L macro
// through its behavioural core), and checks that the data output matches on every enabled access.
// The output is sampled in the cycle after the access, as br_sram_arbiter samples it. A write must
// show the new word there (write-through), so writes are checked as well as reads.
module tb_br_sram_macro;
  logic        clk = 1'b0;
  logic        ce = 1'b0;
  logic        we = 1'b0;
  logic [5:0]  addr = '0;
  logic [15:0] wdata = '0;
  logic [15:0] model_rdata;
  logic [15:0] macro_rdata;
  int          errors = 0;

  always #5 clk = ~clk;

  br_sram model (
      .clk,
      .ce,
      .we,
      .addr,
      .wdata,
      .rdata(model_rdata)
  );

  br_sram_macro macro (
      .clk,
      .ce,
      .we,
      .addr,
      .wdata,
      .rdata(macro_rdata)
  );

  initial begin
    for (int i = 0; i < 2000; i++) begin
      @(posedge clk);
      #2;
      ce = ($urandom % 4) != 0;
      we = $urandom % 2;
      addr = 6'($urandom);
      wdata = 16'($urandom);
      @(posedge clk);
      #1;
      if (ce && model_rdata !== macro_rdata) begin
        errors++;
        $display("FAIL cycle %0d addr %0d we %b: model %h macro %h", i, addr, we, model_rdata,
                 macro_rdata);
      end
    end
    if (errors == 0) $display("PASS");
    else $display("FAIL %0d mismatches", errors);
    $finish;
  end
endmodule
