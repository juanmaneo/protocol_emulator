// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_usb_ulpi_fs_cdc_link #(
    parameter int MAX_PACKET_BYTES = 3,
    parameter bit LOW_SPEED = 1'b0,
    parameter int SYS_HALF = 7
);
  logic sys_clk = 1'b0;
  logic phy_clk = 1'b0;
  initial forever #(SYS_HALF) sys_clk = !sys_clk;
  initial begin
    #2;
    forever #5 phy_clk = !phy_clk;
  end
  logic rst_n = 1'b0;
  logic [7:0] ulpi_data_i = 8'h00;
  logic ulpi_dir = 1'b0;
  logic ulpi_nxt = 1'b0;
  logic [7:0] ulpi_data_o;
  logic ulpi_data_oe;
  logic ulpi_stp;
  logic sys_phy_ready;
  logic [1:0] sys_phy_error;
  logic sys_tx_valid = 1'b0;
  logic sys_tx_ready;
  logic [7:0] sys_tx_data = 8'h00;
  logic sys_tx_last = 1'b0;
  logic sys_tx_result_valid;
  logic sys_tx_result_ready = 1'b0;
  logic [2:0] sys_tx_result_status;
  logic sys_rx_valid;
  logic sys_rx_ready = 1'b0;
  logic [7:0] sys_rx_data;
  logic sys_rx_last;
  logic sys_rx_empty;
  logic [1:0] sys_rx_error;
  logic sys_rx_overflow;
  logic phy_tx_allow = 1'b0;
  logic phy_tx_abort = 1'b0;
  logic forbid_tx = 1'b0;
  logic phy_tx_active;
  logic phy_rx_cmd_valid;
  logic [7:0] phy_rx_cmd;
  logic [11:0] expected_rx [256];
  int rx_written = 0;
  int rx_read = 0;
  logic [2:0] expected_result [32];
  int result_written = 0;
  int result_read = 0;
  int tx_bytes = 0;
  int sys_edges = 0;
  int phy_edges = 0;
  logic rx_stalled = 1'b0;
  logic result_stalled = 1'b0;
  logic [11:0] held_rx = '0;
  logic [2:0] held_result = '0;
`ifdef ULPI_NETLIST
  usb_ulpi_fs_cdc_link dut (
`else
  usb_ulpi_fs_cdc_link #(
      .MAX_PACKET_BYTES(MAX_PACKET_BYTES), .LOW_SPEED(LOW_SPEED), .CONFIG_TIMEOUT_CYCLES(256)
  ) dut (
`endif
      .sys_clk, .phy_clk, .rst_n, .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o, .ulpi_data_oe, .ulpi_stp, .sys_phy_ready, .sys_phy_error,
      .sys_tx_valid, .sys_tx_ready, .sys_tx_data, .sys_tx_last,
      .sys_tx_result_valid, .sys_tx_result_ready, .sys_tx_result_status,
      .sys_rx_valid, .sys_rx_ready, .sys_rx_data, .sys_rx_last, .sys_rx_empty,
      .sys_rx_error, .sys_rx_overflow, .phy_tx_allow, .phy_tx_abort, .phy_tx_active,
      .phy_rx_cmd_valid, .phy_rx_cmd
  );
  initial forever begin
    @(posedge sys_clk);
    sys_edges = sys_edges + 1;
    $display("TRACE sys %0d %b %b %b %b %b %b %03x %b %b", sys_edges, rst_n,
             sys_phy_ready, sys_phy_error, sys_tx_ready, sys_tx_result_valid,
             sys_tx_result_status, {sys_rx_error, sys_rx_empty, sys_rx_last, sys_rx_data},
             sys_rx_valid, sys_rx_overflow);
    if (!rst_n) begin
      rx_stalled = 1'b0;
      result_stalled = 1'b0;
      if ({sys_tx_ready, sys_rx_valid, sys_tx_result_valid, sys_phy_ready,
           sys_rx_overflow, sys_phy_error} !== 7'b0)
        $fatal(1, "FAIL: common reset must gate system indications");
    end else begin
      if (rx_stalled && (sys_rx_valid !== 1'b1 ||
          {sys_rx_error, sys_rx_empty, sys_rx_last, sys_rx_data} !== held_rx))
        $fatal(1, "FAIL: RX CDC output changed while stalled");
      if (result_stalled && (sys_tx_result_valid !== 1'b1 || sys_tx_result_status !== held_result))
        $fatal(1, "FAIL: result CDC output changed while stalled");
      rx_stalled = sys_rx_valid && !sys_rx_ready;
      held_rx = {sys_rx_error, sys_rx_empty, sys_rx_last, sys_rx_data};
      result_stalled = sys_tx_result_valid && !sys_tx_result_ready;
      held_result = sys_tx_result_status;
      if (sys_tx_valid && sys_tx_ready) tx_bytes = tx_bytes + 1;
      if (sys_rx_valid && sys_rx_ready) begin
        if (rx_read >= rx_written || held_rx !== expected_rx[rx_read])
          $fatal(1, "FAIL: independent RX record scoreboard at beat %0d got %03x expected %03x",
                 rx_read, held_rx, expected_rx[rx_read]);
        rx_read = rx_read + 1;
      end
      if (sys_tx_result_valid && sys_tx_result_ready) begin
        if (result_read >= result_written || sys_tx_result_status !== expected_result[result_read])
          $fatal(1, "FAIL: independent ordered TX result scoreboard at %0d", result_read);
        result_read = result_read + 1;
      end
    end
  end
  initial forever begin
    @(posedge phy_clk);
    phy_edges = phy_edges + 1;
    $display("TRACE phy %0d %b %02x %b %b %b %b %02x", phy_edges, rst_n,
             ulpi_data_o, ulpi_data_oe, ulpi_stp, phy_tx_active, phy_rx_cmd_valid, phy_rx_cmd);
    if ((!rst_n || ulpi_dir) && {ulpi_data_oe, ulpi_stp} !== 2'b0)
      $fatal(1, "FAIL: reset/PHY ownership must suppress pad drive");
    if (forbid_tx && (phy_tx_active !== 1'b0 || ulpi_stp !== 1'b0 || ulpi_data_o !== 8'h00))
      $fatal(1, "FAIL: rejected packet reached the PHY");
  end
  initial begin
    #2000000;
    $fatal(1, "FAIL: integrated link bench deadline");
  end
  task automatic reset_link;
    @(negedge sys_clk);
    rst_n = 1'b0;
    sys_tx_valid = 1'b0;
    sys_tx_result_ready = 1'b0;
    sys_rx_ready = 1'b0;
    phy_tx_allow = 1'b0;
    phy_tx_abort = 1'b0;
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    repeat (5) @(negedge sys_clk);
    repeat (5) @(negedge phy_clk);
    rst_n = 1'b1;
  endtask
  task automatic wait_bus_byte(input logic [7:0] wanted);
    int cycles;
    cycles = 0;
    @(negedge phy_clk);
    while (!(ulpi_data_oe && ulpi_data_o == wanted) && cycles < 300) begin
      @(negedge phy_clk);
      cycles = cycles + 1;
    end
    if (!ulpi_data_oe || ulpi_data_o !== wanted)
      $fatal(1, "FAIL: expected PHY byte %02x got %02x", wanted, ulpi_data_o);
  endtask
  task automatic configure_phy(input bit handoff_rx = 1'b0);
    logic [7:0] cmd;
    logic [7:0] value_byte;
    for (int operation = 0; operation < 4; operation = operation + 1) begin
      case (operation)
        0: begin cmd = 8'h8a; value_byte = 8'h00; end
        1: begin cmd = 8'h84; value_byte = LOW_SPEED ? 8'h46 : 8'h45; end
        2: begin cmd = 8'hca; value_byte = 8'h00; end
        default: begin cmd = 8'hc4; value_byte = LOW_SPEED ? 8'h46 : 8'h45; end
      endcase
      wait_bus_byte(cmd);
      repeat (2) @(negedge phy_clk);
      if (sys_phy_ready !== 1'b0 || sys_tx_ready !== 1'b0)
        $fatal(1, "FAIL: application enabled before verified setup");
      ulpi_nxt = 1'b1;
      @(negedge phy_clk);
      ulpi_nxt = 1'b0;
      if (operation < 2) begin
        if (ulpi_data_o !== value_byte) $fatal(1, "FAIL: wrong setup data");
        repeat (2) @(negedge phy_clk);
        ulpi_nxt = 1'b1;
        @(negedge phy_clk);
        ulpi_nxt = 1'b0;
        if (ulpi_stp !== 1'b1) $fatal(1, "FAIL: missing setup STP");
        @(negedge phy_clk);
      end else begin
        ulpi_dir = 1'b1;
        @(negedge phy_clk);
        ulpi_data_i = value_byte;
        @(negedge phy_clk);
        if (handoff_rx && operation == 3) begin
          // The final C4 read completed on E. DIR remains high; the very next
          // edge E+1 carries RxActive, with no idle or new turnaround cycle.
          expected_rx[rx_written] = {2'b00, 1'b0, MAX_PACKET_BYTES == 1, 8'hc3};
          rx_written = rx_written + 1;
          if (MAX_PACKET_BYTES > 1) begin
            expected_rx[rx_written] = {2'b00, 1'b0, 1'b1, 8'h5a};
            rx_written = rx_written + 1;
          end
          ulpi_data_i = 8'h10;
          @(posedge phy_clk);
          if (phy_rx_cmd_valid !== 1'b1 || phy_rx_cmd !== 8'h10)
            $fatal(1, "FAIL: first same-DIR RxCmd after final C4 read was lost");
          @(negedge phy_clk);
          ulpi_nxt = 1'b1;
          ulpi_data_i = 8'hc3;
          @(negedge phy_clk);
          if (MAX_PACKET_BYTES > 1) begin
            ulpi_data_i = 8'h5a;
            @(negedge phy_clk);
          end
          ulpi_nxt = 1'b0;
          ulpi_data_i = 8'h00;
          @(negedge phy_clk);
        end
        ulpi_dir = 1'b0;
        ulpi_data_i = 8'h00;
      end
    end
    wait (sys_phy_ready);
    repeat (3) @(negedge phy_clk);
    if (sys_phy_error !== 2'b0) $fatal(1, "FAIL: valid setup reported error");
  endtask
  task automatic send_byte(input logic [7:0] value_byte, input bit last_byte);
    @(negedge sys_clk);
    sys_tx_valid = 1'b1;
    sys_tx_data = value_byte;
    sys_tx_last = last_byte;
    @(posedge sys_clk);
    while (!sys_tx_ready) @(posedge sys_clk);
    @(negedge sys_clk);
    sys_tx_valid = 1'b0;
  endtask
  task automatic send_packet(input int length_value, input logic [7:0] pid);
    for (int byte_index = 0; byte_index < length_value; byte_index = byte_index + 1)
      send_byte(byte_index == 0 ? pid : 8'(96 + byte_index), byte_index == length_value - 1);
  endtask
  task automatic wire_packet(input int length_value, input bit abort_packet);
    wait_bus_byte(8'h43);
    repeat (3) @(negedge phy_clk);
    if (ulpi_data_o !== 8'h43) $fatal(1, "FAIL: command was not held under NXT stall");
    if (abort_packet) phy_tx_abort = 1'b1;
    ulpi_nxt = 1'b1;
    @(negedge phy_clk);
    ulpi_nxt = 1'b0;
    if (!abort_packet) begin
      for (int byte_index = 1; byte_index < length_value; byte_index = byte_index + 1) begin
        repeat (2) @(negedge phy_clk);
        if (ulpi_data_o !== 8'(96 + byte_index))
          $fatal(1, "FAIL: staged TX payload order changed at PHY");
        ulpi_nxt = 1'b1;
        @(negedge phy_clk);
        ulpi_nxt = 1'b0;
      end
    end
    if (ulpi_stp !== 1'b1 || ulpi_data_o !== (abort_packet ? 8'hff : 8'h00))
      $fatal(1, "FAIL: wrong FS/LS termination on integrated link");
    @(negedge phy_clk);
    phy_tx_abort = 1'b0;
  endtask
  task automatic drain_result(input logic [2:0] status_value);
    expected_result[result_written] = status_value;
    result_written = result_written + 1;
    wait (sys_tx_result_valid);
    repeat (9) @(negedge sys_clk);
    sys_tx_result_ready = 1'b1;
    wait (result_read == result_written);
    @(negedge sys_clk);
    sys_tx_result_ready = 1'b0;
  endtask
  task automatic receive_packet(input int length_value, input bit phy_error,
                                 input bit retain_record);
    int kept;
    logic [1:0] errors;
    kept = length_value > MAX_PACKET_BYTES ? MAX_PACKET_BYTES : length_value;
    errors = {length_value > MAX_PACKET_BYTES, phy_error};
    if (retain_record) begin
      if (length_value == 0) begin
        expected_rx[rx_written] = {errors, 1'b1, 1'b1, 8'h00};
        rx_written = rx_written + 1;
      end else begin
        for (int byte_index = 0; byte_index < kept; byte_index = byte_index + 1) begin
          expected_rx[rx_written] = {errors, 1'b0, byte_index == kept - 1, 8'(144 + byte_index)};
          rx_written = rx_written + 1;
        end
      end
    end
    @(negedge phy_clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b0;
    @(negedge phy_clk);
    ulpi_data_i = phy_error ? 8'h30 : 8'h10;
    @(negedge phy_clk);
    for (int byte_index = 0; byte_index < length_value; byte_index = byte_index + 1) begin
      ulpi_nxt = 1'b1;
      ulpi_data_i = 8'(144 + byte_index);
      @(negedge phy_clk);
    end
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    @(negedge phy_clk);
    ulpi_dir = 1'b0;
    repeat (4) @(negedge phy_clk);
  endtask
  task automatic drain_rx;
    repeat (9) @(negedge sys_clk);
    sys_rx_ready = 1'b1;
    wait (rx_read == rx_written);
    repeat (10) @(negedge sys_clk);
    sys_rx_ready = 1'b0;
  endtask
  initial begin
    reset_link();
    configure_phy(1'b1);
    drain_rx();
    if (sys_rx_overflow !== 1'b0)
      $fatal(1, "FAIL: same-DIR setup handoff lost bytes or invented an oversized packet");
    // A real DIR rising edge still is turnaround, not the first byte. EE must
    // never appear in the record, even though NXT is asserted on that edge.
    expected_rx[rx_written] = {2'b00, 1'b0, 1'b1, 8'hc3};
    rx_written = rx_written + 1;
    @(negedge phy_clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b1;
    ulpi_data_i = 8'hee;
    @(negedge phy_clk);
    ulpi_data_i = 8'hc3;
    @(negedge phy_clk);
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    @(negedge phy_clk);
    ulpi_dir = 1'b0;
    drain_rx();
    // Queue two packets while launch is forbidden; a third offer fills the
    // mailbox and then backpressures, without changing the original buffer API.
    send_packet(MAX_PACKET_BYTES, 8'hc3);
    send_packet(MAX_PACKET_BYTES, 8'hc3);
    send_byte(8'hc3, 1'b1);
    repeat (30) @(negedge sys_clk);
    if (sys_tx_ready !== 1'b0 || phy_tx_active !== 1'b0)
      $fatal(1, "FAIL: full queued link must backpressure without unauthorized launch");
    @(negedge phy_clk);
    phy_tx_allow = 1'b1;
    wire_packet(MAX_PACKET_BYTES, 1'b0);
    drain_result(3'd0);
    wire_packet(MAX_PACKET_BYTES, 1'b0);
    drain_result(3'd0);
    wire_packet(1, 1'b0);
    drain_result(3'd0);
    forbid_tx = 1'b1;
    send_packet(MAX_PACKET_BYTES + 1, 8'hc3);
    drain_result(3'd5);
    send_packet(1, 8'h00);
    drain_result(3'd4);
    forbid_tx = 1'b0;
    send_packet(MAX_PACKET_BYTES, 8'hc3);
    wire_packet(MAX_PACKET_BYTES, 1'b1);
    drain_result(3'd1);
    send_packet(1, 8'hc3);
    wait_bus_byte(8'h43);
    ulpi_dir = 1'b1;
    repeat (3) @(negedge phy_clk);
    ulpi_dir = 1'b0;
    drain_result(3'd3);

    receive_packet(MAX_PACKET_BYTES, 1'b0, 1'b1);
    drain_rx();
    receive_packet(0, 1'b1, 1'b1);
    drain_rx();
    receive_packet(MAX_PACKET_BYTES + 1, 1'b1, 1'b1);
    drain_rx();
    if (sys_rx_overflow !== 1'b1) $fatal(1, "FAIL: RX truncation did not cross sticky overflow");
    // One mailbox record plus two retained buffer records, then whole-packet loss.
    receive_packet(1, 1'b0, 1'b1);
    repeat (10) @(negedge sys_clk);
    receive_packet(1, 1'b0, 1'b1);
    receive_packet(1, 1'b0, 1'b1);
    receive_packet(1, 1'b0, 1'b0);
    drain_rx();

    // Common reset discards a parked RX record, queued TX and sticky loss. No
    // synthetic completion is expected, and PHY configuration must run again.
    receive_packet(1, 1'b0, 1'b0);
    phy_tx_allow = 1'b0;
    send_packet(1, 8'hc3);
    reset_link();
    configure_phy();
    repeat (20) @(negedge sys_clk);
    if ({sys_rx_valid, sys_tx_result_valid, sys_rx_overflow} !== 3'b0)
      $fatal(1, "FAIL: stale work survived common reset");
    phy_tx_allow = 1'b1;
    send_packet(1, 8'hc3);
    wire_packet(1, 1'b0);
    drain_result(3'd0);
    receive_packet(1, 1'b0, 1'b1);
    drain_rx();
    send_packet(1, 8'hc3);
    wait_bus_byte(8'h43);
    reset_link();
    configure_phy();
    repeat (20) @(negedge sys_clk);
    if (sys_tx_result_valid !== 1'b0) $fatal(1, "FAIL: reset of active TX created a result");
    phy_tx_allow = 1'b1;
    send_packet(1, 8'hc3);
    wire_packet(1, 1'b0);
    wait (sys_tx_result_valid);
    reset_link();
    configure_phy();
    repeat (20) @(negedge sys_clk);
    if (sys_tx_result_valid !== 1'b0) $fatal(1, "FAIL: reset retained a parked TX result");
    reset_link();
    repeat (270) @(negedge phy_clk);
    repeat (4) @(negedge sys_clk);
    if (sys_phy_error !== 2'd1 || sys_phy_ready !== 1'b0 || sys_tx_ready !== 1'b0 ||
        sys_rx_valid !== 1'b0 || sys_tx_result_valid !== 1'b0)
      $fatal(1, "FAIL: configuration timeout did not cross domains and fail closed");
    $display("COUNTS LINK cap=%0d ls=%0d half=%0d txbytes=%0d results=%0d rxbeats=%0d",
             MAX_PACKET_BYTES, LOW_SPEED, SYS_HALF, tx_bytes, result_read, rx_read);
    $display("PASS");
    $finish;
  end
endmodule
