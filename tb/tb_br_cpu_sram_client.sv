// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Checks CPU 32-bit to SRAM 16-bit mapping, out-of-range behavior and shared-arbiter contention.
module tb_br_cpu_sram_client;
  logic clk = 1'b0;
  logic rst_n = 1'b0;

  logic        cpu_req_valid = 1'b0;
  logic        cpu_req_write = 1'b0;
  logic [6:0]  cpu_req_addr = '0;
  logic [31:0] cpu_req_wdata = '0;
  logic        cpu_req_ready;
  logic        cpu_rsp_valid;
  logic [31:0] cpu_rsp_data;

  logic        sram_req_valid;
  logic        sram_req_write;
  logic [5:0]  sram_req_addr;
  logic [15:0] sram_req_wdata;
  logic        sram_req_ready;
  logic        sram_rsp_valid;
  logic [15:0] sram_rsp_data;

  logic        bg_valid = 1'b0;
  logic [5:0]  bg_addr = 6'd60;
  logic [3:0]  req_valid;
  logic [3:0]  req_write;
  logic [3:0][5:0] req_addr;
  logic [3:0][15:0] req_wdata;
  logic [3:0]  req_ready;
  logic [3:0]  rsp_valid;
  logic [15:0] rsp_data;
  logic        snoop_valid;
  logic [5:0]  snoop_addr;
  logic [1:0]  snoop_client;
  logic        sram_ce;
  logic        sram_we;
  logic [5:0]  sram_addr;
  logic [15:0] sram_wdata;
  logic [15:0] sram_rdata;

  integer grants = 0;
  logic [5:0] grant_addr [16];
  logic       grant_write [16];
  logic [15:0] grant_data [16];
  integer errors = 0;

  always #5 clk = ~clk;

  assign req_valid = {2'b00, bg_valid, sram_req_valid};
  assign req_write = {2'b00, 1'b0, sram_req_write};
  assign req_addr = {12'b0, bg_addr, sram_req_addr};
  assign req_wdata = {32'b0, 16'b0, sram_req_wdata};
  assign sram_req_ready = req_ready[0];
  assign sram_rsp_valid = rsp_valid[0];
  assign sram_rsp_data = rsp_data;

  br_cpu_sram_client dut (
      .clk,
      .rst_n,
      .cpu_req_valid,
      .cpu_req_write,
      .cpu_req_addr,
      .cpu_req_wdata,
      .cpu_req_ready,
      .cpu_rsp_valid,
      .cpu_rsp_data,
      .sram_req_valid,
      .sram_req_write,
      .sram_req_addr,
      .sram_req_wdata,
      .sram_req_ready,
      .sram_rsp_valid,
      .sram_rsp_data
  );

  br_sram_arbiter arbiter (
      .clk,
      .rst_n,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
      .snoop_valid,
      .snoop_addr,
      .snoop_client,
      .sram_ce,
      .sram_we,
      .sram_addr,
      .sram_wdata,
      .sram_rdata
  );

  br_sram memory (
      .clk,
      .ce(sram_ce),
      .we(sram_we),
      .addr(sram_addr),
      .wdata(sram_wdata),
      .rdata(sram_rdata)
  );

  always @(posedge clk) begin
    if (rst_n && sram_ce) begin
      grant_addr[grants] = sram_addr;
      grant_write[grants] = sram_we;
      grant_data[grants] = sram_wdata;
      grants++;
    end
  end

  task automatic cpu_access(input logic write, input logic [6:0] addr,
                            input logic [31:0] wdata, output logic [31:0] rdata);
    integer cycles;
    cpu_req_write = write;
    cpu_req_addr = addr;
    cpu_req_wdata = wdata;
    cpu_req_valid = 1'b1;
    cycles = 0;
    while (cpu_req_ready !== 1'b1 && cycles < 100) begin
      @(posedge clk);
      cycles++;
    end
    if (cpu_req_ready !== 1'b1) begin
      $display("FAIL CPU request was not accepted");
      errors++;
    end
    @(posedge clk);
    #1;
    cpu_req_valid = 1'b0;

    cycles = 0;
    while (cpu_rsp_valid !== 1'b1 && cycles < 100) begin
      @(posedge clk);
      cycles++;
    end
    if (cpu_rsp_valid !== 1'b1) begin
      $display("FAIL CPU response timed out for address %0d", addr);
      errors++;
      rdata = '0;
    end else begin
      rdata = cpu_rsp_data;
    end
    @(posedge clk);
    #1;
  endtask

  initial begin
    logic [31:0] result;
    integer before_grants;

    memory.mem[10] = 16'h1234;
    memory.mem[11] = 16'hABCD;
    repeat (2) @(posedge clk);
    #1;
    rst_n = 1'b1;

    // Client 1 contends with the CPU; arbitration must still return both halfwords in order.
    bg_valid = 1'b1;
    fork
      cpu_access(1'b0, 7'd5, 32'd0, result);
      begin
        wait (req_ready[1] === 1'b1);
        @(posedge clk);
        #1;
        bg_valid = 1'b0;
      end
    join
    if (result !== 32'hABCD1234) begin
      $display("FAIL read mapping returned %h, expected ABCD1234", result);
      errors++;
    end
    if (grants != 3 || grant_addr[0] != 6'd60 || grant_addr[1] != 6'd10 ||
        grant_addr[2] != 6'd11 || grant_write[0] || grant_write[1] || grant_write[2]) begin
      $display("FAIL contended low/high read grants: count=%0d addr=%0d,%0d,%0d",
               grants, grant_addr[0], grant_addr[1], grant_addr[2]);
      errors++;
    end

    before_grants = grants;
    cpu_access(1'b1, 7'd7, 32'h89ABCDEF, result);
    if (grants != before_grants + 2 || grant_addr[before_grants] != 6'd14 ||
        grant_addr[before_grants + 1] != 6'd15 ||
        grant_data[before_grants] != 16'hCDEF || grant_data[before_grants + 1] != 16'h89AB ||
        !grant_write[before_grants] || !grant_write[before_grants + 1] ||
        memory.mem[14] != 16'hCDEF || memory.mem[15] != 16'h89AB) begin
      $display("FAIL store order/data did not match low-half-first mapping");
      errors++;
    end

    before_grants = grants;
    cpu_access(1'b0, 7'd32, 32'd0, result);
    if (result !== 32'd0 || grants != before_grants) begin
      $display("FAIL out-of-range read returned %h or touched SRAM", result);
      errors++;
    end
    cpu_access(1'b1, 7'd127, 32'hDEADBEEF, result);
    if (grants != before_grants) begin
      $display("FAIL out-of-range store touched SRAM");
      errors++;
    end

    if (errors != 0) $fatal(1, "FAIL: %0d CPU SRAM client errors", errors);
    $display("PASS");
    $finish;
  end
endmodule
