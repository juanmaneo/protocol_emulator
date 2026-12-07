// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for the br_bridge top: the eFPGA fabric pins and the four-client SRAM
// arbiter interface in front of the CMOS5L macro wrapper. Simulate with the PDK behavioural
// macro model (-DFUNCTIONAL). Prints exactly PASS on success.
module tb_br_bridge;
  localparam int N_EXT = 8;
  localparam int N_LUT = 8;
  localparam int N_OUT = 8;
  // Bus line 0 is the constant zero, so the bus has one line more than the inputs and LUTs.
  localparam int SEL = $clog2(N_EXT + N_LUT + 1);
  localparam int LUT_CFG = 16 + 4 * SEL + 1;
  localparam int CFG_BITS = N_LUT * LUT_CFG + N_OUT * SEL;

  logic             clk = 1'b0;
  logic             rst_n = 1'b0;
  logic [N_EXT-1:0] ext_in = '0;
  logic [N_OUT-1:0] ext_out;
  logic             cfg_shift = 1'b0;
  logic             cfg_in = 1'b0;
  logic             cfg_update = 1'b0;
  logic [3:0]       req_valid = '0;
  logic [3:0]       req_write = '0;
  logic [3:0][5:0]  req_addr = '0;
  logic [3:0][15:0] req_wdata = '0;
  logic [3:0]       req_ready;
  logic [3:0]       rsp_valid;
  logic [15:0]      rsp_data;
  logic             snoop_valid;
  logic [5:0]       snoop_addr;
  logic [1:0]       snoop_client;
  int               errors = 0;

  always #5 clk = ~clk;

  br_bridge #(
      .N_EXT(N_EXT),
      .N_LUT(N_LUT),
      .N_OUT(N_OUT)
  ) dut (
      .clk,
      .rst_n,
      .ext_in,
      .ext_out,
      .cfg_shift,
      .cfg_in,
      .cfg_update,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client
  );

  task automatic check_fabric(input string what, input logic [N_OUT-1:0] want);
    if (ext_out !== want) begin
      $display("FAIL %s fabric: got %b want %b", what, ext_out, want);
      errors++;
    end
  endtask

  task automatic check_request(
      input string what,
      input logic [3:0] want_ready,
      input logic want_snoop,
      input logic [5:0] want_addr,
      input logic [1:0] want_client
  );
    if (req_ready !== want_ready) begin
      $display("FAIL %s grant: got %b want %b", what, req_ready, want_ready);
      errors++;
    end
    if (snoop_valid !== want_snoop) begin
      $display("FAIL %s snoop_valid: got %b want %b", what, snoop_valid, want_snoop);
      errors++;
    end
    if (want_snoop && (snoop_addr !== want_addr || snoop_client !== want_client)) begin
      $display("FAIL %s snoop: addr=%0d client=%0d want addr=%0d client=%0d", what,
               snoop_addr, snoop_client, want_addr, want_client);
      errors++;
    end
  endtask

  task automatic check_response(
      input string what,
      input logic [3:0] want_valid,
      input logic check_data,
      input logic [15:0] want_data
  );
    if (rsp_valid !== want_valid) begin
      $display("FAIL %s response tag: got %b want %b", what, rsp_valid, want_valid);
      errors++;
    end
    if (check_data && rsp_data !== want_data) begin
      $display("FAIL %s response data: got %h want %h", what, rsp_data, want_data);
      errors++;
    end
  endtask

  // Checks the combinational grant and snoop, takes the clock edge, checks the tagged response,
  // then drops the accepted request as a client would.
  task automatic access(
      input string what,
      input int client,
      input logic check_data,
      input logic [15:0] want_data
  );
    #1;
    check_request(what, 4'b0001 << client, req_write[client], req_addr[client], client[1:0]);
    @(posedge clk);
    #1;
    check_response(what, 4'b0001 << client, check_data, want_data);
    req_valid[client] = 1'b0;
  endtask

  // LUT 0 computes ext_in[0] ^ ext_in[1] combinationally, and output 0 selects LUT 0.
  function automatic logic [CFG_BITS-1:0] xor_config();
    logic [CFG_BITS-1:0] c;
    c = '0;
    for (int idx = 0; idx < 16; idx++) begin
      c[idx] = ((idx & 1) ^ ((idx >> 1) & 1));
    end
    c[16 + 0 * SEL +: SEL] = SEL'(1);
    c[16 + 1 * SEL +: SEL] = SEL'(2);
    c[N_LUT * LUT_CFG +: SEL] = SEL'(N_EXT + 1);
    return c;
  endfunction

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
    req_valid = 4'b1111;
    repeat (2) @(posedge clk);
    #1;
    check_request("reset", '0, 1'b0, '0, '0);
    check_response("reset", '0, 1'b0, '0);
    req_valid = '0;
    rst_n = 1'b1;
    @(posedge clk);
    #1;
    check_request("idle", '0, 1'b0, '0, '0);
    check_response("idle", '0, 1'b0, '0);

    ext_in = 8'hFF;
    #1;
    check_fabric("unloaded", '0);
    shift_config(xor_config());
    for (int v = 0; v < 4; v++) begin
      ext_in = {6'b0, v[1:0]};
      #1;
      check_fabric($sformatf("xor in=%0d", v), {7'b0, v[0] ^ v[1]});
    end
    check_response("idle during fabric load", '0, 1'b0, '0);

    // The fabric stays at ext_in[0] ^ ext_in[1] = 1 throughout the SRAM traffic below.
    ext_in = 8'h01;
    for (int client = 0; client < 4; client++) begin
      req_addr[client] = 6'(10 + client);
      req_wdata[client] = 16'hA000 + 16'(client * 16'h1111);
    end

    req_write = 4'b1111;
    req_valid = 4'b1111;
    for (int client = 0; client < 4; client++) begin
      access($sformatf("write %0d", client), client, 1'b0, '0);
      check_fabric($sformatf("during write %0d", client), 8'h01);
    end
    #1;
    check_request("idle after writes", '0, 1'b0, '0, '0);
    @(posedge clk);
    #1;
    check_response("idle after writes", '0, 1'b0, '0);

    req_write = '0;
    req_valid = 4'b1111;
    for (int client = 0; client < 4; client++) begin
      access($sformatf("read %0d", client), client, 1'b1,
             16'hA000 + 16'(client * 16'h1111));
      check_fabric($sformatf("during read %0d", client), 8'h01);
    end

    // Client 1 reads word 10 while client 3 overwrites it. Round robin serves client 1 first,
    // so it sees the old word, and the write is broadcast as a snoop from client 3.
    req_addr[1] = 6'd10;
    req_addr[3] = 6'd10;
    req_wdata[3] = 16'h5A5A;
    req_write = 4'b1000;
    req_valid = 4'b1010;
    access("shared read", 1, 1'b1, 16'hA000);
    access("shared write", 3, 1'b0, '0);
    req_addr[0] = 6'd10;
    req_write = '0;
    req_valid = 4'b0001;
    access("read after shared write", 0, 1'b1, 16'h5A5A);
    check_fabric("after SRAM traffic", 8'h01);

    req_valid = 4'b1111;
    req_write = 4'b1111;
    rst_n = 1'b0;
    #1;
    check_request("reset with requests", '0, 1'b0, '0, '0);
    @(posedge clk);
    #1;
    check_response("reset clears response", '0, 1'b0, '0);
    req_valid = '0;
    req_write = '0;

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish(0);
  end
endmodule
