// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Public-port tests for the buffered wrapper and its real ULPI frontend.
module tb_usb_ulpi_fs_packet_buffer #(
    parameter int MAX_PACKET_BYTES = 3
);
  localparam realtime HALF_PERIOD = 1000.0 / 120.0;

  logic       clk;
  logic       rst_n = 1'b0;
  logic [7:0] ulpi_data_i = 8'h00;
  logic       ulpi_dir = 1'b0;
  logic       ulpi_nxt = 1'b0;
  logic [7:0] ulpi_data_o;
  logic       ulpi_data_oe;
  logic       ulpi_stp;
  logic       tx_allow = 1'b0;
  logic       tx_abort = 1'b0;
  logic       tx_valid = 1'b0;
  logic       tx_ready;
  logic [7:0] tx_data = 8'h00;
  logic       tx_last = 1'b0;
  logic       tx_active;
  logic       tx_result_valid;
  logic       tx_result_ready = 1'b0;
  logic [2:0] tx_result_status;
  logic       rx_valid;
  logic       rx_ready = 1'b0;
  logic [7:0] rx_data;
  logic       rx_last;
  logic       rx_empty;
  logic [1:0] rx_error;
  logic       rx_overflow;
  logic       rx_overflow_clear = 1'b0;
  logic       rx_cmd_valid;
  logic [7:0] rx_cmd;

  logic [7:0] expected_payload [MAX_PACKET_BYTES];
  logic       no_phy_activity = 1'b0;
  logic       rx_was_stalled = 1'b0;
  logic [11:0] held_rx = '0;
  logic       result_was_stalled = 1'b0;
  logic [2:0] held_result = '0;
  logic       source_was_stalled = 1'b0;
  logic [8:0] held_source = '0;
  int unsigned checked_edges = 0;
  int unsigned accepted_tx_bytes = 0;
  int unsigned accepted_tx_results = 0;
  int unsigned accepted_rx_beats = 0;
  int unsigned accepted_rx_packets = 0;

  initial begin
    clk = 1'b0;
    forever #(HALF_PERIOD) clk = ~clk;
  end

`ifdef ULPI_BUFFER_NETLIST
  usb_ulpi_fs_packet_buffer dut (
`else
  usb_ulpi_fs_packet_buffer #(
      .MAX_PACKET_BYTES(MAX_PACKET_BYTES)
  ) dut (
`endif
      .clk,
      .rst_n,
      .ulpi_data_i,
      .ulpi_dir,
      .ulpi_nxt,
      .ulpi_data_o,
      .ulpi_data_oe,
      .ulpi_stp,
      .tx_allow,
      .tx_abort,
      .tx_valid,
      .tx_ready,
      .tx_data,
      .tx_last,
      .tx_active,
      .tx_result_valid,
      .tx_result_ready,
      .tx_result_status,
      .rx_valid,
      .rx_ready,
      .rx_data,
      .rx_last,
      .rx_empty,
      .rx_error,
      .rx_overflow,
      .rx_overflow_clear,
      .rx_cmd_valid,
      .rx_cmd
  );

  // Check the elastic channels on every edge, including while the PHY is active.
  initial begin
    forever begin
      @(posedge clk);
      checked_edges = checked_edges + 1;
      if (!rst_n) begin
        rx_was_stalled = 1'b0;
        result_was_stalled = 1'b0;
        source_was_stalled = 1'b0;
        if ({ulpi_data_oe, ulpi_stp, tx_ready, tx_active, tx_result_valid,
             rx_valid, rx_overflow, rx_cmd_valid} !== 8'b0) begin
          $fatal(1, "FAIL: reset must gate bus drive and all wrapper indications");
        end
      end else begin
        if (ulpi_dir && ((ulpi_data_oe !== 1'b0) || (ulpi_stp !== 1'b0))) begin
          $fatal(1, "FAIL: PHY ownership must immediately suppress link drive and STP");
        end
        if (ulpi_stp && (ulpi_data_oe !== 1'b1)) begin
          $fatal(1, "FAIL: STP requires link ownership");
        end
        if (no_phy_activity && ((tx_active !== 1'b0) || (ulpi_stp !== 1'b0) ||
                                (ulpi_data_o !== 8'h00))) begin
          $fatal(1, "FAIL: rejected or incomplete TX packet reached the PHY");
        end
        if (rx_was_stalled &&
            ((rx_valid !== 1'b1) || ({rx_data, rx_last, rx_empty, rx_error} !== held_rx))) begin
          $fatal(1, "FAIL: RX output changed while its consumer was stalled");
        end
        if (result_was_stalled &&
            ((tx_result_valid !== 1'b1) || (tx_result_status !== held_result))) begin
          $fatal(1, "FAIL: TX result changed while its consumer was stalled");
        end
        if (source_was_stalled &&
            ((tx_valid !== 1'b1) || ({tx_data, tx_last} !== held_source))) begin
          $fatal(1, "FAIL: test source changed an unaccepted TX offer");
        end
        rx_was_stalled = rx_valid && !rx_ready;
        held_rx = {rx_data, rx_last, rx_empty, rx_error};
        result_was_stalled = tx_result_valid && !tx_result_ready;
        held_result = tx_result_status;
        source_was_stalled = tx_valid && !tx_ready;
        held_source = {tx_data, tx_last};
        if (tx_valid && tx_ready) accepted_tx_bytes = accepted_tx_bytes + 1;
        if (tx_result_valid && tx_result_ready) accepted_tx_results = accepted_tx_results + 1;
        if (rx_valid && rx_ready) begin
          accepted_rx_beats = accepted_rx_beats + 1;
          if (rx_last) accepted_rx_packets = accepted_rx_packets + 1;
        end
      end
    end
  end

  initial begin
    #2000000;
    $fatal(1, "FAIL: buffered ULPI test timed out");
  end

  task automatic reset_all;
    @(negedge clk);
    rst_n = 1'b0;
    ulpi_data_i = 8'h00;
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    tx_allow = 1'b0;
    tx_abort = 1'b0;
    tx_valid = 1'b0;
    tx_data = 8'h00;
    tx_last = 1'b0;
    tx_result_ready = 1'b0;
    rx_ready = 1'b0;
    rx_overflow_clear = 1'b0;
    no_phy_activity = 1'b0;
    repeat (2) @(posedge clk);
    @(negedge clk);
    rst_n = 1'b1;
    repeat (2) @(posedge clk);
  endtask

  task automatic send_byte(input logic [7:0] value, input logic last);
    logic accepted;
    @(negedge clk);
    tx_valid = 1'b1;
    tx_data = value;
    tx_last = last;
    accepted = 1'b0;
    for (int unsigned attempt = 0; (attempt < 200) && !accepted; attempt = attempt + 1) begin
      @(posedge clk);
      if (tx_ready === 1'b1) accepted = 1'b1;
      else if (tx_ready !== 1'b0) $fatal(1, "FAIL: TX ready is unknown");
    end
    if (!accepted) $fatal(1, "FAIL: TX byte %h was not accepted", value);
  endtask

  task automatic stop_source;
    @(negedge clk);
    tx_valid = 1'b0;
  endtask

  task automatic await_result(input logic [2:0] status);
    logic observed;
    observed = 1'b0;
    for (int unsigned attempt = 0; (attempt < 100) && !observed; attempt = attempt + 1) begin
      @(posedge clk);
      if (tx_result_valid === 1'b1) begin
        if (tx_result_status !== status) begin
          $fatal(1, "FAIL: TX result %d, expected %d", tx_result_status, status);
        end
        observed = 1'b1;
      end else if (tx_result_valid !== 1'b0) begin
        $fatal(1, "FAIL: TX result valid is unknown");
      end
    end
    if (!observed) $fatal(1, "FAIL: TX result %d did not arrive", status);
  endtask

  task automatic hold_result(input logic [2:0] status, input int unsigned cycles);
    repeat (cycles) begin
      @(posedge clk);
      if ({tx_result_valid, tx_result_status, tx_active} !== {1'b1, status, 1'b0}) begin
        $fatal(1, "FAIL: stalled TX result must remain valid and block the next launch");
      end
    end
  endtask

  task automatic pop_result(input logic [2:0] status);
    @(negedge clk);
    tx_result_ready = 1'b1;
    @(posedge clk);
    if ({tx_result_valid, tx_result_status} !== {1'b1, status}) begin
      $fatal(1, "FAIL: result handshake did not return status %d", status);
    end
    @(negedge clk);
    tx_result_ready = 1'b0;
  endtask

  task automatic check_link(input logic [7:0] value, input logic stop, input string label_text);
    if ({ulpi_data_oe, ulpi_data_o, ulpi_stp} !== {1'b1, value, stop}) begin
      $fatal(1, "FAIL: %s PHY oe/data/stp=%b/%h/%b expected 1/%h/%b",
             label_text, ulpi_data_oe, ulpi_data_o, ulpi_stp, value, stop);
    end
  endtask

  task automatic await_command(input logic [7:0] command);
    logic observed;
    if (ulpi_nxt !== 1'b0) $fatal(1, "FAIL: command observer requires a stalled PHY");
    observed = 1'b0;
    for (int unsigned attempt = 0; (attempt < 100) && !observed; attempt = attempt + 1) begin
      @(posedge clk);
      if (tx_active === 1'b1) begin
        check_link(command, 1'b0, "first command cycle");
        observed = 1'b1;
      end else if (tx_active !== 1'b0) begin
        $fatal(1, "FAIL: TX active is unknown");
      end
    end
    if (!observed) $fatal(1, "FAIL: PHY command %h did not start", command);
  endtask

  task automatic receive_tx_packet(input logic [7:0] command, input int unsigned payload_bytes);
    await_command(command);
    @(negedge clk);
    tx_allow = 1'b0;
    repeat (3) begin
      @(posedge clk);
      check_link(command, 1'b0, "command NXT stall");
    end
    @(negedge clk);
    ulpi_nxt = 1'b1;
    @(posedge clk);
    check_link(command, 1'b0, "command acceptance");
    for (int unsigned index = 0; index < payload_bytes; index = index + 1) begin
      if (!index[0]) begin
        @(negedge clk);
        ulpi_nxt = 1'b0;
        repeat (2) begin
          @(posedge clk);
          check_link(expected_payload[index], 1'b0, "payload NXT stall");
        end
        @(negedge clk);
        ulpi_nxt = 1'b1;
      end
      @(posedge clk);
      check_link(expected_payload[index], 1'b0, "TX payload acceptance");
    end
    @(posedge clk);
    check_link(8'h00, 1'b1, "successful TX termination");
    @(negedge clk);
    ulpi_nxt = 1'b0;
    tx_allow = 1'b1;
  endtask

  task automatic enter_phy;
    @(negedge clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    @(posedge clk);
    if ((ulpi_data_oe !== 1'b0) || (ulpi_stp !== 1'b0)) begin
      $fatal(1, "FAIL: link did not release the bus on PHY takeover");
    end
  endtask

  task automatic phy_command(input logic [7:0] command);
    @(negedge clk);
    ulpi_nxt = 1'b0;
    ulpi_data_i = command;
    @(posedge clk);
    if ({rx_cmd_valid, rx_cmd} !== {1'b1, command}) begin
      $fatal(1, "FAIL: RxCmd %h was not forwarded unchanged", command);
    end
  endtask

  task automatic phy_byte(input logic [7:0] value);
    @(negedge clk);
    ulpi_nxt = 1'b1;
    ulpi_data_i = value;
    @(posedge clk);
    if (rx_cmd_valid !== 1'b0) $fatal(1, "FAIL: RX data was reported as RxCmd");
  endtask

  task automatic leave_phy;
    @(negedge clk);
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    @(posedge clk);
    if (ulpi_data_oe !== 1'b0) $fatal(1, "FAIL: falling DIR must include turnaround");
  endtask

  task automatic check_rx(
      input logic [7:0] value,
      input logic last,
      input logic empty,
      input logic [1:0] error_bits
  );
    if ({rx_valid, rx_data, rx_last, rx_empty, rx_error} !==
        {1'b1, value, last, empty, error_bits}) begin
      $fatal(1, "FAIL: RX valid/data/last/empty/error=%b/%h/%b/%b/%b expected 1/%h/%b/%b/%b",
             rx_valid, rx_data, rx_last, rx_empty, rx_error, value, last, empty, error_bits);
    end
  endtask

  task automatic take_rx(
      input logic [7:0] value,
      input logic last,
      input logic empty,
      input logic [1:0] error_bits
  );
    @(negedge clk);
    rx_ready = 1'b1;
    @(posedge clk);
    check_rx(value, last, empty, error_bits);
    @(negedge clk);
    rx_ready = 1'b0;
  endtask

  task automatic expect_no_rx;
    repeat (3) begin
      @(posedge clk);
      if (rx_valid !== 1'b0) $fatal(1, "FAIL: unexpected extra RX packet");
    end
  endtask

  task automatic clear_overflow;
    @(negedge clk);
    rx_overflow_clear = 1'b1;
    @(posedge clk);
    #1;
    if (rx_overflow !== 1'b0) $fatal(1, "FAIL: acknowledged overflow did not clear");
    @(negedge clk);
    rx_overflow_clear = 1'b0;
  endtask

  task automatic test_tx_queue_and_backpressure;
    reset_all();
    @(negedge clk);
    tx_allow = 1'b1;
    send_byte(8'hc3, 1'b0);
    stop_source();
    repeat (4) begin
      @(posedge clk);
      if ((tx_active !== 1'b0) || (ulpi_data_o !== 8'h00)) begin
        $fatal(1, "FAIL: a partial TX packet must not launch");
      end
    end
    @(negedge clk);
    tx_allow = 1'b0;
    send_byte(8'h11, 1'b1);
    send_byte(8'hd2, 1'b1);
    @(negedge clk);
    tx_valid = 1'b1;
    tx_data = 8'h69;
    tx_last = 1'b1;
    repeat (4) begin
      @(posedge clk);
      if ((tx_ready !== 1'b0) || (tx_active !== 1'b0)) begin
        $fatal(1, "FAIL: two queued packets must backpressure a third until a slot is freed");
      end
    end
    @(negedge clk);
    tx_allow = 1'b1;
    expected_payload[0] = 8'h11;
    receive_tx_packet(8'h43, 1);
    await_result(3'd0);
    hold_result(3'd0, 4);
    @(negedge clk);
    tx_result_ready = 1'b1;
    @(posedge clk);
    if ({tx_result_valid, tx_result_status, tx_ready} !== {1'b1, 3'd0, 1'b1}) begin
      $fatal(1, "FAIL: result retirement must permit same-edge reuse of a full TX queue");
    end
    @(negedge clk);
    tx_valid = 1'b0;
    tx_result_ready = 1'b0;
    receive_tx_packet(8'h42, 0);
    await_result(3'd0);
    pop_result(3'd0);
    receive_tx_packet(8'h49, 0);
    await_result(3'd0);
    pop_result(3'd0);
    repeat (3) begin
      @(posedge clk);
      if ((tx_result_valid !== 1'b0) || (tx_active !== 1'b0)) begin
        $fatal(1, "FAIL: each queued TX packet must complete exactly once");
      end
    end
  endtask

  task automatic test_bad_pid_tail;
    reset_all();
    send_byte(8'ha3, 1'b0);
    send_byte(8'hd2, 1'b1);
    send_byte(8'hd2, 1'b1);
    stop_source();
    @(negedge clk);
    no_phy_activity = 1'b1;
    tx_allow = 1'b1;
    await_result(3'd4);
    hold_result(3'd4, 3);
    pop_result(3'd4);
    no_phy_activity = 1'b0;
    receive_tx_packet(8'h42, 0);
    await_result(3'd0);
    pop_result(3'd0);
  endtask

  task automatic test_bad_pid_single;
    reset_all();
    @(negedge clk);
    tx_allow = 1'b1;
    no_phy_activity = 1'b1;
    send_byte(8'hf0, 1'b1);
    stop_source();
    await_result(3'd4);
    hold_result(3'd4, 2);
    pop_result(3'd4);
    no_phy_activity = 1'b0;
  endtask

  task automatic test_tx_length_boundary;
    reset_all();
    @(negedge clk);
    no_phy_activity = 1'b1;
    send_byte(8'hc3, 1'b0);
    for (int unsigned index = 1; index < MAX_PACKET_BYTES; index = index + 1) begin
      send_byte(8'(index + 16), 1'b0);
    end
    send_byte(8'hee, 1'b0);
    send_byte(8'hef, 1'b1);
    send_byte(8'hd2, 1'b1);
    stop_source();
    await_result(3'd5);
    hold_result(3'd5, 3);
    pop_result(3'd5);
    no_phy_activity = 1'b0;
    tx_allow = 1'b1;
    receive_tx_packet(8'h42, 0);
    await_result(3'd0);
    pop_result(3'd0);

    @(negedge clk);
    tx_allow = 1'b0;
    send_byte(8'hc3, MAX_PACKET_BYTES == 1);
    for (int unsigned index = 1; index < MAX_PACKET_BYTES; index = index + 1) begin
      expected_payload[index - 1] = 8'(index + 32);
      send_byte(expected_payload[index - 1], index == (MAX_PACKET_BYTES - 1));
    end
    stop_source();
    @(negedge clk);
    tx_allow = 1'b1;
    receive_tx_packet(8'h43, MAX_PACKET_BYTES - 1);
    await_result(3'd0);
    pop_result(3'd0);
  endtask

  task automatic test_abort_and_takeover;
    reset_all();
    @(negedge clk);
    tx_allow = 1'b1;
    send_byte(8'hc3, 1'b0);
    send_byte(8'h55, 1'b1);
    stop_source();
    await_command(8'h43);
    @(negedge clk);
    tx_abort = 1'b1;
    @(posedge clk);
    check_link(8'h43, 1'b0, "abort during command stall");
    @(negedge clk);
    tx_abort = 1'b0;
    repeat (2) begin
      @(posedge clk);
      check_link(8'h43, 1'b0, "latched abort during stall");
    end
    @(negedge clk);
    ulpi_nxt = 1'b1;
    @(posedge clk);
    check_link(8'h43, 1'b0, "aborted command acceptance");
    @(posedge clk);
    check_link(8'hff, 1'b1, "FS/LS abort termination");
    @(negedge clk);
    ulpi_nxt = 1'b0;
    await_result(3'd1);
    pop_result(3'd1);
    send_byte(8'hd2, 1'b1);
    stop_source();
    receive_tx_packet(8'h42, 0);
    await_result(3'd0);
    pop_result(3'd0);

    send_byte(8'hc3, 1'b0);
    send_byte(8'h66, 1'b1);
    stop_source();
    await_command(8'h43);
    @(negedge clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b1;
    ulpi_data_i = 8'h00;
    @(posedge clk);
    if ({ulpi_data_oe, ulpi_stp} !== 2'b00) begin
      $fatal(1, "FAIL: DIR takeover must cancel TX without driving STP");
    end
    @(negedge clk);
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    @(posedge clk);
    await_result(3'd3);
    pop_result(3'd3);
    take_rx(8'h00, 1'b1, 1'b1, 2'b00);
    expect_no_rx();
  endtask

  task automatic test_rx_queue_loss;
    reset_all();
    enter_phy();
    phy_command(8'hd1);
    phy_byte(8'hd2);
    phy_command(8'h00);
    phy_command(8'h10);
    phy_byte(8'ha3);
    phy_byte(8'h55);
    phy_command(8'h30);
    phy_command(8'h00);
    repeat (3) begin
      @(posedge clk);
      check_rx(8'hd2, 1'b1, 1'b0, 2'b00);
    end

    // A full queue must report an unbufferable empty interval, even when clear
    // is asserted on the same edge and no RX byte is ever presented.
    @(negedge clk);
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h10;
    rx_overflow_clear = 1'b1;
    @(posedge clk);
    #1;
    if (rx_overflow !== 1'b1) $fatal(1, "FAIL: a dropped empty RX packet must set overflow");
    @(negedge clk);
    rx_overflow_clear = 1'b0;
    ulpi_data_i = 8'h00;
    @(posedge clk);
    clear_overflow();

    phy_command(8'h10);
    @(negedge clk);
    ulpi_nxt = 1'b1;
    ulpi_data_i = 8'h77;
    rx_overflow_clear = 1'b1;
    @(posedge clk);
    #1;
    if (rx_overflow !== 1'b1) $fatal(1, "FAIL: RX loss must win over a simultaneous clear");
    @(negedge clk);
    rx_overflow_clear = 1'b0;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h20;
    @(posedge clk);

    take_rx(8'hd2, 1'b1, 1'b0, 2'b00);
    // Space freed after a dropped packet's start must not admit just its tail.
    phy_byte(8'h88);
    phy_command(8'h00);
    take_rx(8'ha3, 1'b0, 1'b0, 2'b01);
    take_rx(8'h55, 1'b1, 1'b0, 2'b01);
    expect_no_rx();
    if (rx_overflow !== 1'b1) $fatal(1, "FAIL: overflow must remain sticky until acknowledged");
    clear_overflow();
    phy_command(8'h10);
    phy_byte(8'h4b);
    phy_command(8'h00);
    take_rx(8'h4b, 1'b1, 1'b0, 2'b00);
    phy_command(8'h10);
    phy_byte(8'ha3);
    phy_command(8'h00);
    take_rx(8'ha3, 1'b1, 1'b0, 2'b00);
    phy_command(8'h10);
    phy_command(8'h00);
    take_rx(8'h00, 1'b1, 1'b1, 2'b00);
    phy_command(8'h30);
    phy_command(8'h00);
    take_rx(8'h00, 1'b1, 1'b1, 2'b01);
    expect_no_rx();
    leave_phy();
  endtask

  task automatic test_rx_length_boundary;
    reset_all();
    enter_phy();
    phy_command(8'h30);
    for (int unsigned index = 0; index < MAX_PACKET_BYTES; index = index + 1) begin
      phy_byte(8'(index + 64));
      if (rx_valid !== 1'b0) $fatal(1, "FAIL: RX packet must not be visible before its end");
    end
    @(negedge clk);
    ulpi_nxt = 1'b1;
    ulpi_data_i = 8'hee;
    rx_overflow_clear = 1'b1;
    @(posedge clk);
    #1;
    if (rx_overflow !== 1'b1) $fatal(1, "FAIL: first excess RX byte must set overflow");
    @(negedge clk);
    rx_overflow_clear = 1'b0;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    @(posedge clk);
    for (int unsigned index = 0; index < MAX_PACKET_BYTES; index = index + 1) begin
      take_rx(8'(index + 64), index == (MAX_PACKET_BYTES - 1), 1'b0, 2'b11);
    end
    expect_no_rx();
    clear_overflow();
    phy_command(8'h10);
    for (int unsigned index = 0; index < MAX_PACKET_BYTES; index = index + 1) begin
      phy_byte(8'(index + 96));
    end
    phy_command(8'h00);
    for (int unsigned index = 0; index < MAX_PACKET_BYTES; index = index + 1) begin
      take_rx(8'(index + 96), index == (MAX_PACKET_BYTES - 1), 1'b0, 2'b00);
    end
    if (rx_overflow !== 1'b0) $fatal(1, "FAIL: exactly MAX_PACKET_BYTES must fit in RX");
    leave_phy();
  endtask

  task automatic test_rx_simultaneous_operations;
    reset_all();
    enter_phy();
    phy_command(8'h10);
    phy_byte(8'ha1);
    phy_command(8'h00);
    phy_command(8'h10);
    phy_byte(8'hb2);
    phy_command(8'h00);

    @(negedge clk);
    rx_ready = 1'b1;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h10;
    @(posedge clk);
    check_rx(8'ha1, 1'b1, 1'b0, 2'b00);
    #1;
    if (rx_overflow !== 1'b0) $fatal(1, "FAIL: same-edge RX slot retirement should admit a packet");
    @(negedge clk);
    rx_ready = 1'b0;
    ulpi_nxt = 1'b1;
    ulpi_data_i = 8'hc3;
    @(posedge clk);
    phy_command(8'h00);
    take_rx(8'hb2, 1'b1, 1'b0, 2'b00);
    take_rx(8'hc3, 1'b1, 1'b0, 2'b00);
    expect_no_rx();

    phy_command(8'h10);
    phy_byte(8'h41);
    phy_command(8'h00);
    phy_command(8'h10);
    phy_byte(8'h42);
    @(negedge clk);
    rx_ready = 1'b1;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    @(posedge clk);
    check_rx(8'h41, 1'b1, 1'b0, 2'b00);
    @(negedge clk);
    rx_ready = 1'b0;
    take_rx(8'h42, 1'b1, 1'b0, 2'b00);
    expect_no_rx();
    if (rx_overflow !== 1'b0) $fatal(1, "FAIL: simultaneous RX operations lost a packet");
    leave_phy();
  endtask

  task automatic test_rx_wraparound;
    int unsigned length;
    reset_all();
    enter_phy();
    for (int unsigned pair = 0; pair < 24; pair = pair + 1) begin
      for (int unsigned packet = 0; packet < 2; packet = packet + 1) begin
        length = 1 + ((pair + packet) % MAX_PACKET_BYTES);
        phy_command(8'h10);
        for (int unsigned index = 0; index < length; index = index + 1) begin
          phy_byte(8'(pair * 13 + packet * 37 + index));
        end
        phy_command(8'h00);
      end
      @(negedge clk);
      rx_ready = 1'b1;
      for (int unsigned packet = 0; packet < 2; packet = packet + 1) begin
        length = 1 + ((pair + packet) % MAX_PACKET_BYTES);
        for (int unsigned index = 0; index < length; index = index + 1) begin
          @(posedge clk);
          check_rx(8'(pair * 13 + packet * 37 + index), index == (length - 1), 1'b0, 2'b00);
        end
      end
      @(negedge clk);
      rx_ready = 1'b0;
    end
    expect_no_rx();
    if (rx_overflow !== 1'b0) $fatal(1, "FAIL: RX slot wraparound unexpectedly overflowed");
    leave_phy();
  endtask

  task automatic test_rx_tx_overlap;
    reset_all();
    enter_phy();
    phy_command(8'h10);
    phy_byte(8'hd2);
    phy_command(8'h00);
    send_byte(8'hd2, 1'b1);
    send_byte(8'h69, 1'b1);
    stop_source();
    @(negedge clk);
    tx_allow = 1'b1;
    repeat (3) begin
      @(posedge clk);
      if ((tx_active !== 1'b0) || (tx_result_valid !== 1'b0)) begin
        $fatal(1, "FAIL: queued TX must wait while the PHY owns the bus");
      end
    end
    phy_command(8'h10);
    phy_byte(8'h4b);
    phy_command(8'h00);
    leave_phy();
    receive_tx_packet(8'h42, 0);
    await_result(3'd0);
    pop_result(3'd0);
    receive_tx_packet(8'h49, 0);
    await_result(3'd0);
    pop_result(3'd0);
    take_rx(8'hd2, 1'b1, 1'b0, 2'b00);
    take_rx(8'h4b, 1'b1, 1'b0, 2'b00);
    expect_no_rx();
    if (rx_overflow !== 1'b0) $fatal(1, "FAIL: independent TX/RX packet queues interfered");
  endtask

  task automatic test_reset_flush;
    reset_all();
    enter_phy();
    phy_command(8'h10);
    phy_byte(8'h11);
    phy_command(8'h00);
    phy_command(8'h10);
    phy_byte(8'h22);
    phy_command(8'h20);
    send_byte(8'hc3, 1'b0);
    stop_source();
    reset_all();
    expect_no_rx();
    if ((rx_overflow !== 1'b0) || (tx_result_valid !== 1'b0) || (tx_ready !== 1'b1)) begin
      $fatal(1, "FAIL: reset must discard queued and partial packets without a completion");
    end
    @(negedge clk);
    tx_allow = 1'b1;
    send_byte(8'hd2, 1'b1);
    stop_source();
    await_command(8'h42);
    reset_all();
    repeat (5) begin
      @(posedge clk);
      if ((tx_active !== 1'b0) || (tx_result_valid !== 1'b0)) begin
        $fatal(1, "FAIL: reset during a stalled transmission must flush it without a result");
      end
    end

    @(negedge clk);
    tx_allow = 1'b1;
    send_byte(8'hd2, 1'b1);
    stop_source();
    await_command(8'h42);
    @(negedge clk);
    ulpi_nxt = 1'b1;
    @(posedge clk);
    check_link(8'h42, 1'b0, "command before reset in pending STP");
    reset_all();
    repeat (3) begin
      @(posedge clk);
      if ((tx_result_valid !== 1'b0) || (ulpi_stp !== 1'b0)) begin
        $fatal(1, "FAIL: reset must cancel a pending STP without a completion");
      end
    end

    @(negedge clk);
    no_phy_activity = 1'b1;
    send_byte(8'hd2, 1'b0);
    for (int unsigned index = 0; index < MAX_PACKET_BYTES; index = index + 1) begin
      send_byte(8'(index), index == (MAX_PACKET_BYTES - 1));
    end
    stop_source();
    await_result(3'd5);
    no_phy_activity = 1'b0;
    enter_phy();
    phy_command(8'h10);
    for (int unsigned index = 0; index <= MAX_PACKET_BYTES; index = index + 1) begin
      phy_byte(8'(index));
    end
    phy_command(8'h00);
    @(posedge clk);
    if (rx_overflow !== 1'b1) $fatal(1, "FAIL: reset test must first establish RX overflow");
    reset_all();
    repeat (4) begin
      @(posedge clk);
      if ((tx_result_valid !== 1'b0) || (rx_valid !== 1'b0) || (rx_overflow !== 1'b0)) begin
        $fatal(1, "FAIL: reset must flush a stalled result and sticky RX state");
      end
    end
    @(negedge clk);
    tx_allow = 1'b1;
    send_byte(8'hd2, 1'b1);
    stop_source();
    receive_tx_packet(8'h42, 0);
    await_result(3'd0);
    pop_result(3'd0);
  endtask

  initial begin
    if (MAX_PACKET_BYTES > 1) begin
      test_tx_queue_and_backpressure();
      test_bad_pid_tail();
      test_abort_and_takeover();
      test_rx_queue_loss();
    end
    test_bad_pid_single();
    test_tx_length_boundary();
    test_rx_length_boundary();
    test_rx_simultaneous_operations();
    test_rx_wraparound();
    test_rx_tx_overlap();
    test_reset_flush();
    $display("MAX_PACKET_BYTES=%0d edges=%0d tx_bytes=%0d tx_results=%0d rx_beats=%0d rx_packets=%0d",
             MAX_PACKET_BYTES, checked_edges, accepted_tx_bytes, accepted_tx_results,
             accepted_rx_beats, accepted_rx_packets);
    $display("PASS");
    $finish;
  end
endmodule
