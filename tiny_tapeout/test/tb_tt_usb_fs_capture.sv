// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Production TT pins only. File I/O supplies stimulus and observes serial-host responses,
// never DUT memory/registers. The synchronous IHP SRAM model is supplied by the runner.
module tb_tt_usb_fs_capture;
  localparam int CAPTURE_SLOTS = 90;
  localparam int MAX_SLOTS = 256;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [7:0] ui_in = '0;
  logic [7:0] uio_in = '0;
  wire [7:0] uo_out;
  wire [7:0] uio_out;
  wire [7:0] uio_oe;

  tt_um_protocol_emulator dut (
      .clk, .rst_n, .ena(1'b1), .ui_in, .uo_out, .uio_in, .uio_out, .uio_oe
  );
  always #(1000.0 / 192.0) clk = ~clk;

  logic [15:0] program_image [0:63];
  logic [1:0] slots [0:MAX_SLOTS-1];
  logic [31:0] captured [0:5];
  int slot_count;
  int phase_probe;
  int wave_clock;
  int case_index;
  int cycles = 0;
  int delayed_responses = 0;
  bit running = 0;
  bit armed = 0;
  bit wave_active = 0;

  task automatic check(input bit ok, input string message);
    if (!ok) $fatal(1, "FAIL: case %0d clock %0d: %s", case_index, cycles, message);
  endtask

  // Host transactions and waveform driving share this clock routine: serial polling cannot
  // stretch any USB bit cell, and the hostile phase probe differs on every non-sample clock.
  task automatic tick;
    logic [1:0] pins;
    @(negedge clk);
    if (wave_active) begin
      pins = (wave_clock / 8 < slot_count) ? slots[wave_clock / 8] : 2'b01;
      if (phase_probe != 0 && wave_clock % 8 != 4 && wave_clock != 0) pins = pins ^ 2'b11;
      ui_in = {6'(wave_clock % 64), pins};
    end
    @(posedge clk);
    #1;
    cycles++;
    if (running) begin
      check(uio_oe === 8'he2, "serial host changed pin directions");
      check(uio_out[1] === 1'b0, "CPU trapped");
      if (armed) check(uo_out === 8'h80, "CPU changed the armed output or drove USB pins");
    end
    if (wave_active) wave_clock++;
  endtask

  task automatic send(input logic [7:0] value);
    ui_in = value;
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
      tick();
    end
    uio_in[3] = 0;
    check(uio_out[5] === 1'b0, "host bypassed synchronous SRAM latency");
    waited = 0;
    while (uio_out[5] !== 1'b1 && waited < 16) begin
      tick();
      waited++;
    end
    check(uio_out[5] === 1'b1, "serial SRAM response timed out");
    check(waited >= 4, "serial SRAM responded before registered read completed");
    if (running && waited > 4) delayed_responses++;
    for (int i = 15; i >= 0; i--) begin
      response[i] = uio_out[6];
      uio_in[3] = 1;
      tick();
      check(uio_out[5] === 1'b1, "DONE dropped during response");
    end
    uio_in[4:2] = 0;
    tick();
    check(uio_out[5] === 1'b0, "deselect did not clear DONE");
    check((^response) !== 1'bx, "serial SRAM returned unknown bits");
    if (write_access) check(response === value, "serial SRAM write-through mismatch");
  endtask

  task automatic write_word(input logic [4:0] address, input logic [31:0] value);
    logic [15:0] response;
    access_half(1, {address, 1'b0}, value[15:0], response);
    access_half(1, {address, 1'b1}, value[31:16], response);
  endtask

  task automatic read_word(input logic [4:0] address, output logic [31:0] value);
    access_half(0, {address, 1'b0}, 16'd0, value[15:0]);
    access_half(0, {address, 1'b1}, 16'd0, value[31:16]);
  endtask

  task automatic load_receiver;
    running = 0;
    armed = 0;
    wave_active = 0;
    rst_n = 0;
    uio_in = 1;
    ui_in = 8'hff;
    tick();
    check(uio_oe === 8'hfe, "reset did not restore legacy loader pin directions");
    rst_n = 1;
    tick();
    send(8'h30);
    check(uio_oe === 8'he2, "loader did not enable serial SRAM host");
    send(8'h00);
    for (int i = 0; i < 64; i++) begin
      send(program_image[i][15:8]);
      send(program_image[i][7:0]);
    end
    ui_in = 8'hff;
    for (int i = 0; i < 6; i++) write_word(5'(i), 32'hfeedbeef);
    write_word(6, 0);
    write_word(7, 32'hcafebabe);
    uio_in = 0;
    ui_in = 1;
    running = 1;
    for (int i = 0; i < 128 && uo_out !== 8'h80; i++) tick();
    check(uo_out === 8'h80, "receiver did not arm");
    armed = 1;
    repeat (8) tick();
  endtask

  task automatic run_capture(input int results_file);
    logic [31:0] status;
    logic [31:0] expected_word;
    logic [31:0] retained;
    logic [1:0] expected_pins;
    int slot_index;
    load_receiver();
    read_word(6, status);
    check(status === 0, "idle published a capture");
    wave_clock = 0;
    wave_active = 1;
    // Polling uses the real shared-SRAM arbiter while tick continues to drive the bus.
    status = 0;
    // Read during sampling, then sweep a request over the first publication stores.
    read_word(6, status);
    check(status === 0, "capture completed during the initial sampling slots");
    while (wave_clock < 690 + case_index % 21) tick();
    while (status !== 3 && wave_clock < 3000) read_word(6, status);
    check(status === 3, "bounded capture was not published");
    check(wave_clock >= CAPTURE_SLOTS * 8, "capture was published before the last sample");
    for (int i = 0; i < 6; i++) begin
      read_word(5'(i), retained);
            captured[i] = retained;
      expected_word = 0;
      for (int j = 0; j < 15; j++) begin
        slot_index = i * 15 + j;
        expected_pins = (slot_index < slot_count) ? slots[slot_index] : 2'b01;
        expected_word = (expected_word << 2) | {29'd0, expected_pins, 1'b0};
      end
      check(captured[i] === expected_word,
            $sformatf("word %0d: got %08h expected %08h; sampling grid/packing mismatch",
                      i, captured[i], expected_word));
    end
    // Keep driving beyond both the fixed window and an overlong input packet.
    while (wave_clock < slot_count * 8 + 800) tick();
    wave_active = 0;
    ui_in = 1;
    for (int i = 0; i < 6; i++) begin
      read_word(5'(i), retained);
      check(retained === captured[i], "one-shot capture wrapped or rearmed");
    end
    read_word(7, retained);
    check(retained === 32'hcafebabe, "capture wrote beyond its mailbox");
    $fwrite(results_file, "%0d", case_index);
    for (int i = 0; i < 6; i++) $fwrite(results_file, " %08h", captured[i]);
    $fwrite(results_file, "\n");
    $display("CAPTURE %0d: %0d input slots, phase_probe=%0d", case_index, slot_count, phase_probe);
  endtask

  initial begin : regression
    string vector_path;
    string result_path;
    string program_path;
    int vector_file;
    int result_file;
    int program_file;
    int count;
    int value;
    int ignored;
    int case_count;
    check($value$plusargs("VECTORS=%s", vector_path) != 0, "missing VECTORS");
    check($value$plusargs("RESULTS=%s", result_path) != 0, "missing RESULTS");
    check($value$plusargs("PROGRAM=%s", program_path) != 0, "missing PROGRAM");
        program_file = $fopen(program_path, "r");
    check(program_file != 0, "cannot open receiver firmware");
    for (int i = 0; i < 64; i++) program_image[i] = 16'he000;
    count = 0;
    while (!$feof(program_file)) begin
      ignored = $fscanf(program_file, "%h", value);
      if (ignored == 1) begin
        check(count < 64, "firmware exceeds IMEM");
        program_image[count] = 16'(value);
        count++;
      end else check($feof(program_file) != 0, "malformed firmware listing");
    end
    $fclose(program_file);
    check(count == 63, "unexpected receiver image length");
    vector_file = $fopen(vector_path, "r");
    result_file = $fopen(result_path, "w");
    check(vector_file != 0 && result_file != 0, "cannot open vector/result files");
    ignored = $fscanf(vector_file, "%d", case_count);
    check(ignored == 1 && case_count > 0, "missing case count");
    for (case_index = 0; case_index < case_count; case_index++) begin
      ignored = $fscanf(vector_file, "%d %d", slot_count, phase_probe);
      check(ignored == 2 && slot_count > 0 && slot_count <= MAX_SLOTS, "invalid vector header");
      check(phase_probe == 0 || phase_probe == 1, "invalid phase probe flag");
      for (int i = 0; i < slot_count; i++) begin
        ignored = $fscanf(vector_file, "%d", value);
        check(ignored == 1 && value >= 0 && value <= 3, "invalid pin sample");
        slots[i] = 2'(value);
      end
      check(slots[0] === 2'b10, "vector must start with K");
      run_capture(result_file);
    end
    ignored = $fscanf(vector_file, "%d", value);
    check(ignored != 1 && $feof(vector_file) != 0, "unexpected trailing vector data");
    $fclose(vector_file);
    $fclose(result_file);
    check(delayed_responses > 0, "serial host never contended with CPU SRAM publication");
    $display("serial responses delayed by CPU arbitration: %0d", delayed_responses);
    $display("PASS");
    $finish;
  end

  initial begin
    #50000000;
    $fatal(1, "FAIL: USB capture test timed out");
  end
endmodule
