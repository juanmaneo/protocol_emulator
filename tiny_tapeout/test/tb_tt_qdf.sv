// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Production TT pins only: no hierarchical reads, memory preload, force, or alternate DUT.
// Compile with the ASIC br_sram_macro and the synchronous IHP PDK SRAM model.
module tb_tt_qdf;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [7:0] ui_in = '0;
  logic [7:0] uio_in = '0;
  logic [7:0] uo_out;
  logic [7:0] uio_out;
  logic [7:0] uio_oe;

  tt_um_protocol_emulator dut (
      .clk,
      .rst_n,
      .ena(1'b1),
      .ui_in,
      .uo_out,
      .uio_in,
      .uio_out,
      .uio_oe
  );
  always #(1000.0 / 192.0) clk = ~clk;

  logic [15:0] program_image [0:63];
  logic [7:0] packet [0:511];
  int packet_length;
  int cycles = 0;
  int delayed_hosts = 0;
  int frames = 0;
  bit capture = 0;
  bit armed = 0;
  bit active = 0;
  logic [7:0] previous = '0;
  int idle_edge;
  int cs_edge;
  int rise_edge;
  int fall_edge;
  int bits_seen;

  task automatic check(input bit ok, input string message);
    if (!ok) $fatal(1, "FAIL: %s (clock %0d)", message, cycles);
  endtask

  // Every observation is of a production pin after a rising edge. All input changes are
  // between edges; tick is the only clock-waiting task, so the wire monitor cannot miss edges.
  task automatic tick;
    @(posedge clk);
    #1;
    cycles++;
    if (capture) begin
      check(rst_n === 1'b1 && uio_in[0] === 1'b0, "QDF transfer used load or reset");
      check(uio_oe === 8'he2, "host pin directions changed during QDF transfer");
      check(uio_out[1] === 1'b0, "QDF CPU trapped");
      check(uo_out[7:3] === 5'd0, "host traffic collided with QDF output pins");
      check((^uo_out) !== 1'bx, "unknown QDF pins");
      if (!armed && uo_out === 8'h04) begin
        armed = 1;
        idle_edge = cycles;
      end else if (armed) begin
        if (previous[2] && !uo_out[2]) begin
          check(!active, "nested CS assertion");
          check(cycles - idle_edge >= 48, "CS idle shorter than 500 ns at 96 MHz");
          check(uo_out[1:0] === 2'b00, "CS asserted with non-idle SCK/DATA");
          active = 1;
          bits_seen = 0;
          cs_edge = cycles;
          rise_edge = 0;
          fall_edge = 0;
        end
        if (previous[1] && uo_out[1])
          check(previous[0] === uo_out[0], "DATA changed while SCK high");
        if (!previous[1] && uo_out[1]) begin
          check(active && !uo_out[2], "SCK outside a packet");
          check(bits_seen < 8 * packet_length, "too many wire bits");
          check(uo_out[0] === packet[bits_seen / 8][7 - bits_seen % 8],
                $sformatf("wire byte %0d bit %0d differs from packet", bits_seen / 8, bits_seen % 8));
          if (rise_edge == 0)
            check(cycles - cs_edge >= 48, "CS setup too short");
          else check(cycles - fall_edge >= 48, "SCK low phase too short");
          rise_edge = cycles;
          bits_seen++;
        end
        if (previous[1] && !uo_out[1]) begin
          check(cycles - rise_edge >= 48, "SCK high phase too short");
          fall_edge = cycles;
        end
        if (!previous[2] && uo_out[2]) begin
          check(active && uo_out[1:0] === 2'b00, "CS released without idle SCK/DATA");
          check(bits_seen == 8 * packet_length, "CS released before exact byte count");
          check(cycles - fall_edge >= 48, "CS hold too short");
          frames++;
          active = 0;
          idle_edge = cycles;
        end
      end
      previous = uo_out;
    end
  endtask

  task automatic send(input logic [7:0] value);
    ui_in = value;
    tick();
  endtask

  task automatic reset_load;
    capture = 0;
    rst_n = 0;
    uio_in = 8'h01;
    ui_in = 8'hff;
    tick();
    check(uio_oe === 8'hfe, "reset did not restore legacy directions");
    check(uio_out === 8'h00, "reset did not clear PC/trap");
    rst_n = 1;
    tick();
  endtask

  task automatic enable_host;
    send(8'h30);
    check(uio_oe === 8'he2, "30 did not enable host pin directions");
    ui_in = 8'hff; // Loader NOP while serial preload continues.
    uio_in[4:2] = 3'b000;
    tick();
  endtask

  task automatic load_program(input string path);
    int file_handle;
    int count;
    int result;
    logic [15:0] word_value;
    for (int i = 0; i < 64; i++) program_image[i] = 16'he000;
    file_handle = $fopen(path, "r");
    check(file_handle != 0, {"cannot open program ", path});
    count = 0;
    while (!$feof(file_handle)) begin
      result = $fscanf(file_handle, "%h", word_value);
      if (result == 1) begin
        check(count < 64, "program exceeds IMEM");
        program_image[count] = word_value;
        count++;
      end else check($feof(file_handle) != 0, "invalid instruction listing");
    end
    $fclose(file_handle);
    send(8'h00);
    for (int i = 0; i < 64; i++) begin
      send(program_image[i][15:8]);
      send(program_image[i][7:0]);
    end
    ui_in = 8'hff;
  endtask

  task automatic load_config(input logic [175:0] config_word);
    send(8'h10);
    for (int i = 21; i >= 0; i--) repeat (8) send(config_word[8*i +: 8]);
    ui_in = 8'hff;
  endtask

  task automatic host_start;
    uio_in[4:2] = 3'b000;
    tick(); // A sampled deselect resets the serial client and command framing.
    uio_in[2] = 1;
  endtask

  task automatic host_bit(input logic value);
    uio_in[4] = value;
    uio_in[3] = 1;
    tick();
  endtask

  task automatic host_command(input logic [22:0] command_word, input int count);
    host_start();
    for (int i = 22; i > 22-count; i--) host_bit(command_word[i]);
    uio_in[3] = 0;
  endtask

  task automatic host_finish(output logic [15:0] response);
    int waited;
    waited = 0;
    check(uio_out[5] === 1'b0, "host completed before synchronous SRAM response");
    while (uio_out[5] !== 1'b1 && waited < 12) begin
      tick();
      waited++;
    end
    check(uio_out[5] === 1'b1, "host completion timeout under arbitration");
    check(waited >= 4 && waited <= 7, "host response violated registered SRAM latency/bounded arbitration");
    if (waited > 4) delayed_hosts++;
    response = '0;
    for (int i = 15; i >= 0; i--) begin
      response[i] = uio_out[6]; // MSB is visible BEFORE the shift edge.
      uio_in[3] = 1;
      tick();
      check(uio_out[5] === 1'b1, "done did not hold through response");
    end
    uio_in[4:2] = 3'b000;
    tick();
    check(uio_out[5] === 1'b0, "deselect did not clear done");
  endtask

  task automatic access_half(input bit write_access, input logic [5:0] address,
                             input logic [15:0] value, output logic [15:0] response);
    host_command({write_access, address, value}, 23);
    host_finish(response);
    if (write_access) check(response === value, "write-through response/serial byte order mismatch");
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

  task automatic expect_half(input logic [5:0] address, input logic [15:0] expected);
    logic [15:0] response;
    access_half(0, address, 16'd0, response);
    check(response === expected, $sformatf("SRAM cell %0d is %h, expected %h", address, response, expected));
  endtask

  function automatic logic [15:0] packet_crc(input int length);
    logic [15:0] crc;
    crc = 16'hffff;
    for (int i = 0; i < length; i++) begin
      crc = crc ^ {packet[i], 8'd0};
      for (int j = 0; j < 8; j++) crc = (crc << 1) ^ (crc[15] ? 16'h1021 : 16'd0);
    end
    return crc;
  endfunction

  task automatic vector_packet(input int number);
    logic [375:0] raw;
    case (number)
      1001: begin
        raw = 376'h2f000201e903000000f0d9ce1a1f00000e492a0041434d4520202020fe640f4c2a00dc05000001008d4f05020439b8;
        packet_length = 47;
      end
      1002: begin
        raw = 376'h12000001ea03000000ba740a1b1f0000b05e;
        packet_length = 18;
      end
      1003: begin
        raw = 376'h16000101eb03000000840f461b1f000004432a0097a2;
        packet_length = 22;
      end
      default: $fatal(1, "FAIL: unknown vector");
    endcase
    for (int i = 0; i < packet_length; i++) packet[i] = raw[8*(packet_length-1-i) +: 8];
    check(packet_crc(packet_length-2) === {packet[packet_length-1], packet[packet_length-2]},
          "spec fixture CRC differs");
  endtask

  // Two length-247 unknown-type messages are valid forward-compatible QDF framing. Their
  // varied payload stresses all bits and all 57 refills, without pretending to publish a book.
  task automatic maximum_packet;
    logic [15:0] crc;
    packet_length = 512;
    for (int i = 0; i < 512; i++) packet[i] = 8'(i ^ (i >> 3));
    packet[0] = 0;
    packet[1] = 2;
    packet[2] = 2;
    packet[3] = 1;
    packet[16] = 247;
    packet[17] = 8'h7e;
    packet[263] = 247;
    packet[264] = 8'h7f;
    crc = packet_crc(510);
    packet[510] = crc[7:0];
    packet[511] = crc[15:8];
  endtask

  function automatic logic [31:0] stream_word(input int offset, input int limit);
    logic [31:0] result;
    int count;
    result = '0;
    count = 0;
    for (int i = 0; i < 3; i++) begin
      if (offset + i < limit) begin
        for (int j = 0; j < 8; j++) result[8*i+j] = packet[offset+i][7-j];
        count++;
      end
    end
    if (count != 0) result[8*count] = 1;
    return result;
  endfunction

  task automatic start_capture;
    capture = 1;
    armed = 0;
    active = 0;
    previous = '0;
    uio_in[0] = 0;
    ui_in = 0;
  endtask

  task automatic wait_status(input logic [31:0] expected);
    logic [31:0] status_word;
    int polls;
    polls = 0;
    status_word = 32'hffffffff;
    while (status_word !== expected && polls < 200) begin
      read_word(5'd4, status_word);
      check(status_word === 0 || status_word === 1 || status_word === 2, "invalid CPU mailbox status");
      polls++;
    end
    check(status_word === expected, "mailbox handshake timeout");
  endtask

  task automatic preload_test(input int number, input int words);
    logic [31:0] response;
    logic [31:0] expected;
    int before_frames;
    reset_load();
    load_program($sformatf("examples/qdf_%0d.hex", number));
    enable_host();
    vector_packet(number);
    for (int i = 0; i < 32; i++) begin
      expected = i < words ? stream_word(3*i, packet_length) : (32'ha5c30000 | 32'(i));
      write_word(5'(i), expected);
    end
    check(uio_out[7] === 1'b0 && uo_out === 8'h00, "preload released CPU reset");
    before_frames = frames;
    start_capture();
    for (int i = 0; i < 60000 && frames == before_frames; i++) tick();
    check(frames == before_frames+1, "one-shot did not produce one frame");
    // Readback through the host after run proves both CPU halfword order and no hidden writes.
    for (int i = 0; i < 32; i++) begin
      read_word(5'(i), response);
      expected = i < words ? stream_word(3*i, packet_length) : (32'ha5c30000 | 32'(i));
      check(response === expected, "preloaded SRAM changed while serializing");
    end
    repeat (150) tick();
    check(frames == before_frames+1 && uo_out === 8'h04, "one-shot replayed or left idle");
    $display("preload %0d: exact bytes, CRC, edges, retained SRAM", number);
  endtask

  task automatic submit_chunk(input int offset, input bit final_chunk);
    for (int i = 0; i < 3; i++) write_word(5'(i), stream_word(offset+3*i, packet_length));
    write_word(5'd3, final_chunk ? 32'd1 : 32'd0);
    ui_in[7] = 1;
    wait_status(32'd2);
    // A held request cannot replay a submission, even during further host traffic.
    repeat (77) tick();
    ui_in[7] = 0;
    wait_status(32'd1);
  endtask

  task automatic stream_packet;
    int before_frames;
    logic [7:0] paused_pins;
    before_frames = frames;
    wait_status(32'd1);
    for (int offset = 0; offset < packet_length; offset += 9) begin
      if (offset != 0) begin
        paused_pins = uo_out;
        check(paused_pins[2:0] === 3'b000 || paused_pins[2:0] === 3'b001,
              "continuation did not hold CS/SCK low");
        repeat (offset == 9 ? 2100 : 13) begin
          tick();
          check(uo_out === paused_pins, "QDF changed while waiting for refill");
        end
      end
      submit_chunk(offset, offset+9 >= packet_length);
    end
    check(frames == before_frames+1 && !active, "stream packet lost CS or reset CPU during refill");
  endtask

  task automatic streaming_test;
    reset_load();
    load_program("examples/qdf_stream.hex");
    enable_host();
    write_word(5'd4, 32'd0); // Physical SRAM is not zeroed by reset.
    start_capture();
    for (int number = 1001; number <= 1003; number++) begin
      vector_packet(number);
      stream_packet();
    end
    maximum_packet();
    stream_packet();
    $display("live refill: 1001/1002/1003 + 512 bytes, pauses, exact wire and no load/reset");

    // Abandon an active packet using the documented reset/reload recovery, not a hidden hook.
    vector_packet(1001);
    submit_chunk(0, 0);
    check(active && !uo_out[2], "abort fixture never entered a partial packet");
    capture = 0;
    uio_in[0] = 1;
    ui_in = 8'hff;
    tick();
    check(uo_out === 8'h00 && uio_out[1] === 1'b0, "load did not abort/reset CPU");
    write_word(5'd4, 32'd0);
    vector_packet(1002);
    start_capture();
    stream_packet();
    $display("packet abort: load resets CPU; explicit status reinitialization recovers");
  endtask

  task automatic imem_reset_low_byte_test;
    // Trap-word readback is a production output view, not a private IMEM read port.
    for (int last_word = 0; last_word < 2; last_word++) begin
      reset_load();
      send(8'h00);
      for (int address = 0; address < 64; address++) begin
        send(address == (last_word == 0 ? 0 : 63) ? 8'h8e : 8'he0);
        send(address == (last_word == 0 ? 0 : 63) ? 8'h5a : 8'h00);
      end
      send(8'h00);
      if (last_word != 0) repeat (63) begin
        send(8'he0);
        send(8'h00);
      end
      send(8'h8e);
      rst_n = 0;
      send(8'ha5); // Would commit 8EA5 without the global-reset write-enable gate.
      rst_n = 1;
      send(8'hff);
      send(8'h28);
      ui_in = 0;
      uio_in[0] = 0;
      for (int clocks = 0; clocks < 200 && uio_out[1] !== 1'b1; clocks++) tick();
      check(uio_out[1] === 1'b1, "retained IMEM reset fixture did not trap");
      check(uo_out === 8'h5a, "reset on IMEM low-byte edge overwrote a committed instruction");
    end
    $display("IMEM reset: low-byte edge cannot overwrite committed first/last instructions");
  endtask

  task automatic abort_tests;
    logic [15:0] response;
    reset_load();
    enable_host();
    access_half(1, 6'd63, 16'h1234, response);
    access_half(1, 6'd0, 16'habcd, response);
    expect_half(63, 16'h1234);
    expect_half(0, 16'habcd);
    // Every incomplete command length, including a complete address but incomplete data.
    for (int count = 0; count < 23; count++) begin
      host_command({1'b1, 6'd63, 16'hdead}, count);
      uio_in[2] = 0;
      tick();
      expect_half(63, 16'h1234);
    end
    // Complete but ungranted request is cancelled by deselect before the next edge.
    host_command({1'b1, 6'd63, 16'hdead}, 23);
    uio_in[2] = 0;
    tick();
    expect_half(63, 16'h1234);
    // A committed write persists even when its response is abandoned.
    host_command({1'b1, 6'd63, 16'hbeef}, 23);
    tick();
    uio_in[2] = 0;
    tick();
    expect_half(63, 16'hbeef);
    // Reset while pending cancels the request, clears host mode, but does not erase SRAM.
    host_command({1'b1, 6'd63, 16'hdead}, 23);
    rst_n = 0;
    tick();
    check(uio_oe === 8'hfe, "reset did not disable host mode");
    uio_in[4:2] = 0;
    rst_n = 1;
    enable_host();
    expect_half(63, 16'hbeef);
    expect_half(0, 16'habcd);
    // Disable while pending: its grant commits on the disable-command edge. It is not rollback.
    host_command({1'b1, 6'd63, 16'h9876}, 23);
    send(8'h31);
    check(uio_oe === 8'hfe, "31 did not restore legacy directions");
    uio_in[4:2] = 0;
    enable_host();
    expect_half(63, 16'h9876);
    // Keep select/step high after response; response clocks must not execute another command.
    host_command({1'b1, 6'd63, 16'h7654}, 23);
    repeat (8) tick();
    check(uio_out[5] === 1'b1, "host did not finish held-select transaction");
    repeat (48) host_bit(1'b1);
    check(uio_out[5] === 1'b1 && uio_out[6] === 1'b0, "extra response clocks were not harmless zeros");
    uio_in[4:2] = 0;
    tick();
    expect_half(63, 16'h7654);
    $display("serial aborts/reset: partial and ungranted cancelled; committed writes retained");
  endtask

  task automatic abort_edge_tests;
    logic [15:0] response;
    logic [15:0] written;
    // With the CPU held reset, the first edge after bit 23 is the exact SRAM grant edge.
    for (int abort_kind = 0; abort_kind < 3; abort_kind++) begin
      for (int elapsed = 0; elapsed <= 4; elapsed++) begin
        reset_load();
        enable_host();
        access_half(1, 6'd63, 16'h1234, response);
        written = 16'he100 | 16'(16*abort_kind + elapsed);
        host_command({1'b1, 6'd63, written}, 23);
        repeat (elapsed) tick();
        case (abort_kind)
          0: begin
            uio_in[4:2] = 0;
            tick();
            check(uio_out[5] === 1'b0, "deselect left a completed/aborted response asserted");
          end
          1: begin
            rst_n = 0;
            tick();
            check(uio_oe === 8'hfe, "global reset did not revoke host pin ownership");
            uio_in[4:2] = 0;
            rst_n = 1;
            enable_host();
          end
          2: begin
            // Unlike SELECT/reset, mode disable takes effect after this edge's grant.
            send(8'h31);
            check(uio_oe === 8'hfe, "disable did not revoke host pin ownership");
            uio_in[4:2] = 0;
            enable_host();
          end
          default: $fatal(1, "FAIL: invalid abort fixture");
        endcase
        // An immediate new transaction must not consume an abandoned old response.
        expect_half(63, (elapsed == 0 && abort_kind != 2) ? 16'h1234 : written);
      end
    end
    $display("abort edges: SELECT/reset/disable before grant through ready response; no stale response");
  endtask

  task automatic mode_tests;
    logic [22:0] command_word;
    logic [15:0] response;
    reset_load();
    // Configuration payloads, including new header values, must not change host mode.
    load_config({8'h30, 8'h31, 160'd0});
    check(uio_oe === 8'hfe, "configuration payload was interpreted as a host-mode header");
    reset_load();
    // Header values inside an IMEM payload must remain data, not change pin ownership.
    send(8'h00);
    for (int i = 0; i < 64; i++) begin
      program_image[i] = i == 0 ? 16'h8000 : (i == 1 ? 16'h3031 : 16'he000);
      send(program_image[i][15:8]);
      send(program_image[i][7:0]);
      check(uio_oe === 8'hfe, "IMEM payload was interpreted as a host-mode header");
    end
    enable_host();
    access_half(1, 6'd63, 16'hcafe, response);
    command_word = {1'b0, 6'd63, 16'd0};
    host_start();
    for (int i = 22; i >= 0; i--) begin
      if (i == 12) begin
        uio_in[0] = 0;
        ui_in = 8'h31; // Not a loader command while running.
      end
      host_bit(command_word[i]);
      check(uio_oe === 8'he2, "run-mode input disabled host transport");
    end
    uio_in[3] = 0;
    uio_in[0] = 1; // CPU reset must not abort the now-pending host request.
    ui_in = 8'hff;
    host_finish(response);
    check(response === 16'hcafe, "load transition aborted or corrupted host command/response");
    for (int view_index = 2; view_index <= 4; view_index++) begin
      send(8'h20 | 8'(view_index));
      host_command(command_word, 23);
      repeat (8) tick();
      check(uio_out[6:5] === 2'b11, "nonzero host response fixture was not ready");
      check(uo_out === 8'h00, "internal host sideband leaked into a legacy output view");
      uio_in[4:2] = 0;
      tick();
    end
    send(8'h20);
    $display("host modes: load transitions preserve requests; payloads and legacy views isolated");
  endtask

  task automatic loader_retention_test;
    logic [175:0] config_word;
    logic [22:0] command_word;
    logic [15:0] response;
    reset_load();
    send(8'h00);
    repeat (64) begin
      send(8'he0);
      send(8'h00);
    end
    enable_host();
    access_half(1, 6'd61, 16'hcafe, response);
    config_word = '0;
    // Keep ext_out[0]/eTPU start and fabric SRAM go at zero: no competing writer here.
    for (int pin_index = 1; pin_index < 8; pin_index++)
      config_word[132 + 4*pin_index +: 4] = 4'(pin_index+1);
    config_word[15:0] = 16'h3031;
    command_word = {1'b0, 6'd61, 16'd0};
    host_start();
    for (int bit_index = 22; bit_index >= 16; bit_index--) host_bit(command_word[bit_index]);
    uio_in[3] = 0;
    load_config(config_word);
    check(uio_oe === 8'he2, "lane-0 payload changed host mode during a partial command");
    for (int bit_index = 15; bit_index >= 0; bit_index--) host_bit(command_word[bit_index]);
    uio_in[3] = 0;
    host_finish(response);
    check(response === 16'hcafe, "lane-0 configuration corrupted a partial host command");
    send(8'h21);
    uio_in[0] = 0;
    ui_in = 8'ha6;
    tick();
    check(uo_out === 8'ha6, "lane-0 configuration did not activate with host enabled");
    for (int lane = 1; lane < 4; lane++) begin
      uio_in[0] = 1;
      ui_in = 8'hff;
      tick();
      host_command(command_word, 23);
      send(8'h10 | 8'(lane));
      for (int byte_index = 0; byte_index < 22; byte_index++)
        repeat (8) send(byte_index[0] ? 8'h31 : 8'h30);
      ui_in = 8'hff;
      check(uio_oe === 8'he2 && uio_out[5] === 1'b1,
            "ignored configuration lane reset/disabled an in-flight host response");
      response = '0;
      for (int bit_index = 15; bit_index >= 0; bit_index--) begin
        response[bit_index] = uio_out[6];
        uio_in[3] = 1;
        tick();
      end
      check(response === 16'hcafe, "ignored configuration lane corrupted the host response");
      uio_in[4:2] = 0;
      tick();
      // Host enable/disable must preserve both out_sel and the valid lane-0 chain.
      send(8'h31);
      check(uio_oe === 8'hfe, "host disable did not restore PC outputs during reload");
      enable_host();
      uio_in[0] = 0;
      ui_in = 8'h5a;
      tick();
      check(uo_out === 8'h5a, "host/legacy lane command lost retained lane-0 config or view");
      expect_half(61, 16'hcafe);
    end
    // A global reset, unlike load or host commands, must forget the retained configuration.
    reset_load();
    enable_host();
    send(8'h21);
    uio_in[0] = 0;
    ui_in = 8'ha6;
    tick();
    check(uo_out === 8'h00, "global reset reapplied a stale lane-0 configuration");
    expect_half(61, 16'hcafe);
    $display("loader retention: lane 0 survives host/lane 1-3 traffic; global reset forgets config only");
  endtask

  task automatic arbitration_test;
    logic [175:0] config_word;
    logic [22:0] host_word;
    logic [22:0] fabric_word;
    logic [15:0] response;
    logic [31:0] cpu_word;
    int old_delays;
    reset_load();
    // CPU continuously stores/loads word 16, independent of host, eTPU and eFPGA locations.
    send(8'h00);
    for (int i = 0; i < 64; i++) begin
      case (i)
        0: program_image[i] = 16'hc05a;
        1: program_image[i] = 16'hf810;
        2: program_image[i] = 16'hf110;
        3: program_image[i] = 16'h9200;
        4: program_image[i] = 16'h8001;
        default: program_image[i] = 16'he000;
      endcase
      send(program_image[i][15:8]);
      send(program_image[i][7:0]);
    end
    config_word = '0;
    config_word[132 +: 4] = 4'd4; // ext_out[0] <- ui[3]: eTPU start.
    config_word[164 +: 4] = 4'd1; // internal bit_in <- ui[0].
    config_word[168 +: 4] = 4'd2; // internal shift <- ui[1].
    config_word[172 +: 4] = 4'd3; // internal go <- ui[2].
    load_config(config_word);
    enable_host();
    write_word(0, 32'd2);
    write_word(1, 32'd3);
    uio_in[0] = 0;
    ui_in = 0;
    repeat (100) tick();
    check(uo_out === 8'h5a, "CPU did not run memory loop");
    old_delays = delayed_hosts;
    for (int trial = 0; trial < 32; trial++) begin
      host_word = {1'b1, 6'd60, (16'hc300 | 16'(trial))};
      fabric_word = {1'b1, 6'd56, (16'h9a00 | 16'(trial))};
      // The eFPGA sees ui_in one clock late, so each fabric bit leads its host bit by a clock
      // and both go strobes land on the same edge.
      ui_in = {4'd0, 1'b0, 1'b0, 1'b1, fabric_word[22]};
      host_start();
      for (int i = 22; i >= 0; i--) begin
        ui_in = (i == 0) ? 8'd0 : {4'd0, (i == 1), (i == 1), 1'b1, fabric_word[i-1]};
        host_bit(host_word[i]);
      end
      uio_in[3] = 0;
      host_finish(response);
      check(response === (16'hc300 | 16'(trial)), "host response mixed with another client");
      expect_half(60, 16'hc300 | 16'(trial));
      expect_half(56, 16'h9a00 | 16'(trial));
      read_word(2, cpu_word);
      check(cpu_word === 32'd6, "eTPU result lost under host/CPU/fabric contention");
      read_word(16, cpu_word);
      check(cpu_word === 32'h5a && uo_out === 8'h5a, "CPU memory loop corrupted under contention");
      repeat (trial % 7) tick();
    end
    check(delayed_hosts > old_delays, "test never exercised a contended host grant");
    $display("arbitration: CPU + eTPU + eFPGA + host, bounded grants and isolated responses");
  endtask

  initial begin
    imem_reset_low_byte_test();
    abort_tests();
    abort_edge_tests();
    mode_tests();
    loader_retention_test();
    arbitration_test();
    preload_test(1001, 16);
    preload_test(1002, 8);
    preload_test(1003, 8);
    streaming_test();
    check(frames == 8, "wrong total completed frame count");
    $display("PASS");
    $finish;
  end

  initial begin
    #20000000;
    $fatal(1, "FAIL: integration test watchdog");
  end
endmodule
