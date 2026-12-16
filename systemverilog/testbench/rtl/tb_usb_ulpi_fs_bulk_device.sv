// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_usb_ulpi_fs_bulk_device #(
    parameter int MAX_PACKET_BYTES = 8,
    parameter int SYS_HALF = 7
);
  logic sys_clk = 1'b0;
  logic phy_clk = 1'b0;
  initial forever #(SYS_HALF) sys_clk = !sys_clk;
  initial begin #2; forever #5 phy_clk = !phy_clk; end
  logic rst_n = 1'b0;
  logic [7:0] ulpi_data_i = 8'h00;
  logic ulpi_dir = 1'b0;
  logic ulpi_nxt = 1'b0;
  logic [7:0] ulpi_data_o;
  logic ulpi_data_oe;
  logic ulpi_stp;
  logic sys_phy_ready;
  logic [1:0] sys_phy_error;
  logic [2:0] sys_fault;
  logic sys_cfg_valid = 1'b0;
  logic sys_cfg_ready;
  logic [10:0] sys_cfg_data = 11'b0;
  logic sys_cfg_done_valid;
  logic sys_cfg_done_ready = 1'b1;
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
  int last_eop_edge = 0;
  logic held_valid = 1'b0;
  logic [9:0] held_word = 10'b0;
  logic forbid_publication = 1'b0;
  logic forbid_tx = 1'b0;
`ifdef ULPI_NETLIST
  usb_ulpi_fs_bulk_device dut (
`else
  usb_ulpi_fs_bulk_device #(.MAX_PACKET_BYTES(MAX_PACKET_BYTES), .CONFIG_TIMEOUT_CYCLES(256)) dut (
`endif
      .sys_clk, .phy_clk, .rst_n, .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o, .ulpi_data_oe, .ulpi_stp, .sys_phy_ready, .sys_phy_error, .sys_fault,
      .sys_cfg_valid, .sys_cfg_ready, .sys_cfg_data, .sys_cfg_done_valid, .sys_cfg_done_ready,
      .sys_in_valid, .sys_in_ready, .sys_in_data, .sys_in_last, .sys_in_empty,
      .sys_in_result_valid, .sys_in_result_ready, .sys_in_result_error,
      .sys_out_valid, .sys_out_ready, .sys_out_data, .sys_out_last, .sys_out_empty,
      .phy_tx_active, .phy_rx_cmd_valid, .phy_rx_cmd
  );
  initial begin #4000000; $fatal(1, "FAIL: bulk device simulation deadline"); end
  initial forever begin
    @(posedge sys_clk);
    $display("TRACE sys %b %b %b %b %b %b %b %b %b %03x", rst_n, sys_phy_ready,
             sys_phy_error, sys_fault, sys_cfg_ready, sys_cfg_done_valid, sys_in_ready,
             sys_in_result_valid, sys_in_result_error, {sys_out_valid, sys_out_empty, sys_out_last, sys_out_data});
    if (rst_n) begin
      if (forbid_publication && sys_out_valid) $fatal(1, "FAIL: published before CRC/EOP validation");
      if (held_valid && (!sys_out_valid || {sys_out_empty, sys_out_last, sys_out_data} !== held_word))
        $fatal(1, "FAIL: changed output under application backpressure");
      if (sys_out_valid && sys_out_ready) begin
        if (consumed >= written || {sys_out_empty, sys_out_last, sys_out_data} !== expected_out[consumed])
          $fatal(1, "FAIL: independent OUT scoreboard at %0d got %03x expected %03x", consumed,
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
    $display("TRACE phy %b %02x %b %b %b %b %02x", rst_n, ulpi_data_o, ulpi_data_oe,
             ulpi_stp, phy_tx_active, phy_rx_cmd_valid, phy_rx_cmd);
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
    sys_cfg_valid = 1'b0;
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
  task automatic configure_phy;
    logic [7:0] cmd;
    logic [7:0] value_byte;
    for (int operation = 0; operation < 4; operation = operation + 1) begin
      case (operation)
        0: begin cmd = 8'h8a; value_byte = 8'h00; end
        1: begin cmd = 8'h84; value_byte = 8'h45; end
        2: begin cmd = 8'hca; value_byte = 8'h00; end
        default: begin cmd = 8'hc4; value_byte = 8'h45; end
      endcase
      wait_bus(cmd);
      repeat (2) @(negedge phy_clk);
      ulpi_nxt = 1'b1;
      @(negedge phy_clk);
      ulpi_nxt = 1'b0;
      if (operation < 2) begin
        if (ulpi_data_o !== value_byte) $fatal(1, "FAIL: wrong PHY configuration");
        @(negedge phy_clk);
        ulpi_nxt = 1'b1;
        @(negedge phy_clk);
        ulpi_nxt = 1'b0;
        if (!ulpi_stp) $fatal(1, "FAIL: missing PHY write STP");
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
    end
    repeat (6) @(negedge sys_clk);
    if (!sys_phy_ready || sys_phy_error != 0) $fatal(1, "FAIL: PHY configuration not ready");
  endtask
  task automatic apply_config(input logic [10:0] settings);
    @(negedge sys_clk);
    sys_cfg_data = settings;
    sys_cfg_valid = 1'b1;
    while (!sys_cfg_ready) @(negedge sys_clk);
    @(negedge sys_clk);
    sys_cfg_valid = 1'b0;
    while (!sys_cfg_done_valid) @(negedge sys_clk);
    @(negedge sys_clk);
  endtask
  task automatic receive_host(input int length, input bit phy_error = 1'b0);
    @(negedge phy_clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h10;
    repeat (2) @(negedge phy_clk);
    for (int index = 0; index < length; index = index + 1) begin
      ulpi_nxt = 1'b1;
      ulpi_data_i = host_packet[index];
      @(negedge phy_clk);
    end
    ulpi_nxt = 1'b0;
    if (phy_error) begin
      ulpi_data_i = 8'h30;
      @(negedge phy_clk);
    end
    ulpi_data_i = 8'h00;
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

  initial begin
    for (int index = 0; index < 80; index = index + 1) payload[index] = 8'hff;
    for (int index = 0; index < 9; index = index + 1) payload[index] = 8'(8'h31 + index);
    if (reference_crc(9) !== 16'hb4c8 || reference_crc(0) !== 16'h0000 ||
        reference_token_crc(11'h000) !== 5'h02)
      $fatal(1, "FAIL: independent published USB CRC check vectors");
    reset_device();
    configure_phy();
    if (sys_in_ready) $fatal(1, "FAIL: IN enqueue before endpoint configuration");
    apply_config(11'h081);
    data_packet(8'hc3, 3); silent();
    token(8'he1, 7'd2); data_packet(8'hc3, 3); silent();
    token(8'he1, 7'd1, 4'd2); data_packet(8'hc3, 3); silent();
    token(8'he1, 7'd1, 4'd1, 1'b1); data_packet(8'hc3, 3); silent();
    token(8'he1); data_packet(8'hc3, 3, 1'b1); silent();
    if (sys_out_valid) $fatal(1, "FAIL: invalid packet was published");

    expect_out(3);
    token(8'he1);
    forbid_publication = 1'b1;
    data_packet(8'hc3, 3);
    prepare_reply(8'hd2); get_reply();
    repeat (20) @(negedge sys_clk);
    if (!sys_out_valid) $fatal(1, "FAIL: valid OUT not published");
    token(8'he1); data_packet(8'hc3, 3); prepare_reply(8'hd2); get_reply();
    token(8'he1); data_packet(8'h4b, 1); prepare_reply(8'h5a); get_reply();
    // Reconfiguration must not truncate a packet parked across the CDC.
    @(negedge sys_clk);
    sys_cfg_done_ready = 1'b0;
    sys_cfg_data = 11'h481;
    sys_cfg_valid = 1'b1;
    while (!sys_cfg_ready) @(negedge sys_clk);
    @(negedge sys_clk);
    sys_cfg_valid = 1'b0;
    repeat (20) @(negedge sys_clk);
    if (sys_cfg_done_valid || sys_in_ready) $fatal(1, "FAIL: configuration bypassed drain barrier");
    drain_out();
    while (!sys_cfg_done_valid) @(negedge sys_clk);
    sys_cfg_done_ready = 1'b1;
    repeat (3) @(negedge sys_clk);
    expect_out(0);
    token(8'he1); data_packet(8'hc3, 0); prepare_reply(8'hd2); get_reply(); drain_out();
    for (int index = 0; index < 80; index = index + 1) payload[index] = 8'hff;
    expect_out(MAX_PACKET_BYTES);
    token(8'he1); data_packet(8'h4b, MAX_PACKET_BYTES); prepare_reply(8'hd2); get_reply(); drain_out();
    token(8'he1); data_packet(8'h4b, 2, 1'b0, 1'b1); silent();
    token(8'he1); data_packet(8'h4b, MAX_PACKET_BYTES+1); silent();
    token(8'he1); data_packet(8'hcb, 2); silent();
    token(8'he1); token(8'ha5); data_packet(8'h4b, 2); silent();
    token(8'he1); repeat (100) @(negedge phy_clk); data_packet(8'h4b, 2); silent();
    token(8'h2d); data_packet(8'h4b, 2); silent();
    token(8'he1);
    host_packet[0] = 8'hc3; host_packet[1] = 8'h00;
    receive_host(2); silent();
    host_packet[0] = 8'he1;
    receive_host(1); data_packet(8'hc3, 2); silent();
    receive_host(0); silent();
    if (sys_out_valid) $fatal(1, "FAIL: rejected OUT was published");
    if (!sys_fault[0]) $fatal(1, "FAIL: protocol errors not visible");

    apply_config(11'h181);
    token(8'he1); data_packet(8'hc3, 2); prepare_reply(8'h1e); get_reply();
    apply_config(11'h281);
    if (sys_in_ready) $fatal(1, "FAIL: IN enqueue while halted");
    token(8'h69); prepare_reply(8'h1e); get_reply();
    apply_config(11'h081);
    token(8'h69); prepare_reply(8'h5a); get_reply();
    // One staged byte is not a packet. A token during loading must receive NAK.
    @(negedge sys_clk);
    sys_in_valid = 1'b1;
    sys_in_data = payload[0];
    sys_in_last = 1'b0;
    sys_in_empty = 1'b0;
    while (!sys_in_ready) @(negedge sys_clk);
    @(negedge sys_clk);
    sys_in_valid = 1'b0;
    while (!sys_in_ready) @(negedge sys_clk);
    token(8'h69); prepare_reply(8'h5a); get_reply();
    load_in(2);
    token(8'h69); prepare_reply(8'hc3, 3); get_reply(6);
    if (sys_in_result_valid) $fatal(1, "FAIL: IN completion before host ACK");
    token(8'h69); prepare_reply(8'hc3, 3); get_reply(6);
    host_ack(1'b1);
    if (sys_in_result_valid) $fatal(1, "FAIL: malformed host ACK committed IN");
    token(8'h69); prepare_reply(8'hc3, 3); get_reply(6);
    host_ack(); result_event(1'b0);
    token(8'h69); prepare_reply(8'h5a); get_reply();
    load_in(0);
    token(8'h69); prepare_reply(8'h4b, 0); get_reply(3);
    token(8'ha5); host_ack();
    if (sys_in_result_valid) $fatal(1, "FAIL: unrelated transaction did not invalidate ACK");
    token(8'h69); prepare_reply(8'h4b, 0); get_reply(3);
    repeat (4100) @(negedge phy_clk);
    host_ack();
    if (sys_in_result_valid) $fatal(1, "FAIL: stale ACK committed IN");
    token(8'h69); prepare_reply(8'h4b, 0); get_reply(3);
    host_ack(); result_event(1'b0);
    load_in(MAX_PACKET_BYTES+1); result_event(1'b1);
    token(8'h69); prepare_reply(8'h5a); get_reply();
    if (!sys_fault[2]) $fatal(1, "FAIL: invalid application length not visible");
    load_in(MAX_PACKET_BYTES);
    token(8'h69); prepare_reply(8'hc3, MAX_PACKET_BYTES); get_reply(MAX_PACKET_BYTES+3);
    host_ack(); result_event(1'b0);
    // Halting OUT must preserve the outstanding IN DATA1 sequence.
    apply_config(11'h181);
    load_in(2);
    token(8'h69);
    wait_bus(8'h4b);
    // A new receive transaction preempts the unaccepted IN command. It must
    // not acknowledge or retire the saved payload or advance DATA1.
    token(8'ha5);
    silent();
    if (sys_in_result_valid) $fatal(1, "FAIL: preempted IN was completed");
    token(8'h69); prepare_reply(8'h4b, 2); get_reply(5);
    host_ack(); result_event(1'b0);
    apply_config(11'h281);
    expect_out(1);
    token(8'he1); data_packet(8'hc3, 1); prepare_reply(8'hd2); get_reply(); drain_out();
    // Clearing IN halt resets IN only; OUT must still expect DATA1.
    apply_config(11'h081);
    expect_out(1);
    token(8'he1); data_packet(8'h4b, 1); prepare_reply(8'hd2); get_reply(); drain_out();

    // Expiry cannot replace a stalled command; terminate with the existing
    // frontend's documented FS abort only after the outstanding byte is taken.
    expect_out(2);
    token(8'he1); data_packet(8'hc3, 2);
    wait_bus(8'h42);
    repeat (40) begin
      @(negedge phy_clk);
      if (ulpi_data_o !== 8'h42 || ulpi_stp) $fatal(1, "FAIL: expiry changed outstanding command");
    end
    ulpi_nxt = 1'b1;
    @(negedge phy_clk);
    if (!ulpi_stp || ulpi_data_o !== 8'hff) $fatal(1, "FAIL: missing late-NXT FS abort");
    ulpi_nxt = 1'b0;
    repeat (8) @(negedge phy_clk);
    token(8'he1); data_packet(8'hc3, 2); prepare_reply(8'hd2); get_reply();
    drain_out();
    if (!sys_fault[1]) $fatal(1, "FAIL: response deadline not visible");

    // Common reset discards both directions, stale ACK state and fault status.
    load_in(2);
    token(8'h69); prepare_reply(8'hc3, 2); get_reply(5);
    reset_device(); configure_phy(); apply_config(11'h081);
    host_ack();
    if (sys_in_result_valid || sys_out_valid || sys_fault != 0) $fatal(1, "FAIL: reset leaked state");
    token(8'h69); prepare_reply(8'h5a); get_reply();
    apply_config(11'h087);
    token(8'h69); silent();
    token(8'h69, 7'd7); prepare_reply(8'h5a); get_reply();
    apply_config(11'h001);
    token(8'h69); silent();
    apply_config(11'h080);
    if (sys_in_ready) $fatal(1, "FAIL: IN enqueue enabled at address zero");
    token(8'h69, 7'd0); silent();
    if (consumed != written) $fatal(1, "FAIL: incomplete OUT scoreboard");
    $display("COUNTS size=%0d out=%0d replies=%0d results=%0d", MAX_PACKET_BYTES, consumed,
             checked_replies, checked_results);
    $display("PASS");
    $finish;
  end
endmodule
