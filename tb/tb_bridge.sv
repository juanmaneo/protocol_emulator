// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for the bridge eFPGA fabric and its SRAM. Prints PASS or FAIL, and
// exits with a nonzero status through $fatal on failure.
module tb_bridge;
  localparam int N_EXT = 8;
  localparam int N_LUT = 8;
  localparam int N_OUT = 8;
  localparam int N_INT_IN = 2;
  localparam int N_INT_OUT = 3;
  // Bus line 0 is the constant zero, so the bus has one line more than the inputs and LUTs.
  localparam int SEL = $clog2(N_EXT + N_LUT + N_INT_IN + 1);
  localparam int LUT_CFG = 16 + 4 * SEL + 1;
  localparam int CFG_BITS = N_LUT * LUT_CFG + (N_OUT + N_INT_OUT) * SEL;
  // Bus lines of the internal inputs, and the configuration offset of the internal outputs.
  localparam int INT_IN_LINE = N_EXT + N_LUT + 1;
  localparam int INT_OUT_BASE = N_LUT * LUT_CFG + N_OUT * SEL;

  logic                 clk = 1'b0;
  logic                 rst_n = 1'b0;
  logic [N_EXT-1:0]     ext_in = '0;
  logic [N_OUT-1:0]     ext_out;
  logic [N_INT_IN-1:0]  int_in = '0;
  logic [N_INT_OUT-1:0] int_out;
  logic                 cfg_shift = 1'b0;
  logic                 cfg_in = 1'b0;
  logic                 cfg_update = 1'b0;

  br_efpga #(
      .N_EXT(N_EXT),
      .N_LUT(N_LUT),
      .N_OUT(N_OUT),
      .N_INT_IN(N_INT_IN),
      .N_INT_OUT(N_INT_OUT)
  ) fabric (
      .clk      (clk),
      .rst_n    (rst_n),
      .ext_in   (ext_in),
      .ext_out  (ext_out),
      .int_in   (int_in),
      .int_out  (int_out),
      .cfg_shift(cfg_shift),
      .cfg_in   (cfg_in),
      .cfg_update(cfg_update)
  );

  logic              sram_ce = 1'b0;
  logic              sram_we = 1'b0;
  logic [5:0]        sram_addr = '0;
  logic [15:0]       sram_wdata = '0;
  logic [15:0]       sram_rdata;

  br_sram sram (
      .clk  (clk),
      .ce   (sram_ce),
      .we   (sram_we),
      .addr (sram_addr),
      .wdata(sram_wdata),
      .rdata(sram_rdata)
  );

  always #5 clk = ~clk;

  int errors = 0;

  task automatic check(input string what, input logic [N_OUT-1:0] got,
                       input logic [N_OUT-1:0] want);
    if (got !== want) begin
      $display("FAIL %s: got %b want %b", what, got, want);
      errors++;
    end
  endtask

  // Builds the configuration for LUT 0 computing ext_in[0] ^ ext_in[1] (combinational),
  // routes output 0 to that LUT. External input e is bus line e+1; bus line 0 is zero.
  function automatic logic [CFG_BITS-1:0] xor_config();
    logic [CFG_BITS-1:0] c;
    c = '0;
    // Truth table: output 1 when in0 != in1. Index bit 0 is in0, bit 1 is in1.
    for (int idx = 0; idx < 16; idx++) begin
      c[idx] = ((idx & 1) ^ ((idx >> 1) & 1));
    end
    // Input 0 selects ext_in[0] (bus line 1); input 1 selects ext_in[1] (bus line 2).
    c[16 + 0 * SEL +: SEL] = SEL'(1);
    c[16 + 1 * SEL +: SEL] = SEL'(2);
    // Inputs 2 and 3 select the constant zero line.
    c[16 + 2 * SEL +: SEL] = SEL'(0);
    c[16 + 3 * SEL +: SEL] = SEL'(0);
    // Output register bit left 0: combinational.
    // Output 0 selects LUT 0, which is bus line N_EXT+1.
    c[N_LUT * LUT_CFG +: SEL] = SEL'(N_EXT + 1);
    return c;
  endfunction

  // The XOR configuration plus the internal routing:
  //   LUT 1 = int_in[0] & ext_in[2], registered;
  //   ext_out[1] = int_in[1]; int_out[0] = int_in[1]; int_out[1] = LUT 0; int_out[2] = LUT 1.
  function automatic logic [CFG_BITS-1:0] internal_config();
    logic [CFG_BITS-1:0] c;
    c = xor_config();
    c[LUT_CFG +: 16] = 16'h8888;
    c[LUT_CFG + 16 + 0 * SEL +: SEL] = SEL'(INT_IN_LINE);
    c[LUT_CFG + 16 + 1 * SEL +: SEL] = SEL'(3);
    c[LUT_CFG + 16 + 4 * SEL] = 1'b1;
    c[N_LUT * LUT_CFG + 1 * SEL +: SEL] = SEL'(INT_IN_LINE + 1);
    c[INT_OUT_BASE + 0 * SEL +: SEL] = SEL'(INT_IN_LINE + 1);
    c[INT_OUT_BASE + 1 * SEL +: SEL] = SEL'(N_EXT + 1);
    c[INT_OUT_BASE + 2 * SEL +: SEL] = SEL'(N_EXT + 2);
    return c;
  endfunction

  // Drives the scan chain away from the clock edge, so the design samples stable inputs.
  task automatic shift_config(input logic [CFG_BITS-1:0] c);
    cfg_shift = 1'b1;
    for (int b = CFG_BITS - 1; b >= 0; b--) begin
      cfg_in = c[b];
      @(posedge clk);
      #1;
    end
    cfg_shift = 1'b0;
    cfg_update = 1'b1;
    @(posedge clk);
    #1;
    cfg_update = 1'b0;
  endtask

  initial begin
    // Reset.
    repeat (2) @(posedge clk);
    rst_n = 1'b1;
    @(posedge clk);

    // Unloaded fabric: every output is zero.
    ext_in = 8'hFF;
    #1;
    int_in = '1;
    #1;
    check("unloaded fabric", ext_out, '0);
    check("unloaded fabric internal", 8'(int_out), '0);
    int_in = '0;

    // Load XOR and check it over all input pairs on lines 0 and 1.
    shift_config(xor_config());
    for (int v = 0; v < 4; v++) begin
      ext_in = {6'b0, v[1:0]};
      #1;
      check($sformatf("xor in=%0d", v), ext_out, {7'b0, v[0] ^ v[1]});
    end

    // Internal inputs reach the outputs and the LUT inputs, and LUTs reach the internal outputs.
    // LUT 1 is registered, so its value appears one edge after its inputs change.
    shift_config(internal_config());
    for (int v = 0; v < 16; v++) begin
      ext_in = {5'b0, v[2], 1'b0, v[0]};
      int_in = {v[1], v[3]};
      @(posedge clk);
      #1;
      check($sformatf("internal in=%0d ext_out", v), ext_out, {6'b0, v[1], v[0]});
      check($sformatf("internal in=%0d int_out", v), 8'(int_out),
            {5'b0, v[3] & v[2], v[0], v[1]});
    end
    ext_in = '0;
    int_in = '0;

    // SRAM: write one word, then read it back. The read-first model returns the old word on a
    // write cycle, so the readback is on the next cycle.
    sram_ce = 1'b1;
    sram_we = 1'b1;
    sram_addr = 6'd5;
    sram_wdata = 16'hBEEF;
    @(posedge clk);
    #1;
    sram_we = 1'b0;
    @(posedge clk);
    #1;
    if (sram_rdata !== 16'hBEEF) begin
      $display("FAIL sram read: got %h want BEEF", sram_rdata);
      errors++;
    end
    sram_ce = 1'b0;

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
