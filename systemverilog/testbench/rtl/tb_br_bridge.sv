// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test for the br_bridge top: the eFPGA fabric pins and the four-client SRAM
// arbiter in front of the CMOS5L macro wrapper, with client 0 behind the CPU cache (br_cache, the
// bridge's default CPU_CACHE_LINES), clients 1 and 2 on the external req_* ports, and client 3
// the eFPGA through br_efpga_client. Simulate with the PDK behavioural macro model (-DFUNCTIONAL).
// Prints exactly PASS on success.
//
// Client 0's req_ready is the cache's: high whenever the cache is idle, whether or not client 0 is
// requesting. Addresses 10 and 11 must sit on different cache lines, so CPU_CACHE_LINES >= 2.
//
// The fabric is programmed (client_config) so that pins drive the serial client: ext_in[2] is the
// command bit, ext_in[3] & !busy is shift, and ext_in[4], through a registered LUT, is go. The
// client's busy and rsp_bit come back out on ext_out[2] and ext_out[1], so every command and
// response bit crosses the fabric in both directions. Client 3's grant is observed on
// dut.arb_req_ready[3] and its responses on rsp_valid[3].
module tb_br_bridge;
  localparam int N_EXT = 8;
  localparam int N_LUT = 4;
  localparam int N_OUT = 8;
  // The bridge's fabric has two internal inputs (busy, rsp_bit) and three internal outputs
  // (bit_in, shift, go). Bus line 0 is the constant zero.
  localparam int N_INT_IN = 2;
  localparam int N_INT_OUT = 3;
  localparam int SEL = $clog2(N_EXT + N_LUT + N_INT_IN + 1);
  localparam int LUT_CFG = 16 + 4 * SEL + 1;
  localparam int CFG_BITS = N_LUT * LUT_CFG + (N_OUT + N_INT_OUT) * SEL;
  localparam int LINE_BUSY = N_EXT + N_LUT + 1;
  localparam int LINE_RSP_BIT = N_EXT + N_LUT + 2;
  // Pins that drive the eFPGA client through client_config.
  localparam int PIN_BIT = 2;
  localparam int PIN_SHIFT = 3;
  localparam int PIN_GO = 4;

  logic             clk = 1'b0;
  logic             rst_n = 1'b0;
  logic [N_EXT-1:0] ext_in = '0;
  logic [N_OUT-1:0] ext_out;
  logic             cfg_shift = 1'b0;
  logic             cfg_in = 1'b0;
  logic             cfg_update = 1'b0;
  logic [2:0]       req_valid = '0;
  logic [2:0]       req_write = '0;
  logic [2:0][5:0]  req_addr = '0;
  logic [2:0][15:0] req_wdata = '0;
  logic [2:0]       req_ready;
  logic [3:0]       rsp_valid;
  logic [15:0]      rsp_data;
  logic             snoop_valid;
  logic [5:0]       snoop_addr;
  logic [1:0]       snoop_client;
  int               errors = 0;
  int               cpu_grants;
  // Expected ext_out during the SRAM traffic: the XOR configuration with ext_in = 8'h01, until a
  // reset clears the configuration.
  logic [N_OUT-1:0] fabric_want = 8'h01;
  // While client_config is loaded, ext_out[2:1] must show the client's busy and rsp_bit.
  logic             client_cfg = 1'b0;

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

  // SRAM accesses granted to the cache on arbiter slot 0, so the checks can tell hits from misses.
  always @(posedge clk) begin
    if (!rst_n) cpu_grants <= 0;
    else if (dut.arb_req_valid[0] && dut.arb_req_ready[0]) cpu_grants <= cpu_grants + 1;
  end

  task automatic check_fabric(input string what, input logic [N_OUT-1:0] want);
    logic [N_OUT-1:0] w;
    w = want;
    if (client_cfg) w[2:1] = {dut.efpga_busy, dut.efpga_rsp_bit};
    if (ext_out !== w) begin
      $display("FAIL %s fabric: got %b want %b", what, ext_out, w);
      errors++;
    end
  endtask

  // The client's busy, as the fabric routes it to ext_out[2].
  task automatic check_busy(input string what, input logic want);
    if (ext_out[2] !== want) begin
      $display("FAIL %s busy pin: got %b want %b", what, ext_out[2], want);
      errors++;
    end
  endtask

  // want_ready is {client 3 (eFPGA) grant, req_ready[2:0]}.
  task automatic check_request(
      input string what,
      input logic [3:0] want_ready,
      input logic want_snoop,
      input logic [5:0] want_addr,
      input logic [1:0] want_client
  );
    if ({dut.arb_req_ready[3], req_ready} !== want_ready) begin
      $display("FAIL %s grant: got %b want %b", what, {dut.arb_req_ready[3], req_ready},
               want_ready);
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

  // One cycle with the inputs as they are: checks the combinational grants and snoop, takes the
  // clock edge, then checks the tagged response and the fabric output.
  task automatic tick(
      input string what,
      input logic [3:0] want_ready,
      input logic want_snoop,
      input logic [5:0] want_addr,
      input logic [1:0] want_client,
      input logic [3:0] want_rsp,
      input logic check_data,
      input logic [15:0] want_data
  );
    #1;
    check_request(what, want_ready, want_snoop, want_addr, want_client);
    @(posedge clk);
    #1;
    check_response(what, want_rsp, check_data, want_data);
    check_fabric(what, fabric_want);
  endtask

  // A client 0 access through the cache, with clients 1 to 3 idle. Checks the response latency
  // (cycles from acceptance: 2 for a hit, 3 for a miss or a write), the number of SRAM accesses the
  // cache makes, and that a write, and only a write, is broadcast once as a snoop from client 0.
  // Ends one cycle after the response, when the cache is idle again. A hit keeps req_ready high
  // while its response is pending, so the ready check applies only to accesses that use the SRAM.
  task automatic cpu_access(
      input string what,
      input logic write_request,
      input logic [5:0] address,
      input logic [15:0] data,
      input logic check_data,
      input logic [15:0] want_data,
      input int want_latency,
      input int want_grants
  );
    int latency;
    int grants_before;
    int snoops;

    grants_before = cpu_grants;
    snoops = 0;
    req_valid[0] = 1'b1;
    req_write[0] = write_request;
    req_addr[0] = address;
    req_wdata[0] = data;
    #1;
    check_request({what, " accept"}, 4'b0001, 1'b0, '0, '0);
    @(posedge clk);
    #1;
    req_valid[0] = 1'b0;
    req_write[0] = 1'b0;

    latency = 1;
    while (rsp_valid[0] !== 1'b1 && latency < 10) begin
      if (req_ready[0] && want_grants != 0) begin
        $display("FAIL %s: ready while a request is outstanding", what);
        errors++;
      end
      if (snoop_valid) begin
        snoops++;
        if (snoop_client !== 2'd0 || snoop_addr !== address) begin
          $display("FAIL %s: snoop addr=%0d client=%0d", what, snoop_addr, snoop_client);
          errors++;
        end
      end
      @(posedge clk);
      #1;
      latency++;
    end

    check_response(what, 4'b0001, check_data, want_data);
    if (latency != want_latency) begin
      $display("FAIL %s: latency got %0d want %0d", what, latency, want_latency);
      errors++;
    end
    if (snoops != (write_request ? 1 : 0)) begin
      $display("FAIL %s: %0d snoops", what, snoops);
      errors++;
    end
    @(posedge clk);
    #1;
    check_response({what, " done"}, 4'b0000, 1'b0, '0);
    if (cpu_grants - grants_before != want_grants) begin
      $display("FAIL %s: SRAM accesses got %0d want %0d", what, cpu_grants - grants_before,
               want_grants);
      errors++;
    end
    check_fabric(what, fabric_want);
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

  // xor_config plus the serial client wiring:
  //   LUT 1 = ext_in[PIN_BIT], combinational        -> int_out[0] (bit_in)
  //   LUT 2 = ext_in[PIN_SHIFT] & !busy, combinational -> int_out[1] (shift)
  //   LUT 3 = ext_in[PIN_GO], registered            -> int_out[2] (go)
  //   ext_out[1] = rsp_bit, ext_out[2] = busy (internal inputs routed straight to pins).
  function automatic logic [CFG_BITS-1:0] client_config();
    logic [CFG_BITS-1:0] c;
    c = xor_config();
    c[1 * LUT_CFG +: 16] = 16'hAAAA;
    c[1 * LUT_CFG + 16 +: SEL] = SEL'(PIN_BIT + 1);
    c[2 * LUT_CFG +: 16] = 16'h2222;
    c[2 * LUT_CFG + 16 +: SEL] = SEL'(PIN_SHIFT + 1);
    c[2 * LUT_CFG + 16 + SEL +: SEL] = SEL'(LINE_BUSY);
    c[3 * LUT_CFG +: 16] = 16'hAAAA;
    c[3 * LUT_CFG + 16 +: SEL] = SEL'(PIN_GO + 1);
    c[3 * LUT_CFG + 16 + 4 * SEL] = 1'b1;
    c[N_LUT * LUT_CFG + 1 * SEL +: SEL] = SEL'(LINE_RSP_BIT);
    c[N_LUT * LUT_CFG + 2 * SEL +: SEL] = SEL'(LINE_BUSY);
    for (int m = 0; m < N_INT_OUT; m++) begin
      c[N_LUT * LUT_CFG + (N_OUT + m) * SEL +: SEL] = SEL'(N_EXT + 1 + 1 + m);
    end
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

  // Shifts a 23-bit {write, addr, wdata} command into the eFPGA client through the pins, first bit
  // first, while reading the previous response (MSB first) back on ext_out[1]. Nothing else may
  // be requesting: each cycle checks that no client is granted and no response is valid.
  task automatic efpga_shift(input string what, input logic [22:0] cmd, input logic [15:0] want_prev);
    logic [15:0] prev;
    prev = '0;
    for (int i = 22; i >= 0; i--) begin
      ext_in[PIN_BIT] = cmd[i];
      ext_in[PIN_SHIFT] = 1'b1;
      #1;
      if (i >= 7) prev[i-7] = ext_out[1];
      check_request($sformatf("%s shift %0d", what, i), 4'b0001, 1'b0, '0, '0);
      @(posedge clk);
      #1;
      check_response($sformatf("%s shift %0d", what, i), 4'b0000, 1'b0, '0);
      check_fabric($sformatf("%s shift %0d", what, i), fabric_want);
    end
    ext_in[PIN_BIT] = 1'b0;
    ext_in[PIN_SHIFT] = 1'b0;
    if (prev !== want_prev) begin
      $display("FAIL %s previous response: got %h want %h", what, prev, want_prev);
      errors++;
    end
  endtask

  // Raises the go pin. The LUT registers it on the first edge and the client samples the rising go
  // on the second, so client 3 requests from the second edge on. Ends with go low again and the
  // client requesting; nothing else may be requesting.
  task automatic efpga_start(input string what);
    ext_in[PIN_GO] = 1'b1;
    tick({what, ": go registered"}, 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    check_busy({what, ": go registered"}, 1'b0);
    tick({what, ": go sampled"}, 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    check_busy({what, ": go sampled"}, 1'b1);
    ext_in[PIN_GO] = 1'b0;
  endtask

  // A whole uncontended client 3 access of the command already shifted in. The grant is followed
  // by a wait cycle, and the response comes two cycles after the grant.
  task automatic efpga_run(
      input string what,
      input logic write_request,
      input logic [5:0] address,
      input logic check_data,
      input logic [15:0] want_data
  );
    efpga_start(what);
    tick({what, ": granted"}, 4'b1001, write_request, address, 2'd3, 4'b0000, 1'b0, '0);
    check_busy({what, ": granted"}, 1'b1);
    tick({what, ": waiting"}, 4'b0001, 1'b0, '0, '0, 4'b1000, check_data, want_data);
    check_busy({what, ": waiting"}, 1'b1);
    tick({what, ": response taken"}, 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    check_busy({what, ": response taken"}, 1'b0);
  endtask

  initial begin
    req_valid = 3'b111;
    repeat (2) @(posedge clk);
    #1;
    check_request("reset", '0, 1'b0, '0, '0);
    check_response("reset", '0, 1'b0, '0);
    req_valid = '0;
    rst_n = 1'b1;
    @(posedge clk);
    #1;
    check_request("idle", 4'b0001, 1'b0, '0, '0);
    check_response("idle", '0, 1'b0, '0);

    ext_in = 8'hFF;
    #1;
    check_fabric("unloaded", '0);
    // The client pins must be low when the configuration takes effect, or it would shift and go.
    ext_in = '0;
    shift_config(client_config());
    client_cfg = 1'b1;
    for (int v = 0; v < 4; v++) begin
      ext_in = {6'b0, v[1:0]};
      #1;
      check_fabric($sformatf("xor in=%0d", v), {7'b0, v[0] ^ v[1]});
    end
    check_busy("idle client", 1'b0);
    check_response("idle during fabric load", '0, 1'b0, '0);

    // The fabric stays at ext_in[0] ^ ext_in[1] = 1 throughout the SRAM traffic below; the client
    // pins ext_in[4:2] only change ext_out[2:1] (busy, rsp_bit).
    ext_in = 8'h01;
    for (int client = 0; client < 3; client++) begin
      req_addr[client] = 6'(10 + client);
      req_wdata[client] = 16'hA000 + 16'(client * 16'h1111);
    end

    // The eFPGA builds a write of D333 to word 13. The client's response register is clear after
    // reset, so the previous response reads back as zero.
    efpga_shift("eFPGA write 13", {1'b1, 6'd13, 16'hD333}, 16'h0000);

    // All four clients write at once. The cache takes client 0's write and only then requests
    // arbiter slot 0, so round robin (starting at slot 0) serves clients 1, 2, 3 (the eFPGA), then
    // the cache. The write misses and does not allocate.
    efpga_start("eFPGA write 13");
    req_write = 3'b111;
    req_valid = 3'b111;
    tick("write: cache accepts, client 1 granted", 4'b0011, 1'b1, 6'd11, 2'd1, 4'b0000, 1'b0, '0);
    req_valid[1:0] = 2'b00;
    tick("write: client 2 granted", 4'b0100, 1'b1, 6'd12, 2'd2, 4'b0010, 1'b0, '0);
    req_valid[2] = 1'b0;
    check_busy("write: eFPGA waiting", 1'b1);
    tick("write: eFPGA granted", 4'b1000, 1'b1, 6'd13, 2'd3, 4'b0100, 1'b0, '0);
    tick("write: cache granted slot 0", 4'b0000, 1'b1, 6'd10, 2'd0, 4'b1000, 1'b1, 16'hD333);
    tick("write: cache response", 4'b0000, 1'b0, '0, '0, 4'b0001, 1'b1, 16'hA000);
    check_busy("write: eFPGA done", 1'b0);
    tick("idle after writes", 4'b0000, 1'b0, '0, '0, 4'b0000, 1'b0, '0);

    // The next command reads word 13 and shifts out the write's response, which is the word written
    // (the SRAM is write-through).
    efpga_shift("eFPGA read 13", {1'b0, 6'd13, 16'h0000}, 16'hD333);

    // All four clients read at once. In the cycle the cache accepts a read, the other clients
    // (including the eFPGA) are held, so no grant shares the bus with the hit's response, which
    // comes two cycles after the accept. Word 10 misses, and the refill waits for its round-robin
    // turn after clients 1, 2 and 3.
    efpga_start("eFPGA read 13");
    req_write = '0;
    req_valid = 3'b111;
    tick("read: cache accepts, others held", 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    req_valid[0] = 1'b0;
    tick("read: client 1 granted", 4'b0010, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    req_valid[1] = 1'b0;
    tick("read: client 2 granted", 4'b0100, 1'b0, '0, '0, 4'b0010, 1'b1, 16'hB111);
    req_valid[2] = 1'b0;
    tick("read: eFPGA granted", 4'b1000, 1'b0, '0, '0, 4'b0100, 1'b1, 16'hC222);
    tick("read: cache refill", 4'b0000, 1'b0, '0, '0, 4'b1000, 1'b1, 16'hD333);
    tick("read: refill response", 4'b0000, 1'b0, '0, '0, 4'b0001, 1'b1, 16'hA000);
    check_busy("read: eFPGA done", 1'b0);
    tick("idle after reads", 4'b0000, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    cpu_access("CPU read hit 10", 1'b0, 6'd10, '0, 1'b1, 16'hA000, 2, 0);

    // Uncontended miss, then hit.
    cpu_access("CPU read miss 11", 1'b0, 6'd11, '0, 1'b1, 16'hB111, 3, 1);
    cpu_access("CPU read hit 11", 1'b0, 6'd11, '0, 1'b1, 16'hB111, 2, 0);

    // A hit beside a client 2 read: client 2 is held in the accept cycle, so the hit's response,
    // two cycles later, never shares rsp_data with a grant made in that cycle. Client 0 keeps
    // requesting, yields to client 2 in the next cycle, and then hits again.
    req_addr[0] = 6'd11;
    req_addr[2] = 6'd12;
    req_write = '0;
    req_valid = 3'b101;
    tick("hit beside client 2", 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    tick("client 0 yields to client 2", 4'b0100, 1'b0, '0, '0, 4'b0001, 1'b1, 16'hB111);
    req_valid[2] = 1'b0;
    tick("hit after yielding", 4'b0001, 1'b0, '0, '0, 4'b0100, 1'b1, 16'hC222);
    req_valid[0] = 1'b0;
    tick("hit after yielding response", 4'b0001, 1'b0, '0, '0, 4'b0001, 1'b1, 16'hB111);
    tick("idle after contended hits", 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);

    // Write-through on a hit: the line takes the new word, and so does the SRAM. The write's
    // response is the word written.
    cpu_access("CPU write hit 11", 1'b1, 6'd11, 16'h1234, 1'b1, 16'h1234, 3, 1);
    cpu_access("CPU read hit after write 11", 1'b0, 6'd11, '0, 1'b1, 16'h1234, 2, 0);
    efpga_shift("eFPGA read 11", {1'b0, 6'd11, 16'h0000}, 16'hD333);
    efpga_run("eFPGA reads write-through 11", 1'b0, 6'd11, 1'b1, 16'h1234);

    // Client 1 reads word 10 while the eFPGA overwrites it. Round robin serves client 1 first, and
    // the eFPGA's write is granted the next cycle. That write commits on the edge that also captures
    // client 1's read data, so client 1 sees the old word, and the write is broadcast as a snoop
    // from client 3. The snoop invalidates the cache's copy of word 10, so client 0 then misses and
    // reads the new word.
    cpu_access("CPU read hit 10 before shared write", 1'b0, 6'd10, '0, 1'b1, 16'hA000, 2, 0);
    efpga_shift("eFPGA write 10", {1'b1, 6'd10, 16'h5A5A}, 16'h1234);
    efpga_start("eFPGA write 10");
    req_addr[1] = 6'd10;
    req_write = '0;
    req_valid = 3'b010;
    tick("shared read: client 1 granted", 4'b0011, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    req_valid[1] = 1'b0;
    tick("shared write: eFPGA granted", 4'b1001, 1'b1, 6'd10, 2'd3, 4'b0010, 1'b1, 16'hA000);
    tick("shared write: eFPGA response", 4'b0001, 1'b0, '0, '0, 4'b1000, 1'b1, 16'h5A5A);
    check_busy("shared write: waiting", 1'b1);
    tick("shared write: response taken", 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    check_busy("shared write: done", 1'b0);
    cpu_access("CPU read after shared write", 1'b0, 6'd10, '0, 1'b1, 16'h5A5A, 3, 1);
    cpu_access("CPU read hit after refill", 1'b0, 6'd10, '0, 1'b1, 16'h5A5A, 2, 0);

    // Client 0 misses on word 20 and client 1 writes it one cycle after the cache's grant (g+1).
    // The write commits on the edge that captures the read data, so the read returns the old word,
    // the snoop makes the cache drop its fill, and the next read misses and returns the new word.
    cpu_access("CPU write miss 20", 1'b1, 6'd20, 16'h0F0F, 1'b1, 16'h0F0F, 3, 1);
    req_addr[0] = 6'd20;
    req_valid = 3'b001;
    tick("race g+1: cache accepts", 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    req_valid[0] = 1'b0;
    tick("race g+1: cache granted", 4'b0000, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    req_addr[1] = 6'd20;
    req_wdata[1] = 16'h2B2B;
    req_write[1] = 1'b1;
    req_valid[1] = 1'b1;
    tick("race g+1: client 1 granted", 4'b0010, 1'b1, 6'd20, 2'd1, 4'b0001, 1'b1, 16'h0F0F);
    req_valid[1] = 1'b0;
    req_write[1] = 1'b0;
    tick("race g+1: client 1 response", 4'b0000, 1'b0, '0, '0, 4'b0010, 1'b1, 16'h2B2B);
    cpu_access("CPU read after race g+1", 1'b0, 6'd20, '0, 1'b1, 16'h2B2B, 3, 1);
    cpu_access("CPU read hit after race g+1", 1'b0, 6'd20, '0, 1'b1, 16'h2B2B, 2, 0);

    // The same with the write two cycles after the cache's grant (g+2): it commits on the edge that
    // would store the fill, and the snoop in the response cycle blocks the fill.
    cpu_access("CPU write miss 21", 1'b1, 6'd21, 16'h0C0C, 1'b1, 16'h0C0C, 3, 1);
    req_addr[0] = 6'd21;
    req_valid = 3'b001;
    tick("race g+2: cache accepts", 4'b0001, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    req_valid[0] = 1'b0;
    tick("race g+2: cache granted", 4'b0000, 1'b0, '0, '0, 4'b0000, 1'b0, '0);
    tick("race g+2: read responds", 4'b0000, 1'b0, '0, '0, 4'b0001, 1'b1, 16'h0C0C);
    req_addr[1] = 6'd21;
    req_wdata[1] = 16'h3C3C;
    req_write[1] = 1'b1;
    req_valid[1] = 1'b1;
    tick("race g+2: client 1 granted", 4'b0010, 1'b1, 6'd21, 2'd1, 4'b0000, 1'b0, '0);
    req_valid[1] = 1'b0;
    req_write[1] = 1'b0;
    tick("race g+2: client 1 response", 4'b0001, 1'b0, '0, '0, 4'b0010, 1'b1, 16'h3C3C);
    cpu_access("CPU read after race g+2", 1'b0, 6'd21, '0, 1'b1, 16'h3C3C, 3, 1);
    cpu_access("CPU read hit after race g+2", 1'b0, 6'd21, '0, 1'b1, 16'h3C3C, 2, 0);

    req_valid = 3'b111;
    req_write = 3'b111;
    rst_n = 1'b0;
    #1;
    check_request("reset with requests", '0, 1'b0, '0, '0);
    @(posedge clk);
    #1;
    check_response("reset clears response", '0, 1'b0, '0);
    client_cfg = 1'b0;
    fabric_want = '0;
    check_fabric("reset clears configuration", fabric_want);
    req_valid = '0;
    req_write = '0;

    // Reset invalidates the cache, but the SRAM keeps its contents.
    rst_n = 1'b1;
    cpu_access("CPU read miss after reset", 1'b0, 6'd10, '0, 1'b1, 16'h5A5A, 3, 1);

    // Reset also clears the eFPGA client: after reloading the fabric, the first command shifts
    // out a zero response, and the eFPGA reads the word it wrote before the reset.
    shift_config(client_config());
    client_cfg = 1'b1;
    fabric_want = 8'h01;
    check_fabric("client configuration reloaded", fabric_want);
    efpga_shift("eFPGA read 10 after reset", {1'b0, 6'd10, 16'h0000}, 16'h0000);
    efpga_run("eFPGA read 10 after reset", 1'b0, 6'd10, 1'b1, 16'h5A5A);
    efpga_shift("eFPGA response after reset", {1'b0, 6'd0, 16'h0000}, 16'h5A5A);

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish(0);
  end
endmodule
