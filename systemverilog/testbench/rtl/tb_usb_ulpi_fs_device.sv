// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_usb_ulpi_fs_device #(
    parameter int MAX_PACKET_BYTES = 8,
    parameter int SYS_HALF = 7,
    parameter int RESET_SE0_CYCLES = 60000
);
  logic sys_clk = 1'b0;
  logic phy_clk = 1'b0;
  initial forever #(SYS_HALF) sys_clk = !sys_clk;
  initial begin #2; forever #5 phy_clk = !phy_clk; end
  logic rst_n = 1'b0;
  logic sys_attach = 1'b0;
  logic [7:0] ulpi_data_i = 8'h00;
  logic ulpi_dir = 1'b0;
  logic ulpi_nxt = 1'b0;
  logic [7:0] ulpi_data_o;
  logic ulpi_data_oe;
  logic ulpi_stp;
  logic sys_phy_ready;
  logic [1:0] sys_phy_error;
  logic sys_attached;
  logic sys_bus_reset;
  logic sys_configured;
  logic [6:0] sys_address;
  logic [1:0] sys_halt;
  logic sys_online;
  logic sys_session_reset;
  logic [2:0] sys_fault;
  logic sys_in_valid = 1'b0;
  logic sys_in_ready;
  logic [7:0] sys_in_data = 8'h00;
  logic sys_in_last = 1'b0;
  logic sys_in_empty = 1'b0;
  logic sys_in_result_valid;
  logic sys_in_result_ready = 1'b0;
  logic sys_in_result_error;
  logic sys_out_valid;
  logic sys_out_ready = 1'b0;
  logic [7:0] sys_out_data;
  logic sys_out_last;
  logic sys_out_empty;
  logic phy_tx_active;
  logic phy_rx_cmd_valid;
  logic [7:0] phy_rx_cmd;
  logic [7:0] payload [80];
  logic [7:0] host_packet [80];
  logic [7:0] reply_packet [80];
  logic [9:0] expected_out [512];
  int written = 0;
  int consumed = 0;
  int checked_replies = 0;
  int checked_results = 0;
  int phy_edges = 0;
  int sys_edges = 0;
  int last_eop_edge = 0;
  int reset_events = 0;
  logic held_valid = 1'b0;
  logic [9:0] held_word = 10'b0;
  logic forbid_publication = 1'b0;
  logic forbid_tx = 1'b0;
  logic long_reset = 1'b0;
  logic [6:0] host_address = 7'd0;
`ifdef ULPI_NETLIST
  usb_ulpi_fs_device dut (
`else
  usb_ulpi_fs_device #(.MAX_PACKET_BYTES(MAX_PACKET_BYTES), .CONFIG_TIMEOUT_CYCLES(256),
                      .VENDOR_ID(32'h0000cafe), .PRODUCT_ID(1),
                      .RESET_SE0_CYCLES(RESET_SE0_CYCLES)) dut (
`endif
      .sys_clk, .phy_clk, .rst_n, .sys_attach, .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o, .ulpi_data_oe, .ulpi_stp, .sys_phy_ready, .sys_phy_error,
      .sys_attached, .sys_bus_reset, .sys_configured, .sys_address, .sys_halt,
      .sys_online, .sys_session_reset, .sys_fault,
      .sys_in_valid, .sys_in_ready, .sys_in_data, .sys_in_last, .sys_in_empty,
      .sys_in_result_valid, .sys_in_result_ready, .sys_in_result_error,
      .sys_out_valid, .sys_out_ready, .sys_out_data, .sys_out_last, .sys_out_empty,
      .phy_tx_active, .phy_rx_cmd_valid, .phy_rx_cmd
  );
  initial begin #30000000; $fatal(1, "FAIL: device simulation deadline"); end
  initial forever begin
    @(posedge sys_clk);
    sys_edges = sys_edges + 1;
    if (rst_n && (!long_reset || (sys_edges % 1024 == 0)))
      $display("TRACE sys %0d %b %b %b %b %b %02x %b %b %b %b %b %b %b %b %03x", sys_edges, rst_n,
        sys_phy_ready, sys_phy_error, sys_attached, sys_bus_reset, sys_address, sys_configured,
        sys_halt, sys_online, sys_session_reset, sys_fault, sys_in_ready,
        sys_in_result_valid, sys_in_result_error, {sys_out_valid, sys_out_empty, sys_out_last, sys_out_data});
    if (sys_session_reset) reset_events = reset_events + 1;
    if (rst_n && sys_online) begin
      if (forbid_publication && sys_out_valid) $fatal(1, "FAIL: published before CRC/EOP validation");
      if (held_valid && (!sys_out_valid || {sys_out_empty, sys_out_last, sys_out_data} !== held_word))
        $fatal(1, "FAIL: changed output under application backpressure");
      if (sys_out_valid && sys_out_ready) begin
        if (consumed >= written || {sys_out_empty, sys_out_last, sys_out_data} !== expected_out[consumed])
          $fatal(1, "FAIL: OUT scoreboard %0d got %03x expected %03x", consumed,
                 {sys_out_empty, sys_out_last, sys_out_data}, expected_out[consumed]);
        consumed = consumed + 1;
      end
      held_valid = sys_out_valid && !sys_out_ready;
      held_word = {sys_out_empty, sys_out_last, sys_out_data};
    end else held_valid = 1'b0;
  end
  initial forever begin
    @(posedge phy_clk);
    phy_edges = phy_edges + 1;
    if (rst_n && (!long_reset || (phy_edges % 1024 == 0)))
      $display("TRACE phy %0d %b %02x %b %b %b %b %02x", phy_edges, rst_n, ulpi_data_o,
               ulpi_data_oe, ulpi_stp, phy_tx_active, phy_rx_cmd_valid, phy_rx_cmd);
    if ((!rst_n || ulpi_dir) && (ulpi_data_oe || ulpi_stp))
      $fatal(1, "FAIL: driving during reset or PHY ownership");
    if (forbid_tx && (phy_tx_active || ulpi_stp)) $fatal(1, "FAIL: unexpected automatic response");
  end
  // Independent MSB-first polynomial division, not the RTL reflected recurrence.
  // The standard check string is asserted below before any stimulus is sent.
  function automatic logic [15:0] reference_crc(input int length);
    logic [15:0] polynomial_state;
    logic [15:0] result_bits;
    logic feedback;
    polynomial_state = 16'hffff;
    for (int byte_index = 0; byte_index < length; byte_index = byte_index + 1)
      for (int bit_index = 0; bit_index < 8; bit_index = bit_index + 1) begin
        feedback = polynomial_state[15] ^ payload[byte_index][bit_index];
        polynomial_state = {polynomial_state[14:0], 1'b0};
        if (feedback) polynomial_state = polynomial_state ^ 16'h8005;
      end
    for (int bit_index = 0; bit_index < 16; bit_index = bit_index + 1)
      result_bits[bit_index] = !polynomial_state[15-bit_index];
    return result_bits;
  endfunction
  function automatic logic [4:0] reference_token_crc(input logic [10:0] token_bits);
    logic [4:0] polynomial_state;
    logic [4:0] result_bits;
    logic feedback;
    polynomial_state = 5'h1f;
    for (int bit_index = 0; bit_index < 11; bit_index = bit_index + 1) begin
      feedback = polynomial_state[4] ^ token_bits[bit_index];
      polynomial_state = {polynomial_state[3:0], 1'b0};
      if (feedback) polynomial_state = polynomial_state ^ 5'h05;
    end
    for (int bit_index = 0; bit_index < 5; bit_index = bit_index + 1)
      result_bits[bit_index] = !polynomial_state[4-bit_index];
    return result_bits;
  endfunction
  task automatic reset_device;
    @(negedge sys_clk);
    rst_n = 1'b0;
    sys_in_valid = 1'b0;
    sys_out_ready = 1'b0;
    sys_in_result_ready = 1'b0;
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    forbid_tx = 1'b0;
    forbid_publication = 1'b0;
    repeat (5) @(negedge sys_clk);
    repeat (5) @(negedge phy_clk);
    rst_n = 1'b1;
  endtask
  task automatic wait_bus(input logic [7:0] wanted);
    int count;
    count = 0;
    while ((!ulpi_data_oe || ulpi_data_o != wanted) && count < 300) begin
      @(negedge phy_clk);
      count = count + 1;
    end
    if (!ulpi_data_oe || ulpi_data_o !== wanted) $fatal(1, "FAIL: missing ULPI byte %02x", wanted);
  endtask
  task automatic receive_host(input int length, input bit phy_error = 1'b0);
    @(negedge phy_clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h1d;
    repeat (2) @(negedge phy_clk);
    for (int index = 0; index < length; index = index + 1) begin
      ulpi_nxt = 1'b1;
      ulpi_data_i = host_packet[index];
      @(negedge phy_clk);
    end
    ulpi_nxt = 1'b0;
    if (phy_error) begin
      ulpi_data_i = 8'h3d;
      @(negedge phy_clk);
    end
    ulpi_data_i = 8'h0d;
    @(negedge phy_clk);
    last_eop_edge = phy_edges;
    ulpi_dir = 1'b0;
    forbid_publication = 1'b0;
    @(negedge phy_clk);
  endtask
  task automatic token(input logic [7:0] pid, input logic [6:0] address = 7'd1,
                       input logic [3:0] endpoint = 4'd1, input bit corrupt = 1'b0);
    logic [10:0] bits_value;
    logic [15:0] packed_token;
    bits_value = {endpoint, address};
    packed_token = {reference_token_crc(bits_value), bits_value};
    host_packet[0] = pid;
    host_packet[1] = packed_token[7:0];
    host_packet[2] = packed_token[15:8] ^ (corrupt ? 8'h08 : 8'h00);
    receive_host(3);
  endtask
  task automatic data_packet(input logic [7:0] pid, input int length,
                             input bit corrupt = 1'b0, input bit phy_error = 1'b0);
    logic [15:0] crc;
    crc = reference_crc(length);
    host_packet[0] = pid;
    for (int index = 0; index < length; index = index + 1) host_packet[index+1] = payload[index];
    host_packet[length+1] = crc[7:0] ^ (corrupt ? 8'h01 : 8'h00);
    host_packet[length+2] = crc[15:8];
    receive_host(length+3, phy_error);
  endtask
  task automatic expect_out(input int length);
    if (length == 0) begin
      expected_out[written] = {1'b1, 1'b1, 8'h00};
      written = written + 1;
    end else for (int index = 0; index < length; index = index + 1) begin
      expected_out[written] = {1'b0, index == length-1, payload[index]};
      written = written + 1;
    end
  endtask
  task automatic prepare_reply(input logic [7:0] pid, input int length = -1);
    logic [15:0] crc;
    reply_packet[0] = pid;
    if (length >= 0) begin
      crc = reference_crc(length);
      for (int index = 0; index < length; index = index + 1) reply_packet[index+1] = payload[index];
      reply_packet[length+1] = crc[7:0];
      reply_packet[length+2] = crc[15:8];
    end
  endtask
  task automatic get_reply(input int length = 1);
    logic [7:0] command_byte;
    int clocks_waited;
    command_byte = {4'h4, reply_packet[0][3:0]};
    clocks_waited = 0;
    while ((!ulpi_data_oe || ulpi_data_o != command_byte) && clocks_waited < 35) begin
      @(negedge phy_clk);
      clocks_waited = clocks_waited + 1;
    end
    if (clocks_waited >= 35) $fatal(1, "FAIL: reply start deadline/PID, expected %02x", command_byte);
    if ((phy_edges - last_eop_edge < 10) || (phy_edges - last_eop_edge > 35))
      $fatal(1, "FAIL: ULPI command outside EOP-relative response budget");
    repeat (2) @(negedge phy_clk);
    if (ulpi_data_o !== command_byte) $fatal(1, "FAIL: unstable command during NXT stall");
    ulpi_nxt = 1'b1;
    @(negedge phy_clk);
    for (int index = 1; index < length; index = index + 1) begin
      if (ulpi_stp || ulpi_data_o !== reply_packet[index])
        $fatal(1, "FAIL: reply byte %0d expected %02x got %02x", index, reply_packet[index], ulpi_data_o);
      ulpi_nxt = 1'b0;
      repeat (2) @(negedge phy_clk);
      if (ulpi_data_o !== reply_packet[index]) $fatal(1, "FAIL: unstable data on NXT stall");
      ulpi_nxt = 1'b1;
      @(negedge phy_clk);
    end
    if (!ulpi_stp || ulpi_data_o !== 8'h00) $fatal(1, "FAIL: normal response termination");
    ulpi_nxt = 1'b0;
    repeat (5) @(negedge phy_clk);
    checked_replies = checked_replies + 1;
  endtask
  task automatic silent;
    forbid_tx = 1'b1;
    repeat (50) @(negedge phy_clk);
    forbid_tx = 1'b0;
  endtask
  task automatic drain_out;
    @(negedge sys_clk);
    sys_out_ready = 1'b1;
    while (consumed != written) @(negedge sys_clk);
    repeat (12) @(negedge sys_clk);
    if (sys_out_valid) $fatal(1, "FAIL: duplicate OUT publication");
    sys_out_ready = 1'b0;
  endtask
  task automatic load_in(input int length);
    for (int index = 0; index < ((length == 0) ? 1 : length); index = index + 1) begin
      @(negedge sys_clk);
      sys_in_valid = 1'b1;
      sys_in_data = payload[index];
      sys_in_last = (length == 0) || (index == length-1);
      sys_in_empty = (length == 0);
      while (!sys_in_ready) @(negedge sys_clk);
      @(negedge sys_clk);
      sys_in_valid = 1'b0;
    end
    while (!sys_in_ready) @(negedge sys_clk);
    repeat (6) @(negedge phy_clk);
  endtask
  task automatic host_ack(input bit bad_length = 1'b0);
    host_packet[0] = 8'hd2;
    host_packet[1] = 8'h00;
    receive_host(bad_length ? 2 : 1);
    repeat (8) @(negedge sys_clk);
  endtask
  task automatic result_event(input bit error_value);
    while (!sys_in_result_valid) @(negedge sys_clk);
    repeat (8) begin
      @(negedge sys_clk);
      if (!sys_in_result_valid || sys_in_result_error !== error_value)
        $fatal(1, "FAIL: result stability/status");
    end
    sys_in_result_ready = 1'b1;
    @(negedge sys_clk);
    sys_in_result_ready = 1'b0;
    repeat (8) @(negedge sys_clk);
    checked_results = checked_results + 1;
  endtask


  task automatic register_transfer(input logic [7:0] cmd, input logic [7:0] value_byte,
                                   input bit write_operation);
    wait_bus(cmd);
    repeat (2) @(negedge phy_clk);
    ulpi_nxt = 1'b1;
    @(negedge phy_clk);
    ulpi_nxt = 1'b0;
    if (write_operation) begin
      if (ulpi_data_o !== value_byte) $fatal(1, "FAIL: wrong PHY register write %02x", cmd);
      @(negedge phy_clk);
      ulpi_nxt = 1'b1;
      @(negedge phy_clk);
      ulpi_nxt = 1'b0;
      if (!ulpi_stp) $fatal(1, "FAIL: missing PHY register STP");
      @(negedge phy_clk);
    end else begin
      ulpi_dir = 1'b1;
      @(negedge phy_clk);
      ulpi_data_i = value_byte;
      @(negedge phy_clk);
      ulpi_dir = 1'b0;
      ulpi_data_i = 8'h00;
      @(negedge phy_clk);
    end
  endtask
  task automatic rx_command(input logic [7:0] value_byte);
    @(negedge phy_clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b0;
    ulpi_data_i = value_byte;
    repeat (3) @(negedge phy_clk);
    ulpi_dir = 1'b0;
    repeat (3) @(negedge phy_clk);
  endtask
  task automatic attach_phy;
    rx_command(8'h0d);
    register_transfer(8'h84, 8'h45, 1'b1);
    register_transfer(8'hc4, 8'h45, 1'b0);
    rx_command(8'h0d);
    repeat (15) @(negedge sys_clk);
    if (!sys_attached || !sys_phy_ready || sys_phy_error != 0)
      $fatal(1, "FAIL: device did not attach on valid VBUS");
  endtask
  task automatic setup_request(input logic [7:0] request_type, input logic [7:0] request_code,
                               input logic [15:0] value, input logic [15:0] index_value,
                               input logic [15:0] length);
    token(8'h2d, host_address, 4'd0);
    payload[0] = request_type; payload[1] = request_code;
    payload[2] = value[7:0]; payload[3] = value[15:8];
    payload[4] = index_value[7:0]; payload[5] = index_value[15:8];
    payload[6] = length[7:0]; payload[7] = length[15:8];
    data_packet(8'hc3, 8);
    prepare_reply(8'hd2); get_reply();
  endtask
  task automatic status_in(input bit ack = 1'b1);
    token(8'h69, host_address, 4'd0);
    prepare_reply(8'h4b, 0); get_reply(3);
    if (ack) host_ack();
  endtask
  task automatic status_out;
    token(8'he1, host_address, 4'd0);
    data_packet(8'h4b, 0);
    prepare_reply(8'hd2); get_reply();
  endtask
  task automatic configure_device;
    setup_request(8'h00, 8'd9, 16'd1, 16'd0, 16'd0);
    if (sys_configured) $fatal(1, "FAIL: SET_CONFIGURATION committed before status ACK");
    status_in();
    repeat (30) @(negedge sys_clk);
    if (!sys_configured || !sys_online) $fatal(1, "FAIL: configuration/CDC barrier did not complete");
  endtask
  function automatic logic [7:0] descriptor_expected(input int kind, input int offset);
    case (kind)
      1: case (offset)
        0: return 8'd18; 1: return 8'd1; 3: return 8'd2; 7: return 8'd8;
        8: return 8'hfe; 9: return 8'hca; 10: return 8'd1; 13: return 8'd1;
        17: return 8'd1; default: return 8'd0;
      endcase
      2: case (offset)
        0, 9: return 8'd9; 1: return 8'd2; 2: return 8'd32; 4, 5: return 8'd1;
        7: return 8'h80; 8: return 8'd50; 10: return 8'd4; 13: return 8'd2;
        14: return 8'hff; 18, 25: return 8'd7; 19, 26: return 8'd5;
        20: return 8'h01; 27: return 8'h81; 21, 28: return 8'd2;
        22, 29: return 8'(MAX_PACKET_BYTES); default: return 8'd0;
      endcase
      default: case (offset)
        0: return 8'd4; 1: return 8'd3; 2: return 8'h09; 3: return 8'h04;
        default: return 8'd0;
      endcase
    endcase
  endfunction
  task automatic read_descriptor(input int kind, input int requested, input int available);
    int transferred;
    int amount;
    int total;
    bit toggle;
    total = (requested < available) ? requested : available;
    transferred = 0;
    toggle = 1'b1;
    setup_request(8'h80, 8'd6, 16'(kind << 8), 16'd0, 16'(requested));
    while (transferred < total) begin
      amount = (total-transferred > 8) ? 8 : total-transferred;
      token(8'h69, host_address, 4'd0);
      for (int offset = 0; offset < amount; offset = offset + 1)
        payload[offset] = descriptor_expected(kind, transferred+offset);
      prepare_reply(toggle ? 8'h4b : 8'hc3, amount); get_reply(amount+3);
      host_ack();
      transferred = transferred + amount;
      toggle = !toggle;
    end
    if ((available < requested) && (total % 8 == 0)) begin
      token(8'h69, host_address, 4'd0);
      prepare_reply(toggle ? 8'h4b : 8'hc3, 0); get_reply(3); host_ack();
    end
    status_out();
  endtask
  task automatic read_byte_request(input logic [7:0] request_type, input logic [7:0] request_code,
                                  input logic [15:0] index_value, input logic [7:0] expected_byte,
                                  input int length);
    setup_request(request_type, request_code, 16'd0, index_value, 16'(length));
    token(8'h69, host_address, 4'd0);
    payload[0] = expected_byte; payload[1] = 8'h00;
    prepare_reply(8'h4b, length); get_reply(length+3); host_ack(); status_out();
  endtask
  task automatic expect_stall;
    token(8'h69, host_address, 4'd0);
    prepare_reply(8'h1e); get_reply();
  endtask
  task automatic reject_short_se0(input int samples);
    int events_before;
    logic [6:0] address_before;
    logic configured_before;
    events_before = reset_events;
    address_before = sys_address;
    configured_before = sys_configured;
    @(negedge phy_clk);
    ulpi_dir = 1'b1; ulpi_nxt = 1'b0; ulpi_data_i = 8'h0d;
    repeat (2) @(negedge phy_clk);
    ulpi_data_i = 8'h0c;
    long_reset = 1'b1;
    repeat (samples) begin
      @(negedge phy_clk);
      if (sys_bus_reset !== 1'b0) $fatal(1, "FAIL: reset on subthreshold SE0");
    end
    ulpi_data_i = 8'h0d;
    repeat (3) @(negedge phy_clk);
    ulpi_dir = 1'b0;
    repeat (30) begin
      @(negedge sys_clk);
      if (sys_bus_reset !== 1'b0) $fatal(1, "FAIL: delayed reset on subthreshold SE0");
    end
    long_reset = 1'b0;
    if (reset_events != events_before || sys_address !== address_before || sys_configured !== configured_before)
      $fatal(1, "FAIL: subthreshold SE0 changed the USB session");
    $display("RESET_REJECTED threshold=%0d samples=%0d", RESET_SE0_CYCLES, samples);
  endtask
  task automatic usb_reset(input int reported_se0_cycles = 600000);
    int events_before;
    int detection_limit;
    bit observed_reset;
    events_before = reset_events;
    // Include frontend sampling and the system-domain status/cancellation
    // pipeline, but require qualification well before the host may end reset.
    detection_limit = RESET_SE0_CYCLES + 32 + (8 * SYS_HALF + 9) / 10;
    observed_reset = 1'b0;
    @(negedge phy_clk);
    ulpi_dir = 1'b1; ulpi_nxt = 1'b0; ulpi_data_i = 8'h0d;
    repeat (2) @(negedge phy_clk);
    // DIR is already stable: these are exactly the reported SE0 samples.
    ulpi_data_i = 8'h0c;
    long_reset = 1'b1;
    for (int sample = 1; sample <= reported_se0_cycles; sample = sample + 1) begin
      @(negedge phy_clk);
      if (sample <= 150 && sys_bus_reset !== 1'b0)
        $fatal(1, "FAIL: reset inside 2.5 us EOP/noise exclusion window");
      if (sys_bus_reset && !observed_reset) begin
        observed_reset = 1'b1;
        $display("RESET_QUALIFIED threshold=%0d reported=%0d sample=%0d limit=%0d",
                 RESET_SE0_CYCLES, reported_se0_cycles, sample, detection_limit);
      end
      if (sample >= detection_limit) begin
        if (sys_bus_reset !== 1'b1 || sys_address !== 0 || sys_configured !== 1'b0 || sys_online !== 1'b0)
          $fatal(1, "FAIL: reset not applied/held before minimum host reset ended, sample %0d", sample);
        if (reset_events != events_before + 1)
          $fatal(1, "FAIL: continuous SE0 must issue exactly one session cancellation");
      end
    end
    if (!observed_reset) $fatal(1, "FAIL: host reset ended without qualification");
    ulpi_data_i = 8'h0d;
    repeat (3) @(negedge phy_clk);
    ulpi_dir = 1'b0;
    long_reset = 1'b0;
    repeat (30) @(negedge sys_clk);
    if (sys_bus_reset !== 1'b0 || reset_events != events_before + 1 || !sys_attached)
      $fatal(1, "FAIL: reset release/session notice/attachment");
    if (sys_out_valid || sys_in_result_valid || sys_in_ready)
      $fatal(1, "FAIL: stale application record survived bus reset");
    host_address = 7'd0;
  endtask

  initial begin
    for (int index = 0; index < 80; index = index + 1) payload[index] = 8'hff;
    for (int index = 0; index < 9; index = index + 1) payload[index] = 8'(8'h31 + index);
    if (reference_crc(9) !== 16'hb4c8 || reference_crc(0) !== 16'h0000 || reference_token_crc(11'h000) !== 5'h02)
      $fatal(1, "FAIL: independent USB CRC known-answer vectors");
    reset_device();
    register_transfer(8'h8a, 8'h00, 1'b1);
    register_transfer(8'h84, 8'h41, 1'b1);
    register_transfer(8'h8d, 8'h02, 1'b1);
    register_transfer(8'h90, 8'h02, 1'b1);
    register_transfer(8'hca, 8'h00, 1'b0);
    register_transfer(8'hc4, 8'h41, 1'b0);
    register_transfer(8'hcd, 8'h02, 1'b0);
    register_transfer(8'hd0, 8'h02, 1'b0);
    register_transfer(8'hd3, 8'h00, 1'b0);
    repeat (15) @(negedge sys_clk);
    if (!sys_phy_ready || sys_attached || sys_in_ready) $fatal(1, "FAIL: detached PHY initialization");
    sys_attach = 1'b1;
    repeat (15) @(negedge sys_clk);
    if (sys_attached || ulpi_data_o != 0) $fatal(1, "FAIL: attached without VBUS");
    // Losing VBUS during an owned attach write must not be lost by the
    // register/RxCmd arbiter. Drain/retry its byte, then remove the pullup.
    rx_command(8'h0d);
    wait_bus(8'h84); repeat (2) @(negedge phy_clk);
    ulpi_nxt = 1'b1; @(negedge phy_clk); ulpi_nxt = 1'b0;
    if (ulpi_data_o !== 8'h45) $fatal(1, "FAIL: missing attach write before preemption");
    rx_command(8'h01);
    register_transfer(8'h84, 8'h45, 1'b1);
    register_transfer(8'hc4, 8'h45, 1'b0);
    register_transfer(8'h84, 8'h41, 1'b1);
    register_transfer(8'hc4, 8'h41, 1'b0);
    repeat (15) @(negedge sys_clk);
    if (sys_attached) $fatal(1, "FAIL: VBUS loss during register ownership was ignored");
    attach_phy();
    // EOP/noise up to the spec's 2.5 us exclusion boundary cannot reset.
    reject_short_se0(150);
    read_descriptor(1, 8, 18);
    read_descriptor(1, 64, 18);
    read_descriptor(2, 9, 32);
    read_descriptor(2, 255, 32); // Requires terminating ZLP after four full packets.
    read_descriptor(3, 255, 4);
    // Bad SETUP CRC/length and DATA1 cannot create a deferred request.
    token(8'h2d, host_address, 4'd0);
    data_packet(8'hc3, 8, 1'b1); silent();
    token(8'h2d, host_address, 4'd0);
    data_packet(8'hc3, 7); silent();
    token(8'h2d, host_address, 4'd0);
    data_packet(8'h4b, 8); silent();
    // An unacknowledged data-stage packet must be bit-identical on retry.
    setup_request(8'h80, 8'd6, 16'h0100, 16'd0, 16'd18);
    token(8'h69, host_address, 4'd0);
    for (int offset = 0; offset < 8; offset = offset + 1) payload[offset] = descriptor_expected(1, offset);
    prepare_reply(8'h4b, 8); get_reply(11);
    token(8'h69, host_address, 4'd0);
    prepare_reply(8'h4b, 8); get_reply(11); host_ack();
    // A new SETUP cancels the remaining control-read data stage.
    setup_request(8'h80, 8'd6, 16'h0600, 16'd0, 16'd10); expect_stall();
    setup_request(8'hc0, 8'h55, 16'd0, 16'd0, 16'd1); expect_stall();
    // Fresh SETUP clears a persistent control stall.
    read_byte_request(8'h80, 8'd0, 16'd0, 8'h00, 2);
    setup_request(8'h00, 8'd5, 16'd7, 16'd0, 16'd0);
    status_in(1'b0);
    if (sys_address != 0) $fatal(1, "FAIL: SET_ADDRESS committed without ACK");
    host_ack(1'b1);
    if (sys_address != 0) $fatal(1, "FAIL: malformed status ACK changed address");
    status_in();
    host_address = 7'd7;
    repeat (8) @(negedge sys_clk);
    if (sys_address != 7) $fatal(1, "FAIL: SET_ADDRESS status ACK did not commit");
    token(8'h69, 7'd0, 4'd0); silent();
    read_byte_request(8'h80, 8'd8, 16'd0, 8'h00, 1);
    configure_device();
    read_byte_request(8'h80, 8'd8, 16'd0, 8'h01, 1);
    read_byte_request(8'h81, 8'd10, 16'd0, 8'h00, 1);
    setup_request(8'h00, 8'd9, 16'd2, 16'd0, 16'd0); expect_stall();
    setup_request(8'h01, 8'd11, 16'd1, 16'd0, 16'd0); expect_stall();
    setup_request(8'h82, 8'd0, 16'd0, 16'h0091, 16'd2); expect_stall();
    read_byte_request(8'h82, 8'd0, 16'h0081, 8'h00, 2);
    // CRC errors remain invisible to the application and provoke no ACK.
    payload[0] = 8'hc7; payload[1] = 8'h5a;
    token(8'he1, host_address, 4'd1); data_packet(8'hc3, 2, 1'b1); silent();
    if (sys_out_valid || !sys_fault[0]) $fatal(1, "FAIL: receive CRC rejection/status");
    token(8'he1, host_address, 4'd1); data_packet(8'hc3, 2);
    expect_out(2); prepare_reply(8'hd2); get_reply(); drain_out();
    token(8'he1, host_address, 4'd1); data_packet(8'hc3, 2);
    prepare_reply(8'hd2); get_reply();
    if (sys_out_valid) $fatal(1, "FAIL: duplicate bulk OUT published");
    // A staged IN must not prevent host halt/configuration control requests.
    payload[0] = 8'h35; payload[1] = 8'h8a; load_in(2);
    token(8'h69, host_address, 4'd1); prepare_reply(8'hc3, 2); get_reply(5);
    setup_request(8'h02, 8'd3, 16'd0, 16'h0081, 16'd0); status_in();
    read_byte_request(8'h82, 8'd0, 16'h0081, 8'h01, 2);
    token(8'h69, host_address, 4'd1); prepare_reply(8'h1e); get_reply();
    setup_request(8'h02, 8'd1, 16'd0, 16'h0081, 16'd0); status_in();
    payload[0] = 8'h35; payload[1] = 8'h8a;
    token(8'h69, host_address, 4'd1); prepare_reply(8'hc3, 2); get_reply(5);
    host_ack(); result_event(1'b0);
    // OUT toggle remains DATA1 across IN-only halt/clear.
    payload[0] = 8'hac;
    token(8'he1, host_address, 4'd1); data_packet(8'h4b, 1);
    expect_out(1); prepare_reply(8'hd2); get_reply(); drain_out();
    // Repeated SET_CONFIGURATION cancels unacknowledged IN and resets toggles.
    payload[0] = 8'h11; load_in(1);
    setup_request(8'h00, 8'd9, 16'd1, 16'd0, 16'd0); status_in();
    repeat (30) @(negedge sys_clk);
    if (!sys_online || sys_in_result_valid || sys_out_valid) $fatal(1, "FAIL: configuration cancellation barrier");
    token(8'h69, host_address, 4'd1); prepare_reply(8'h5a); get_reply();
    payload[0] = 8'h72; load_in(1);
    token(8'h69, host_address, 4'd1); prepare_reply(8'hc3, 1); get_reply(4);
    host_ack(); result_event(1'b0);
    for (int offset = 0; offset < MAX_PACKET_BYTES; offset = offset + 1) payload[offset] = 8'(offset ^ 32'ha6);
    token(8'he1, host_address, 4'd1); data_packet(8'hc3, MAX_PACKET_BYTES);
    expect_out(MAX_PACKET_BYTES); prepare_reply(8'hd2); get_reply(); drain_out();
    load_in(MAX_PACKET_BYTES);
    token(8'h69, host_address, 4'd1); prepare_reply(8'h4b, MAX_PACKET_BYTES); get_reply(MAX_PACKET_BYTES+3);
    host_ack(); result_event(1'b0);
    load_in(MAX_PACKET_BYTES+1); result_event(1'b1);
    // SET_INTERFACE alternate zero resets endpoint state without host software assistance.
    setup_request(8'h01, 8'd11, 16'd0, 16'd0, 16'd0); status_in();
    repeat (30) @(negedge sys_clk);
    payload[0] = 8'h69;
    token(8'he1, host_address, 4'd1); data_packet(8'hc3, 1);
    expect_out(1); prepare_reply(8'hd2); get_reply(); drain_out();
    // Start a request with deferred action, then abort it with a new SETUP.
    setup_request(8'h00, 8'd9, 16'd0, 16'd0, 16'd0);
    read_byte_request(8'h80, 8'd8, 16'd0, 8'h01, 1);
    if (!sys_configured) $fatal(1, "FAIL: abandoned request committed");
    setup_request(8'h00, 8'd9, 16'd0, 16'd0, 16'd0); status_in();
    repeat (30) @(negedge sys_clk);
    if (sys_configured || sys_online || sys_in_ready) $fatal(1, "FAIL: deconfiguration was not applied");
    token(8'h69, host_address, 4'd1); silent();
    configure_device();
    // Interrupted intervals must not accumulate into a reset.
    reject_short_se0(RESET_SE0_CYCLES - 1);
    reject_short_se0(RESET_SE0_CYCLES - 1);
    // Reset cancels both an unacknowledged IN and an OUT held in the CDC.
    payload[0] = 8'h44;
    token(8'he1, host_address, 4'd1); data_packet(8'hc3, 1);
    prepare_reply(8'hd2); get_reply();
    repeat (15) @(negedge sys_clk);
    if (!sys_out_valid) $fatal(1, "FAIL: missing OUT before cancellation test");
    payload[0] = 8'h55; load_in(1);
    usb_reset();
    token(8'h69, 7'd7, 4'd0); silent();
    read_descriptor(1, 18, 18);
    setup_request(8'h00, 8'd5, 16'd9, 16'd0, 16'd0); status_in(); host_address = 7'd9;
    configure_device();
    // Abstract six-cycle PHY reporting loss, not measured board latency.
    usb_reset(599994);
    token(8'h69, 7'd9, 4'd0); silent();
    read_descriptor(1, 18, 18);
    setup_request(8'h00, 8'd5, 16'd9, 16'd0, 16'd0); status_in(); host_address = 7'd9;
    configure_device();
    // Deadline after offering an EP0 status packet must preserve the command,
    // abort after late NXT, and leave the deferred address unchanged.
    setup_request(8'h00, 8'd9, 16'd0, 16'd0, 16'd0);
    token(8'h69, host_address, 4'd0); wait_bus(8'h4b);
    repeat (40) begin
      @(negedge phy_clk);
      if (ulpi_data_o !== 8'h4b || ulpi_stp) $fatal(1, "FAIL: deadline corrupted offered EP0 command");
    end
    ulpi_nxt = 1'b1;
    @(negedge phy_clk);
    if (!ulpi_stp || ulpi_data_o !== 8'hff) $fatal(1, "FAIL: late EP0 command not aborted");
    ulpi_nxt = 1'b0;
    repeat (10) @(negedge phy_clk);
    host_ack();
    if (!sys_configured || !sys_fault[1]) $fatal(1, "FAIL: aborted status ACK committed state or lost deadline fault");
    // VBUS loss immediately blocks traffic, then physically clears TermSelect.
    rx_command(8'h01);
    register_transfer(8'h84, 8'h41, 1'b1);
    register_transfer(8'hc4, 8'h41, 1'b0);
    repeat (20) @(negedge sys_clk);
    if (sys_attached || sys_configured || sys_online || sys_address != 0)
      $fatal(1, "FAIL: detach did not clear protocol/application state");
    attach_phy(); host_address = 7'd0;
    read_descriptor(1, 8, 18);
    $display("COUNTS size=%0d out=%0d replies=%0d results=%0d resets=%0d", MAX_PACKET_BYTES,
             consumed, checked_replies, checked_results, reset_events);
    $display("PASS");
    $finish;
  end
endmodule
