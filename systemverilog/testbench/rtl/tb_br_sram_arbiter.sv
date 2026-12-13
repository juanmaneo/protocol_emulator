// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_br_sram_arbiter;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [3:0] req_valid = '0;
  logic [3:0] req_write = '0;
  logic [3:0][5:0] req_addr = '0;
  logic [3:0][15:0] req_wdata = '0;
  logic [3:0] req_ready;
  logic [3:0] rsp_valid;
  logic [15:0] rsp_data;
  logic sram_ce;
  logic sram_we;
  logic [5:0] sram_addr;
  logic [15:0] sram_wdata;
  logic [15:0] sram_rdata;
  int errors = 0;

  always #5 clk = ~clk;

  br_sram_arbiter dut (
      .clk,
      .rst_n,
      .req_valid,
      .req_write,
      .req_addr,
      .req_wdata,
      .req_ready,
      .rsp_valid,
      .rsp_data,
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

  // Expected responses. A grant made in cycle n is answered in cycle n+2 with the same tag. The
  // word is the write data for a write (the SRAM is write-through) and the word read for a read.
  // due_now_* is the response due in the current cycle. due_next_* is the grant of the previous
  // cycle, answered next cycle. A reset in cycle n clears the response due in cycle n+1.
  logic [3:0]  due_now_tag = '0;
  logic [3:0]  due_next_tag = '0;
  logic [15:0] due_now_word = '0;
  logic [15:0] due_next_word = '0;

  task automatic check_grant(
      input string what,
      input logic [3:0] want_ready,
      input logic want_ce,
      input logic want_we,
      input logic [5:0] want_addr,
      input logic [15:0] want_wdata
  );
    if (req_ready !== want_ready) begin
      $display("FAIL %s grant: got %b want %b", what, req_ready, want_ready);
      errors++;
    end
    if (sram_ce !== want_ce || sram_we !== want_we ||
        sram_addr !== want_addr || sram_wdata !== want_wdata) begin
      $display("FAIL %s SRAM request: ce=%b we=%b addr=%0d data=%h", what,
               sram_ce, sram_we, sram_addr, sram_wdata);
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

  // Checks one cycle: the grant made in it, and the response due in it. Inputs for the cycle are
  // set before the call. The call returns at the start of the next cycle.
  task automatic cycle_check(
      input string what,
      input logic [3:0] want_ready,
      input logic want_ce,
      input logic want_we,
      input logic [5:0] want_addr,
      input logic [15:0] want_wdata,
      input logic [15:0] want_word
  );
    #1;
    check_grant(what, want_ready, want_ce, want_we, want_addr, want_wdata);
    check_response(what, due_now_tag, |due_now_tag, due_now_word);
    due_now_tag = rst_n ? due_next_tag : '0;
    due_now_word = due_next_word;
    due_next_tag = want_ready;
    due_next_word = want_word;
    @(posedge clk);
    #1;
  endtask

  initial begin
    repeat (2) @(posedge clk);
    #1;
    check_grant("reset", '0, 1'b0, 1'b0, '0, '0);
    check_response("reset", '0, 1'b0, '0);
    rst_n = 1'b1;

    cycle_check("idle", '0, 1'b0, 1'b0, '0, '0, '0);

    req_addr[0] = 6'd10;
    req_addr[1] = 6'd11;
    req_addr[2] = 6'd12;
    req_addr[3] = 6'd13;
    req_wdata[0] = 16'hA001;
    req_wdata[1] = 16'hB102;
    req_wdata[2] = 16'hC203;
    req_wdata[3] = 16'hD304;
    req_write = 4'b1111;
    req_valid = 4'b1111;
    cycle_check("contended write 0", 4'b0001, 1'b1, 1'b1, 6'd10, 16'hA001, 16'hA001);
    cycle_check("contended write 1", 4'b0010, 1'b1, 1'b1, 6'd11, 16'hB102, 16'hB102);
    cycle_check("contended write 2", 4'b0100, 1'b1, 1'b1, 6'd12, 16'hC203, 16'hC203);
    cycle_check("contended write 3", 4'b1000, 1'b1, 1'b1, 6'd13, 16'hD304, 16'hD304);
    req_valid = '0;
    req_write = '0;
    cycle_check("idle after writes", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("idle after writes", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("idle after writes", '0, 1'b0, 1'b0, '0, '0, '0);

    req_valid = 4'b1111;
    cycle_check("contended read 0", 4'b0001, 1'b1, 1'b0, 6'd10, '0, 16'hA001);
    cycle_check("contended read 1", 4'b0010, 1'b1, 1'b0, 6'd11, '0, 16'hB102);
    cycle_check("contended read 2", 4'b0100, 1'b1, 1'b0, 6'd12, '0, 16'hC203);
    cycle_check("contended read 3", 4'b1000, 1'b1, 1'b0, 6'd13, '0, 16'hD304);
    req_valid = '0;
    cycle_check("idle after reads", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("idle after reads", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("final idle", '0, 1'b0, 1'b0, '0, '0, '0);

    // Word 20 holds 0F0F. A read granted in cycle g and a write to the same word granted in g-1,
    // g+1 or g+2 are ordered by the cycle of their grant: the read samples the SRAM on the edge that
    // ends cycle g, so it sees a write from g-1 but not one from g+1 or g+2. The read's response is
    // registered during cycle g+1 and arrives in g+2, which is why a write in g+1 or g+2 can commit
    // while the read is still in flight.
    req_addr[0] = 6'd20;
    req_wdata[0] = 16'h0F0F;
    req_write = 4'b0001;
    req_valid = 4'b0001;
    cycle_check("preload 20", 4'b0001, 1'b1, 1'b1, 6'd20, 16'h0F0F, 16'h0F0F);
    req_valid = '0;
    req_write = '0;
    cycle_check("preload idle", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("preload idle", '0, 1'b0, 1'b0, '0, '0, '0);

    req_valid = 4'b0001;
    cycle_check("read 20, write in g+1", 4'b0001, 1'b1, 1'b0, 6'd20, '0, 16'h0F0F);
    req_addr[1] = 6'd20;
    req_wdata[1] = 16'h2222;
    req_write = 4'b0010;
    req_valid = 4'b0010;
    cycle_check("write 20 in g+1", 4'b0010, 1'b1, 1'b1, 6'd20, 16'h2222, 16'h2222);
    req_valid = '0;
    req_write = '0;
    cycle_check("read 20 response is old", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("write 20 response", '0, 1'b0, 1'b0, '0, '0, '0);

    req_valid = 4'b0001;
    cycle_check("read 20, write in g+2", 4'b0001, 1'b1, 1'b0, 6'd20, '0, 16'h2222);
    req_valid = '0;
    cycle_check("read 20 gap", '0, 1'b0, 1'b0, '0, '0, '0);
    req_addr[1] = 6'd20;
    req_wdata[1] = 16'h3333;
    req_write = 4'b0010;
    req_valid = 4'b0010;
    cycle_check("write 20 in g+2", 4'b0010, 1'b1, 1'b1, 6'd20, 16'h3333, 16'h3333);
    req_valid = '0;
    req_write = '0;
    cycle_check("read 20 response is old", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("write 20 response", '0, 1'b0, 1'b0, '0, '0, '0);

    req_addr[1] = 6'd20;
    req_wdata[1] = 16'h4444;
    req_write = 4'b0010;
    req_valid = 4'b0010;
    cycle_check("write 20 in g-1", 4'b0010, 1'b1, 1'b1, 6'd20, 16'h4444, 16'h4444);
    req_addr[0] = 6'd20;
    req_write = '0;
    req_valid = 4'b0001;
    cycle_check("read 20 after write in g-1", 4'b0001, 1'b1, 1'b0, 6'd20, '0, 16'h4444);
    req_valid = '0;
    cycle_check("write 20 response", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("read 20 response sees write", '0, 1'b0, 1'b0, '0, '0, '0);

    // A reset in the cycle after a grant clears that grant's response.
    req_valid = 4'b0001;
    cycle_check("read 20 before reset", 4'b0001, 1'b1, 1'b0, 6'd20, '0, 16'h4444);
    rst_n = 1'b0;
    req_valid = 4'b1111;
    cycle_check("reset with requests", '0, 1'b0, 1'b0, '0, '0, '0);
    rst_n = 1'b1;
    req_valid = '0;
    cycle_check("reset drops response", '0, 1'b0, 1'b0, '0, '0, '0);
    cycle_check("idle after reset", '0, 1'b0, 1'b0, '0, '0, '0);

    if (errors == 0) $display("PASS");
    else $display("FAIL: %0d errors", errors);
    $finish;
  end
endmodule
