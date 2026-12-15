// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Full eight-bank hierarchy and independent 64-word public-interface model.
module tb_spade_instruction_memory;
  logic clk = 0, write_enable = 0;
  logic [5:0] write_address = 0, read_address = 0;
  logic [15:0] write_data = 0;
  wire [15:0] native_data, translated_data;
  logic [15:0] words [64];
  integer rng = 32'h63192;
  integer checks = 0;
  integer i;
  reference_pe_instruction_memory reference (
      .clk, .write_enable, .write_address, .write_data, .read_address, .read_data(native_data)
  );
  pe_instruction_memory dut (
      .clk_i(clk), .write_enable_i(write_enable), .write_address_i(write_address),
      .write_data_i(write_data), .read_address_i(read_address), .output__(translated_data)
  );
  task automatic compare;
    checks++;
    if (native_data !== words[read_address] || translated_data !== words[read_address])
      $fatal(1, "FAIL: full instruction memory mismatch check=%0d address=%0d expected=%h native=%h Spade=%h",
             checks, read_address, words[read_address], native_data, translated_data);
  endtask
  task automatic step;
    #1; compare();
    clk = 1;
    if (write_enable) words[write_address] = write_data;
    #1; compare();
    clk = 0;
    // Asynchronous cross-bank read, with no intervening rising edge.
    read_address = read_address ^ 6'd8;
    #1; compare();
  endtask
  initial begin
    for (i = 0; i < 64; i++) begin read_address = 6'(i); #1; compare(); end
    for (i = 0; i < 64; i++) begin
      write_enable = 1; write_address = 6'(i); read_address = 6'(i);
      write_data = 16'(i * 257 + 19); step();
    end
    write_enable = 0;
    for (i = 0; i < 64; i++) begin read_address = 6'(i); step(); end
    write_enable = 1; write_address = 63; read_address = 63; write_data = 'x; step();
    write_enable = 0; read_address = 63; write_data = 0; step();
    for (i = 0; i < 10000; i++) begin
      write_enable = 1'($random(rng)); write_address = 6'($random(rng));
      write_data = 16'($random(rng));
      read_address = (i % 2 == 0) ? write_address : 6'($random(rng));
      step();
    end
    $display("full instruction memory checks=%0d random_cycles=10000", checks);
    $display("PASS");
    $finish;
  end
endmodule
