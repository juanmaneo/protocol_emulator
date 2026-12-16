// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Composition through production TT pins only, including loader and real serial SRAM host.
module tb_usb_cpu_tx_tt;
  localparam int MAX_SLOTS = 10000;
  localparam int MAX_RECORDS = 220;
  logic clk = 0;
  logic rst_n = 0;
  logic loading = 1;
  logic [7:0] loader_byte = 0;
  logic producer_request = 0;
  logic abort = 0;
  wire [7:0] feedback;
  wire [7:0] ui_in = loading ? loader_byte : {feedback[7], producer_request, feedback[5:0]};
  logic [7:0] uio_in = 0;
  wire [7:0] uo_out, uio_out, uio_oe;
  wire [1:0] usb_pins;
  wire usb_oe;
  tt_um_protocol_emulator dut (
      .clk, .rst_n, .ena(1'b1), .ui_in, .uo_out, .uio_in, .uio_out, .uio_oe
  );
  usb_cpu_tx serializer (.clk, .rst_n, .cpu_out(uo_out), .cpu_in(feedback),
                         .abort_request(abort), .usb_pins, .usb_oe);
  always #(1000.0 / 192.0) clk = ~clk;

  logic [15:0] program_image [0:63];
  logic [31:0] records [0:MAX_RECORDS-1][0:1];
  logic [1:0] slots [0:MAX_SLOTS-1];
  int slot_count, record_count, mode, case_index;
  int cycles = 0;
  int first_cycle, last_cycle, se0_clocks, final_j_clocks, held_clocks, longest_hold;
  int delayed_responses = 0;
  int request_bit = -1;
  logic [1:0] previous_pins;
  bit monitoring = 0;
  bit ended;

  task automatic check(input bit ok, input string message);
    if (!ok) $fatal(1, "FAIL: case %0d mode %0d cycle %0d: %s", case_index, mode, cycles, message);
  endtask

  // Every host clock passes through this observer: SRAM transactions never pause USB time.
  task automatic tick;
    int age;
    @(negedge clk);
    if (monitoring) begin
      if (mode == 2 && first_cycle >= 0 && cycles - first_cycle >= 80) abort = 1;
      if (mode == 4 && feedback[2]) abort = 1;
    end
    @(posedge clk);
    #1;
    cycles++;

    if (monitoring) begin
      check((^feedback) !== 1'bx && usb_oe !== 1'bx && (^usb_pins) !== 1'bx,
            "unknown serializer status or output");
      check(uio_oe === 8'he2, "serial host directions changed");
      check(uio_out[1] === 1'b0, "CPU trapped");
      if (usb_oe) begin
        check(!ended, "serializer replayed after completion");
        if (first_cycle < 0) first_cycle = cycles;
        age = cycles - first_cycle;
        if (mode == 0) begin
          check(age < slot_count * 8, "extra driven slot");
          check(usb_pins === slots[age / 8],
                $sformatf("USB slot %0d pins %0d expected %0d", age / 8, usb_pins, slots[age / 8]));
        end
        if (usb_pins === 2'b00) se0_clocks++;
        if (se0_clocks != 0 && usb_pins === 2'b01) final_j_clocks++;
        if (usb_pins === previous_pins && usb_pins != 0) held_clocks++;
        else held_clocks = 1;
        if (held_clocks > longest_hold) longest_hold = held_clocks;
        previous_pins = usb_pins;
        last_cycle = cycles;
      end else if (first_cycle >= 0) begin
        if (!ended) begin
          check(se0_clocks == 16 && final_j_clocks == 8, "EOP must be two SE0 and one J slots");
          if (mode == 0) check(cycles - first_cycle == slot_count * 8, "packet duration");
          else check(longest_hold >= 64, "abort did not force invalid bit stuffing");
        end
        ended = 1;
      end
    end
  endtask

  task automatic send(input logic [7:0] value);
    loader_byte = value;
    tick();
  endtask

  task automatic access_half(input bit write_access, input logic [5:0] address,
                             input logic [15:0] value, output logic [15:0] response);
    logic [22:0] command_word;
    int waited;
    command_word = {write_access, address, value};
    uio_in[4:2] = 0;
    tick();
    uio_in[2] = 1;
    for (int i = 22; i >= 0; i--) begin
      uio_in[4] = command_word[i];
      uio_in[3] = 1;
      if (i == request_bit) producer_request = 1;
      tick();
    end
    request_bit = -1;
    uio_in[3] = 0;
    check(uio_out[5] === 1'b0, "SRAM latency bypass");
    waited = 0;
    while (uio_out[5] !== 1'b1 && waited < 64) begin tick(); waited++; end
    check(uio_out[5] === 1'b1 && waited >= 4, "synchronous SRAM response deadline");
    if (monitoring && waited > 4) delayed_responses++;
    for (int i = 15; i >= 0; i--) begin
      response[i] = uio_out[6];
      uio_in[3] = 1;
      tick();
      check(uio_out[5] === 1'b1, "DONE dropped during response");
    end
    uio_in[4:2] = 0;
    tick();
    check(uio_out[5] === 1'b0 && (^response) !== 1'bx, "invalid serial response");
    if (write_access) check(response === value, "serial SRAM write-through mismatch");
  endtask

  task automatic write_word(input logic [4:0] address, input logic [31:0] value);
    logic [15:0] response;
    access_half(1, {address, 1'b0}, value[15:0], response);
    access_half(1, {address, 1'b1}, value[31:16], response);
  endtask

  task automatic read_word(input logic [4:0] address, output logic [31:0] value);
    access_half(0, {address, 1'b0}, 0, value[15:0]);
    access_half(0, {address, 1'b1}, 0, value[31:16]);
  endtask

  task automatic load_feeder;
    monitoring = 0;
    loading = 1;
    producer_request = 0;
    abort = 0;
    rst_n = 0;
    uio_in = 1;
    send(8'hff);
    rst_n = 1;
    tick();
    send(8'h30);
    check(uio_oe === 8'he2, "loader serial host enable");
    send(0);
    for (int i = 0; i < 64; i++) begin
      send(program_image[i][15:8]);
      send(program_image[i][7:0]);
    end
    // Do not let the last image byte (00) become a new loader command.
    loader_byte = 8'hff;
    for (int i = 0; i < 4; i++) write_word(5'(i), 0);
    write_word(4, 32'hcafebabe);
    loading = 0;
    abort = mode == 5;
    uio_in = 0;
    first_cycle = -1;
    last_cycle = -1;
    se0_clocks = 0;
    final_j_clocks = 0;
    longest_hold = 0;
    held_clocks = 0;
    previous_pins = 0;
    ended = 0;
    monitoring = 1;
    if (mode == 5) begin
      for (int i = 0; i < 256 && !feedback[1]; i++) tick();
      check(feedback[3:0] === 4'ha && usb_oe === 1'b0, "preasserted abort did not cancel START");
    end else begin
      for (int i = 0; i < 256 && !feedback[0]; i++) tick();
      check(feedback[0] === 1'b1 && usb_oe === 1'b0,
            $sformatf("START did not arm without drive: output=%02h feedback=%02h", uo_out, feedback));
    end
    if (mode == 3) begin
      abort = 1;
      repeat (100) tick();
      check(feedback[3:0] === 4'ha && usb_oe === 1'b0, "armed cancellation");
    end
  endtask

  task automatic run_packet;
    logic [15:0] accepted;
    logic [31:0] status, guard_word;
    int deadline;
    load_feeder();
    for (int record_index = 0; record_index < record_count; record_index++) begin
      write_word(0, records[record_index][0]);
      write_word(1, records[record_index][1]);
      // Sweep a real producer request over the serial command, so the CPU's
      // staging loads/stores can collide with a host grant instead of always
      // beginning at one accidentally contention-free phase.
      request_bit = (case_index + record_index) % 23;
      accepted = 0;
      deadline = cycles + 4000;
      while (accepted != 16'(record_index + 1) && cycles < deadline)
        access_half(0, 4, 0, accepted);
      check(accepted === 16'(record_index + 1), "CPU failed to acknowledge staged record");
      if (record_index == 0) begin
        // Keep request high beyond a complete poll: acceptance may happen only once.
        access_half(0, 4, 0, accepted);
        check(accepted === 16'd1, "held request replayed a record");
      end
      producer_request = 0;
      if (record_index == 0 && (mode == 1 || mode == 4)) begin
        deadline = cycles + 2000;
        while (!feedback[1] && cycles < deadline) tick();
        check(feedback[2:1] === 2'b11, "starvation must finish with underflow");
      end
    end
    status = 0;
    deadline = cycles + 4000;
    while (status == 0 && cycles < deadline) read_word(3, status);
    case (mode)
      0: check(status === 2 && ended, "successful completion status");
      1: check(status === 6 && ended, "underflow completion status");
      2: check(status === 10 && ended, "external abort completion status");
      3, 5: check(status === 10 && first_cycle == -1, "prestart abort drove the bus");
      4: check(status === 14 && ended, "combined underflow/abort completion status");
      default: check(0, "unknown mode");
    endcase

    read_word(4, guard_word);
    check(guard_word === 32'hcafebabe, "wrote beyond 16-byte SRAM footprint");
    repeat (128) tick();
    check(usb_oe === 1'b0, "completed output did not release");
    $display("TT case %0d mode %0d: %0d records %0d slots status=%0d first=%0d last=%0d", case_index,
             mode, record_count, slot_count, status, first_cycle, last_cycle);
    $fflush();
  endtask

  initial begin : regression
    string program_path, vectors_path;
    int program_file, vectors_file, ignored, count, value, cases;
        logic [31:0] first_word, second_word;
    check($value$plusargs("PROGRAM=%s", program_path) != 0, "missing PROGRAM");
    check($value$plusargs("VECTORS=%s", vectors_path) != 0, "missing VECTORS");
    program_file = $fopen(program_path, "r");
    check(program_file != 0, "cannot open firmware");
    for (int i = 0; i < 64; i++) program_image[i] = 16'he000;
    count = 0;
    while (!$feof(program_file)) begin
      ignored = $fscanf(program_file, "%h", value);
      if (ignored == 1) begin
        check(count < 64, "IMEM overflow");
        program_image[count] = 16'(value);
        count++;
      end else check($feof(program_file) != 0, "bad instruction");
    end
    $fclose(program_file);
    check(count == 51, "unexpected firmware length");
    vectors_file = $fopen(vectors_path, "r");
    check(vectors_file != 0, "cannot open vectors");
    ignored = $fscanf(vectors_file, "%d", cases);
    check(ignored == 1 && cases > 0, "missing case count");
    for (case_index = 0; case_index < cases; case_index++) begin
      ignored = $fscanf(vectors_file, "%d %d %d", mode, record_count, slot_count);
      check(ignored == 3 && record_count > 0 && record_count <= MAX_RECORDS &&
            slot_count > 0 && slot_count <= MAX_SLOTS, "bad vector header");
      for (int i = 0; i < record_count; i++) begin
        ignored = $fscanf(vectors_file, "%h %h", first_word, second_word);
        check(ignored == 2, "bad record");
        records[i][0] = first_word;
        records[i][1] = second_word;
      end
      for (int i = 0; i < slot_count; i++) begin
        ignored = $fscanf(vectors_file, "%d", value);
        check(ignored == 1 && value >= 0 && value <= 2, "bad sample");
        slots[i] = 2'(value);
      end
      run_packet();
    end
    ignored = $fscanf(vectors_file, "%d", value);
    check(ignored != 1 && $feof(vectors_file) != 0, "trailing vector data");
    $fclose(vectors_file);
    check(delayed_responses > 0, "no real shared-arbiter contention exercised");
    $display("shared-arbiter delayed serial responses: %0d", delayed_responses);
    $display("PASS");
    $finish;
  end
endmodule
