// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_usb_cpu_tx;
  logic clk = 0;
  logic rst_n = 0;
  logic [7:0] cpu_out = 0;
  wire [7:0] cpu_in;
  logic abort_request = 0;
  wire [1:0] usb_pins;
  wire usb_oe;
  usb_cpu_tx dut (.*);
  always #5 clk = ~clk;
  int cycles = 0;
  int driven = 0;
  int se0 = 0;
  int final_j = 0;
  int held = 0;
  int longest = 0;
  logic [1:0] previous = 0;
  logic [1:0] expected [0:999];
  int expected_count = 0;
  bit compare = 0;

  task automatic check(input bit ok, input string message);
    if (!ok) $fatal(1, "FAIL: cycle %0d: %s", cycles, message);
  endtask
  task automatic tick;
    @(posedge clk);
    #1;
    cycles++;
    check((^cpu_in) !== 1'bx && usb_oe !== 1'bx && (^usb_pins) !== 1'bx,
          "unknown serializer status or output");
    $display("TRACE %0d %02h %0d %0d", cycles, cpu_in, usb_oe, usb_pins);
    if (usb_oe) begin
      if (compare) begin
        check(driven / 8 < expected_count, "extra data slot");
        check(usb_pins === expected[driven / 8], "eight-clock sample mismatch");
      end
      driven++;
      if (usb_pins === 0) se0++;
      if (se0 != 0 && usb_pins === 1) final_j++;
      if (usb_pins === previous && usb_pins != 0) held++;
      else held = 1;
      if (held > longest) longest = held;
      previous = usb_pins;
    end
    @(negedge clk);
  endtask
  task automatic clear_observer;
    driven = 0; se0 = 0; final_j = 0; held = 0; longest = 0; previous = 0;
    expected_count = 0;
  endtask
  task automatic offer(input logic [6:0] token);
    int waited;
    cpu_out = {1'b1, token};
    waited = 0;
    while (cpu_in[7] !== 1'b1 && waited < 2048) begin tick(); waited++; end
    check(cpu_in[7] === 1'b1, "offer not acknowledged");
    tick();
    check(cpu_in[7] === 1'b1, "held request lost acknowledge");
    cpu_out = 0;
    tick();
    check(cpu_in[7] === 1'b0, "lowered request not released");
  endtask
  task automatic finish(input logic [3:0] outcome);
    int waited;
    waited = 0;
    while (cpu_in[1] !== 1'b1 && waited < 4096) begin tick(); waited++; end
    check(cpu_in[3:0] === outcome && usb_oe === 0, "terminal outcome/enable");
    if (driven != 0) check(se0 == 16 && final_j == 8, "exact EOP shape");
    if (compare) check(driven == expected_count * 8, "exact waveform duration");
    repeat (12) tick();
    check(cpu_in[3:0] === outcome && usb_oe === 0, "sticky completion");
  endtask
  task automatic append_token(input logic [6:0] value);
    logic [6:0] rest;
    rest = value;
    while (rest != 1) begin
      expected[expected_count] = rest[0] ? 1 : 2;
      expected_count++;
      rest = rest >> 1;
    end
  endtask
  task automatic append_eop;
    expected[expected_count] = 0;
    expected[expected_count + 1] = 0;
    expected[expected_count + 2] = 1;
    expected_count += 3;
  endtask

  initial begin
    tick();
    rst_n = 1;
    tick();
    check(cpu_in === 0 && usb_oe === 0 && usb_pins === 1, "reset idle");
    // Exercise every legal token and short-packet END launch without padding.
    for (int value = 2; value < 128; value++) begin
      clear_observer();
      append_token(7'(value));
      append_eop();
      compare = 1;
      offer(1);
      offer(7'(value));
      check(usb_oe === 0, "launch below watermark without END");
      offer(0);
      finish(4'h2);
    end
    // Cross FIFO wrap, simultaneous push/pop, and full backpressure repeatedly.
    clear_observer();
    for (int i = 0; i < 80; i++) append_token(7'h55);
    append_eop();
    offer(1);
    for (int i = 0; i < 80; i++) offer(7'h55);
    offer(0);
    finish(4'h2);
    // A held request after END cannot produce another token or a second packet.
    offer(7'h7f);
    finish(4'h2);
    // END consumption commits the packet: a later abort cannot claim to have
    // cancelled data that has already reached the wire. Preserve its exact EOP.
    clear_observer();
    append_token(7'h55);
    append_eop();
    offer(1);
    offer(7'h55);
    offer(0);
    while (usb_pins !== 0) tick();
    abort_request = 1;
    finish(4'h2);
    abort_request = 0;
    compare = 0;
    clear_observer();
    offer(1);
    abort_request = 1;
    finish(4'ha);
    check(driven == 0, "armed abort drove USB");
    // A preasserted abort acknowledges START as cancelled, never deadlocking
    // the feeder's first handshake.
    offer(1);
    finish(4'ha);
    check(driven == 0, "cancelled START drove USB");
    abort_request = 0;
    clear_observer();
    offer(1);
    repeat (4) offer(7'h7f);
    finish(4'h6);
    check(longest >= 64, "underflow did not force stuffing error");
    offer(7'h7f);
    check(usb_oe === 0, "failed packet replay");
    // A successor must already be queued at its boundary; same-edge empty
    // arrival is acknowledged but cannot rescue the expired deadline.
    clear_observer();
    offer(1);
    repeat (4) offer(7'h55);
    while (driven < 192) tick();
    cpu_out = 8'hd5;
    tick();
    check(cpu_in[7:2] === 6'b100001, "late same-edge offer must report underflow");
    cpu_out = 0;
    tick();
    finish(4'h6);
    clear_observer();
    offer(1);
    repeat (4) offer(7'h55);
    repeat (20) tick();
    abort_request = 1;
    finish(4'ha);
    check(longest >= 64, "external abort did not force stuffing error");
    abort_request = 0;
    clear_observer();
    offer(1);
    repeat (4) offer(7'h7f);
    while (!cpu_in[2]) tick();
    abort_request = 1;
    finish(4'he);
    abort_request = 0;
    // Reset while driving drops enable and discards in-flight data.
    offer(1);
    repeat (4) offer(7'h55);
    check(usb_oe === 1, "reset setup not transmitting");
    rst_n = 0;
    tick();
    check(cpu_in === 0 && usb_oe === 0 && usb_pins === 1, "reset during packet");
    rst_n = 1;
    clear_observer();
    append_token(7'h2);
    append_eop();
    compare = 1;
    offer(1);
    offer(2);
    offer(0);
    finish(4'h2);
    $display("PASS");
    $finish;
  end
endmodule
