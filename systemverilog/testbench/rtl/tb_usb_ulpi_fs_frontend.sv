// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Public-port, cycle-exact PHY/source/sink model. Expected command bytes and bus
// phases are specified independently of the DUT; no internal signals are read.
module tb_usb_ulpi_fs_frontend;
  localparam realtime HALF_PERIOD = 1000.0 / 120.0;

  logic       clk;
  logic       rst_n = 1'b0;
  tri   [7:0] ulpi_bus;
  logic [7:0] ulpi_data_o;
  logic       ulpi_data_oe;
  logic       ulpi_dir = 1'b0;
  logic       ulpi_nxt = 1'b0;
  logic       ulpi_stp;
  logic       phy_drive = 1'b0;
  logic [7:0] phy_data = 8'h00;
  logic       tx_allow = 1'b0;
  logic       tx_valid = 1'b0;
  logic       tx_ready;
  logic [7:0] tx_data = 8'h00;
  logic       tx_last = 1'b0;
  logic       tx_abort = 1'b0;
  logic       tx_busy;
  logic       tx_done;
  logic [2:0] tx_status;
  logic       rx_start;
  logic       rx_valid;
  logic       rx_ready = 1'b1;
  logic [7:0] rx_data;
  logic       rx_end;
  logic [1:0] rx_error;
  logic       rx_cmd_valid;
  logic [7:0] rx_cmd;

  logic       want_oe;
  logic [7:0] want_data_o;
  logic       want_stp;
  logic       want_ready;
  logic       want_busy;
  logic       want_done;
  logic [2:0] want_status;
  logic       want_start;
  logic       want_valid;
  logic [7:0] want_rx_data;
  logic       want_end;
  logic [1:0] want_error;
  logic       want_cmd_valid;
  logic [7:0] want_cmd;
  int unsigned checked_edges = 0;
  int unsigned source_bytes = 0;
  int unsigned received_bytes = 0;
  int unsigned started_packets = 0;
  int unsigned ended_packets = 0;
  int unsigned completions = 0;

  initial begin
    clk = 1'b0;
    forever #(HALF_PERIOD) clk = ~clk;
  end

  assign ulpi_bus = ulpi_data_oe ? ulpi_data_o : 8'hzz;
  assign ulpi_bus = phy_drive ? phy_data : 8'hzz;

  usb_ulpi_fs_frontend dut (
      .clk,
      .rst_n,
      .ulpi_data_i(ulpi_bus),
      .ulpi_dir,
      .ulpi_nxt,
      .ulpi_data_o,
      .ulpi_data_oe,
      .ulpi_stp,
      .tx_allow,
      .tx_valid,
      .tx_ready,
      .tx_data,
      .tx_last,
      .tx_abort,
      .tx_busy,
      .tx_done,
      .tx_status,
      .rx_start,
      .rx_valid,
      .rx_ready,
      .rx_data,
      .rx_end,
      .rx_error,
      .rx_cmd_valid,
      .rx_cmd
  );

  // Only stimulus and expectations change here. All observations and scorekeeping
  // happen at the rising edge, including acceptance of the final byte before STP.
  task automatic begin_cycle;
    @(negedge clk);
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    phy_drive = 1'b0;
    phy_data = 8'h00;
    tx_allow = 1'b0;
    tx_valid = 1'b0;
    tx_data = 8'h00;
    tx_last = 1'b0;
    tx_abort = 1'b0;
    rx_ready = 1'b1;
    want_oe = 1'b1;
    want_data_o = 8'h00;
    want_stp = 1'b0;
    want_ready = 1'b0;
    want_busy = 1'b0;
    want_done = 1'b0;
    want_status = 3'd0;
    want_start = 1'b0;
    want_valid = 1'b0;
    want_rx_data = 8'h00;
    want_end = 1'b0;
    want_error = 2'b00;
    want_cmd_valid = 1'b0;
    want_cmd = 8'h00;
  endtask

  task automatic finish_cycle(input string label_text);
    @(posedge clk);
    if ({ulpi_data_oe, ulpi_data_o, ulpi_stp, tx_ready, tx_busy} !==
        {want_oe, want_data_o, want_stp, want_ready, want_busy}) begin
      $fatal(1, "FAIL: %s link: oe/data/stp/ready/busy=%b/%h/%b/%b/%b expected %b/%h/%b/%b/%b",
             label_text, ulpi_data_oe, ulpi_data_o, ulpi_stp, tx_ready, tx_busy,
             want_oe, want_data_o, want_stp, want_ready, want_busy);
    end
    if ({rx_start, rx_valid, rx_data, rx_end, rx_error, rx_cmd_valid, rx_cmd} !==
        {want_start, want_valid, want_rx_data, want_end, want_error, want_cmd_valid, want_cmd}) begin
      $fatal(1, "FAIL: %s RX: start/valid/data/end/error/cmd_valid/cmd=%b/%b/%h/%b/%b/%b/%h expected %b/%b/%h/%b/%b/%b/%h",
             label_text, rx_start, rx_valid, rx_data, rx_end, rx_error, rx_cmd_valid, rx_cmd,
             want_start, want_valid, want_rx_data, want_end, want_error, want_cmd_valid, want_cmd);
    end
    if ((ulpi_data_oe && phy_drive) !== 1'b0) begin
      $fatal(1, "FAIL: %s simultaneous link and PHY data ownership", label_text);
    end
    if (want_oe) begin
      if (ulpi_bus !== want_data_o) $fatal(1, "FAIL: %s link bus data", label_text);
    end else if (phy_drive) begin
      if (ulpi_bus !== phy_data) $fatal(1, "FAIL: %s PHY bus data", label_text);
    end else begin
      if (ulpi_bus !== 8'hzz) $fatal(1, "FAIL: %s turnaround must release the bus", label_text);
    end
    checked_edges = checked_edges + 1;
    if (tx_valid && tx_ready) source_bytes = source_bytes + 1;
    if (rx_valid && rx_ready) received_bytes = received_bytes + 1;
    if (rx_start) started_packets = started_packets + 1;
    if (rx_end) ended_packets = ended_packets + 1;
    #1;
    if (tx_done !== want_done) begin
      $fatal(1, "FAIL: %s tx_done=%b expected %b", label_text, tx_done, want_done);
    end
    if (want_done && (tx_status !== want_status)) begin
      $fatal(1, "FAIL: %s tx_status=%d expected %d", label_text, tx_status, want_status);
    end
    if (tx_done) completions = completions + 1;
  endtask

  task automatic tx_cycle(
      input string label_text,
      input logic next_ready,
      input logic source_valid,
      input logic [7:0] source_data,
      input logic source_last,
      input logic source_abort,
      input logic [7:0] expected_data,
      input logic expected_ready,
      input logic expected_busy,
      input logic expected_stop,
      input logic expected_done,
      input logic [2:0] expected_status
  );
    begin_cycle();
    tx_allow = 1'b1;
    ulpi_nxt = next_ready;
    tx_valid = source_valid;
    tx_data = source_data;
    tx_last = source_last;
    tx_abort = source_abort;
    want_data_o = expected_data;
    want_ready = expected_ready;
    want_busy = expected_busy;
    want_stp = expected_stop;
    want_done = expected_done;
    want_status = expected_status;
    finish_cycle(label_text);
  endtask

  task automatic rx_cycle(
      input string label_text,
      input logic direction,
      input logic next_valid,
      input logic drive_data,
      input logic [7:0] bus_data,
      input logic sink_ready,
      input logic expected_oe,
      input logic expected_start,
      input logic expected_valid,
      input logic expected_end,
      input logic [1:0] expected_error,
      input logic expected_cmd
  );
    begin_cycle();
    ulpi_dir = direction;
    ulpi_nxt = next_valid;
    phy_drive = drive_data;
    phy_data = bus_data;
    rx_ready = sink_ready;
    want_oe = expected_oe;
    want_start = expected_start;
    want_valid = expected_valid;
    want_rx_data = expected_valid ? bus_data : 8'h00;
    want_end = expected_end;
    want_error = expected_error;
    want_cmd_valid = expected_cmd;
    want_cmd = expected_cmd ? bus_data : 8'h00;
    finish_cycle(label_text);
  endtask

  function automatic logic [7:0] pattern_byte(input int unsigned byte_number);
    pattern_byte = 8'((byte_number * 29) ^ 167);
  endfunction

  // The PHY independently stalls each held byte; the source keeps its next offer
  // stable. PID-only handshakes and payload/CRC bytes share the same last contract.
  task automatic send_packet(
      input logic [7:0] pid,
      input logic [7:0] command_byte,
      input int unsigned byte_count
  );
    logic [7:0] following_byte;
    logic following_valid;
    logic following_last;
    tx_cycle("TX launch", 0, 1, pid, byte_count == 0, 0, 8'h00, 1, 0, 0, 0, 0);
    following_valid = byte_count != 0;
    following_byte = following_valid ? pattern_byte(0) : 8'h00;
    following_last = byte_count == 1;
    tx_cycle("first command cycle", 0, following_valid, following_byte, following_last,
             0, command_byte, 0, 1, 0, 0, 0);
    for (int unsigned stall_index = 0; stall_index < 3; stall_index = stall_index + 1) begin
      tx_cycle("command NXT stall", 0, following_valid, following_byte, following_last,
               0, command_byte, 0, 1, 0, 0, 0);
    end
    tx_cycle("command accepted", 1, following_valid, following_byte, following_last,
             0, command_byte, following_valid, 1, 0, 0, 0);
    for (int unsigned byte_index = 0; byte_index < byte_count; byte_index = byte_index + 1) begin
      following_valid = (byte_index + 1) < byte_count;
      following_byte = following_valid ? pattern_byte(byte_index + 1) : 8'h00;
      following_last = (byte_index + 2) == byte_count;
      for (int unsigned stall_index = 0; stall_index < ((byte_index + byte_count) % 5);
           stall_index = stall_index + 1) begin
        tx_cycle("payload NXT stall", 0, following_valid, following_byte, following_last,
                 0, pattern_byte(byte_index), 0, 1, 0, 0, 0);
      end
      tx_cycle("payload accepted", 1, following_valid, following_byte, following_last,
               0, pattern_byte(byte_index), following_valid, 1, 0, 0, 0);
    end
    tx_cycle("normal STP independent of NXT", byte_count[0], 0, 8'h00, 0,
             0, 8'h00, 0, 1, 1, 1, 0);
    tx_cycle("completion is one cycle", 0, 0, 8'h00, 0, 0, 8'h00, 1, 0, 0, 0, 0);
  endtask

  // Distinguish abort on the final-byte edge from abort first asserted on the
  // following STP edge. Both still-busy edges must be able to force FF + STP.
  task automatic check_tx_termination(
      input logic with_payload,
      input logic abort_on_final,
      input logic abort_on_stp,
      input logic stop_nxt
  );
    logic [7:0] pid;
    logic [7:0] command_byte;
    logic [7:0] stop_data;
    logic [2:0] completion_status;
    string scenario;
    pid = with_payload ? 8'hc3 : 8'hd2;
    command_byte = with_payload ? 8'h43 : 8'h42;
    stop_data = (abort_on_final || abort_on_stp) ? 8'hff : 8'h00;
    completion_status = (abort_on_final || abort_on_stp) ? 3'd1 : 3'd0;
    scenario = $sformatf("termination payload=%b final_abort=%b STP_abort=%b NXT=%b",
                        with_payload, abort_on_final, abort_on_stp, stop_nxt);
    tx_cycle({scenario, " launch"}, 0, 1, pid, !with_payload, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle({scenario, " prime"}, 0, with_payload, 8'ha6, 1, 0, command_byte, 0, 1, 0, 0, 0);
    if (with_payload) begin
      tx_cycle({scenario, " command"}, 1, 1, 8'ha6, 1, 0, command_byte, 1, 1, 0, 0, 0);
      tx_cycle({scenario, " final payload"}, 1, 0, 0, 0, abort_on_final, 8'ha6, 0, 1, 0, 0, 0);
    end else begin
      tx_cycle({scenario, " final PID"}, 1, 0, 0, 0, abort_on_final, command_byte, 0, 1, 0, 0, 0);
    end
    tx_cycle({scenario, " STP"}, stop_nxt, 0, 0, 0, abort_on_stp,
             stop_data, 0, 1, 1, 1, completion_status);
    tx_cycle({scenario, " no repeated completion"}, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0);
  endtask

  initial begin
    #1000000;
    $fatal(1, "FAIL: bounded ULPI test timed out");
  end

  initial begin
    repeat (2) begin
      begin_cycle();
      want_oe = 1'b0;
      finish_cycle("reset releases DATA and STP");
    end
    begin_cycle();
    rst_n = 1'b1;
    tx_allow = 1'b1;
    want_oe = 1'b0;
    finish_cycle("first released edge acquires DIR only");

    begin_cycle();
    tx_valid = 1'b1;
    tx_data = 8'hd2;
    tx_last = 1'b1;
    finish_cycle("scheduler can withhold start authorization");
    // Literal TxCmd oracle: ULPI 1.1 table 6 / Microchip AN19.17 table 5-2.
    // These cover transport encodings, not speed-specific PID or packet legality.
    send_packet(8'hd2, 8'h42, 0);
    send_packet(8'hc3, 8'h43, 1);
    send_packet(8'h4b, 8'h4b, 2);
    send_packet(8'he1, 8'h41, 3);
    send_packet(8'h69, 8'h49, 17);
    send_packet(8'ha5, 8'h45, 0);
    send_packet(8'h2d, 8'h4d, 0);
    send_packet(8'h87, 8'h47, 0);
    send_packet(8'h0f, 8'h4f, 0);
    send_packet(8'h5a, 8'h4a, 0);
    send_packet(8'h1e, 8'h4e, 0);
    send_packet(8'h96, 8'h46, 0);
    send_packet(8'h3c, 8'h4c, 0);
    send_packet(8'h78, 8'h48, 0);
    send_packet(8'hb4, 8'h44, 0);
    send_packet(8'hc3, 8'h43, 66);

    tx_cycle("bad PID complement rejected", 0, 1, 8'ha3, 1, 0, 0, 1, 0, 0, 1, 4);
    tx_cycle("reserved PID zero rejected", 0, 1, 8'hf0, 1, 0, 0, 1, 0, 0, 1, 4);
    tx_cycle("invalid zero byte rejected", 0, 1, 8'h00, 1, 0, 0, 1, 0, 0, 1, 4);
    tx_cycle("bad PID does not leave a command", 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0);

    tx_cycle("start for allow deassertion", 0, 1, 8'h4b, 0, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("prime for allow deassertion", 0, 1, 8'h12, 1, 0, 8'h4b, 0, 1, 0, 0, 0);
    begin_cycle();
    ulpi_nxt = 1'b1;
    tx_valid = 1'b1;
    tx_data = 8'h12;
    tx_last = 1'b1;
    want_data_o = 8'h4b;
    want_ready = 1'b1;
    want_busy = 1'b1;
    finish_cycle("tx_allow only gates packet start");
    tx_cycle("last payload", 1, 0, 0, 0, 0, 8'h12, 0, 1, 0, 0, 0);
    tx_cycle("last payload STP", 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0);
    begin_cycle();
    tx_valid = 1'b1;
    tx_data = 8'hd2;
    tx_last = 1'b1;
    finish_cycle("local completion does not override scheduler gate");
    send_packet(8'hd2, 8'h42, 0);

    tx_cycle("underrun launch", 0, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("no next byte during prime", 0, 0, 0, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    repeat (4) tx_cycle("no underrun while stalled", 0, 0, 0, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    tx_cycle("underrun at command consumption", 1, 0, 0, 0, 0, 8'h43, 1, 1, 0, 0, 0);
    tx_cycle("FS/LS underrun FF plus STP", 1, 0, 0, 0, 0, 8'hff, 0, 1, 1, 1, 2);

    tx_cycle("payload underrun launch", 0, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("payload underrun prime", 0, 1, 8'h11, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    tx_cycle("load held payload", 1, 1, 8'h11, 0, 0, 8'h43, 1, 1, 0, 0, 0);
    repeat (3) tx_cycle("payload stable despite source gap", 0, 0, 0, 0, 0, 8'h11, 0, 1, 0, 0, 0);
    tx_cycle("payload underrun deadline", 1, 0, 0, 0, 0, 8'h11, 1, 1, 0, 0, 0);
    tx_cycle("late STP abort preserves selected underrun", 0, 0, 0, 0, 1, 8'hff, 0, 1, 1, 1, 2);

    tx_cycle("abort launch", 0, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("abort before PID accepted", 0, 0, 0, 0, 1, 8'h43, 0, 1, 0, 0, 0);
    repeat (3) tx_cycle("abort held until first acceptance", 0, 0, 0, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    tx_cycle("consume PID before aborting", 1, 0, 0, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    tx_cycle("explicit abort FF plus STP", 1, 0, 0, 0, 0, 8'hff, 0, 1, 1, 1, 1);

    tx_cycle("data abort launch", 0, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("data abort prime", 0, 1, 8'h22, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    tx_cycle("data abort command", 1, 1, 8'h22, 0, 0, 8'h43, 1, 1, 0, 0, 0);
    tx_cycle("abort latched during NXT stall", 0, 0, 0, 0, 1, 8'h22, 0, 1, 0, 0, 0);
    tx_cycle("abort survives pulse", 0, 0, 0, 0, 0, 8'h22, 0, 1, 0, 0, 0);
    tx_cycle("abort consumes no following offer", 1, 1, 8'h99, 1, 0, 8'h22, 0, 1, 0, 0, 0);
    tx_cycle("data abort termination", 0, 0, 0, 0, 0, 8'hff, 0, 1, 1, 1, 1);

    tx_cycle("abort on last launch", 0, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("abort on last prime", 0, 0, 0, 0, 0, 8'h42, 0, 1, 0, 0, 0);
    tx_cycle("abort wins over last", 1, 0, 0, 0, 1, 8'h42, 0, 1, 0, 0, 0);
    tx_cycle("abort last termination", 0, 0, 0, 0, 0, 8'hff, 0, 1, 1, 1, 1);
    tx_cycle("abort idle prevents acceptance", 1, 1, 8'hc3, 0, 1, 0, 0, 0, 0, 0, 0);

    for (int unsigned payload_case = 0; payload_case < 2; payload_case = payload_case + 1) begin
      for (int unsigned stop_nxt_case = 0; stop_nxt_case < 2; stop_nxt_case = stop_nxt_case + 1) begin
        check_tx_termination(payload_case[0], 0, 0, stop_nxt_case[0]);
        check_tx_termination(payload_case[0], 1, 0, stop_nxt_case[0]);
        check_tx_termination(payload_case[0], 0, 1, stop_nxt_case[0]);
        check_tx_termination(payload_case[0], 1, 1, stop_nxt_case[0]);
      end
    end

    tx_cycle("early DIR launch", 0, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0, 0);
    begin_cycle();
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b1;
    want_oe = 1'b0;
    want_busy = 1'b1;
    want_start = 1'b1;
    want_done = 1'b1;
    want_status = 3'd3;
    finish_cycle("DIR wins before command acceptance; turnaround has no byte");
    rx_cycle("immediate receive after early DIR", 1, 1, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("DIR fall ends receive, ignores NXT", 0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 0);
    rx_cycle("turnaround recovery", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    tx_cycle("command DIR launch", 0, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("command DIR prime", 0, 0, 0, 0, 0, 8'h42, 0, 1, 0, 0, 0);
    begin_cycle();
    ulpi_dir = 1'b1;
    want_oe = 1'b0;
    want_busy = 1'b1;
    want_done = 1'b1;
    want_status = 3'd3;
    finish_cycle("DIR aborts a stalled command without fabricating RX start");
    rx_cycle("post-abort status only", 1, 0, 1, 8'hc7, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("status ownership returns", 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0);
    rx_cycle("no automatic TX retry", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    tx_cycle("data DIR launch", 0, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("data DIR prime", 0, 1, 8'h33, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    tx_cycle("data DIR command", 1, 1, 8'h33, 0, 0, 8'h43, 1, 1, 0, 0, 0);
    begin_cycle();
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b1;
    tx_valid = 1'b1;
    tx_data = 8'h44;
    tx_last = 1'b1;
    want_oe = 1'b0;
    want_busy = 1'b1;
    want_start = 1'b1;
    want_done = 1'b1;
    want_status = 3'd3;
    finish_cycle("DIR beats simultaneous NXT and source offer");
    rx_cycle("PHY error after takeover", 1, 0, 1, 8'h3d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("takeover receive error retained", 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0);
    rx_cycle("data DIR recovery", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    tx_cycle("stop DIR launch", 0, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("stop DIR prime", 0, 0, 0, 0, 0, 8'h42, 0, 1, 0, 0, 0);
    tx_cycle("stop DIR command", 1, 0, 0, 0, 0, 8'h42, 0, 1, 0, 0, 0);
    begin_cycle();
    ulpi_dir = 1'b1;
    tx_abort = 1'b1;
    want_oe = 1'b0;
    want_busy = 1'b1;
    want_done = 1'b1;
    want_status = 3'd3;
    finish_cycle("DIR suppresses pending STP and wins over late abort");
    rx_cycle("stop DIR falling turnaround", 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0);
    rx_cycle("stop DIR recovery", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    // A queued source offer is kept stable while the PHY wins an idle-bus race.
    begin_cycle();
    tx_allow = 1'b1;
    tx_valid = 1'b1;
    tx_data = 8'hd2;
    tx_last = 1'b1;
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b1;
    want_oe = 1'b0;
    want_start = 1'b1;
    finish_cycle("idle DIR race accepts no TX byte");
    begin_cycle();
    tx_allow = 1'b1;
    tx_valid = 1'b1;
    tx_data = 8'hd2;
    tx_last = 1'b1;
    ulpi_dir = 1'b1;
    phy_drive = 1'b1;
    phy_data = 8'h0d;
    want_oe = 1'b0;
    want_end = 1'b1;
    want_cmd_valid = 1'b1;
    want_cmd = 8'h0d;
    finish_cycle("data-less RX while TX request waits");
    begin_cycle();
    tx_allow = 1'b1;
    tx_valid = 1'b1;
    tx_data = 8'hd2;
    tx_last = 1'b1;
    want_oe = 1'b0;
    finish_cycle("queued TX also waits for falling-DIR turnaround");
    send_packet(8'hd2, 8'h42, 0);

    // Consecutive status commands exercise all non-RxEvent fields without data.
    rx_cycle("status rising turnaround", 1, 0, 0, 8'hff, 0, 0, 0, 0, 0, 0, 0);
    rx_cycle("ID alt_int Vbus LineState", 1, 0, 1, 8'hc7, 0, 0, 0, 0, 0, 0, 1);
    rx_cycle("consecutive RxCmd", 1, 0, 1, 8'h8c, 0, 0, 0, 0, 0, 0, 1);
    rx_cycle("status falling turnaround", 0, 1, 0, 8'hff, 0, 0, 0, 0, 0, 0, 0);
    rx_cycle("status idle", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    rx_cycle("RX starts on DIR plus NXT, not DATA", 1, 1, 0, 8'hff, 1, 0, 1, 0, 0, 0, 0);
    rx_cycle("RX PID", 1, 1, 1, 8'hc3, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("RX NXT gap is RxCmd", 1, 0, 1, 8'h1d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("RX payload", 1, 1, 1, 8'h11, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("HostDisconnect does not invent RxActive", 1, 0, 1, 8'h2d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("RX continues after HostDisconnect code", 1, 1, 1, 8'h22, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("RxActive clear ends packet with DIR held", 1, 0, 1, 8'h0d, 1, 0, 0, 0, 1, 0, 1);
    rx_cycle("new packet with DIR still high", 1, 0, 1, 8'h5d, 1, 0, 1, 0, 0, 0, 1);
    rx_cycle("second packet PID", 1, 1, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("second packet ends on DIR fall", 0, 1, 0, 8'hff, 1, 0, 0, 0, 1, 0, 0);
    rx_cycle("RX idle after packets", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    rx_cycle("data-less turnaround", 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    rx_cycle("data-less start", 1, 0, 1, 8'h1d, 0, 0, 1, 0, 0, 0, 1);
    rx_cycle("repeated active command is not another start", 1, 0, 1, 8'h1d, 0, 0, 0, 0, 0, 0, 1);
    rx_cycle("data-less end without overflow", 1, 0, 1, 8'h0d, 0, 0, 0, 0, 1, 0, 1);
    rx_cycle("inactive HostDisconnect has no packet", 1, 0, 1, 8'h2d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("error-only start", 1, 0, 1, 8'h3d, 1, 0, 1, 0, 0, 0, 1);
    rx_cycle("error-only end", 1, 0, 1, 8'h0d, 1, 0, 0, 0, 1, 1, 1);
    rx_cycle("data-less falling turnaround", 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0);
    rx_cycle("data-less idle", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    rx_cycle("error packet starts", 1, 1, 0, 0, 1, 0, 1, 0, 0, 0, 0);
    rx_cycle("error packet PID", 1, 1, 1, 8'hc3, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("mid-packet RxError", 1, 0, 1, 8'h3d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("RxError stays sticky after active command", 1, 0, 1, 8'h1d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("subsequent data still provisional", 1, 1, 1, 8'hff, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("HostDisconnect does not clear RxError", 1, 0, 1, 8'h2d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("mid-packet error reported", 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0);
    rx_cycle("error recovery idle", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);
    rx_cycle("late error starts", 1, 1, 0, 0, 1, 0, 1, 0, 0, 0, 0);
    rx_cycle("late error PID", 1, 1, 1, 8'hc3, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("late error last data", 1, 1, 1, 8'haa, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("late error command", 1, 0, 1, 8'h3d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("late error reported at boundary", 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0);
    rx_cycle("late error idle", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    rx_cycle("overflow start cannot be stalled", 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0);
    rx_cycle("not-ready during RxCmd loses no byte", 1, 0, 1, 8'h1d, 0, 0, 0, 0, 0, 0, 1);
    rx_cycle("not-ready loses PID", 1, 1, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0);
    rx_cycle("ready resumes without replay", 1, 1, 1, 8'h11, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("overflow stays sticky", 1, 0, 1, 8'h1d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("overflow reported at end", 1, 0, 1, 8'h0d, 0, 0, 0, 0, 1, 2, 1);
    rx_cycle("fresh packet clears overflow", 1, 0, 1, 8'h1d, 1, 0, 1, 0, 0, 0, 1);
    rx_cycle("fresh packet data", 1, 1, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("fresh packet is clean", 1, 0, 1, 8'h0d, 1, 0, 0, 0, 1, 0, 1);
    rx_cycle("lost final byte start", 1, 0, 1, 8'h1d, 1, 0, 1, 0, 0, 0, 1);
    rx_cycle("lost final packet PID", 1, 1, 1, 8'hc3, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("sink loses final byte", 1, 1, 1, 8'h77, 0, 0, 0, 1, 0, 0, 0);
    rx_cycle("loss reaches immediate packet boundary", 1, 0, 1, 8'h0d, 1, 0, 0, 0, 1, 2, 1);
    rx_cycle("combined error start", 1, 0, 1, 8'h1d, 1, 0, 1, 0, 0, 0, 1);
    rx_cycle("combined error lost byte", 1, 1, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0);
    rx_cycle("combined PHY error", 1, 0, 1, 8'h3d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("combined errors reported", 1, 0, 1, 8'h0d, 1, 0, 0, 0, 1, 3, 1);
    rx_cycle("combined error turnaround", 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0);
    rx_cycle("combined error idle", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    // Deliberately exceeds any proposed small FIFO: every byte is checked on its
    // own edge. This tests the raw path, not USB CRC correctness or system HS use.
    rx_cycle("line-rate raw RX start", 1, 1, 0, 0, 1, 0, 1, 0, 0, 0, 0);
    for (int unsigned stream_index = 0; stream_index < 1027; stream_index = stream_index + 1) begin
      rx_cycle("consecutive raw RX byte", 1, 1, 1, pattern_byte(stream_index),
               1, 0, 0, 1, 0, 0, 0);
    end
    rx_cycle("line-rate raw RX end", 1, 0, 1, 8'h0d, 1, 0, 0, 0, 1, 0, 1);
    rx_cycle("gapped raw RX start without DIR edge", 1, 0, 1, 8'h1d, 1, 0, 1, 0, 0, 0, 1);
    for (int unsigned stream_index = 0; stream_index < 64; stream_index = stream_index + 1) begin
      for (int unsigned gap_index = 0; gap_index < (stream_index % 4); gap_index = gap_index + 1) begin
        rx_cycle("raw RX gap with not-ready sink", 1, 0, 1, 8'h1d, 0, 0, 0, 0, 0, 0, 1);
      end
      rx_cycle("gapped raw RX byte", 1, 1, 1, pattern_byte(stream_index), 1, 0, 0, 1, 0, 0, 0);
    end
    rx_cycle("gapped raw RX end on DIR", 0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 0);
    rx_cycle("gapped raw RX idle", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    tx_cycle("reset mid-TX launch", 0, 1, 8'hc3, 0, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("reset mid-TX prime", 0, 1, 8'h55, 0, 0, 8'h43, 0, 1, 0, 0, 0);
    tx_cycle("reset mid-TX command", 1, 1, 8'h55, 0, 0, 8'h43, 1, 1, 0, 0, 0);
    begin_cycle();
    rst_n = 1'b0;
    ulpi_nxt = 1'b1;
    tx_valid = 1'b1;
    tx_data = 8'h66;
    tx_last = 1'b1;
    want_oe = 1'b0;
    finish_cycle("reset cancels held TX without fake completion");
    begin_cycle();
    rst_n = 1'b1;
    want_oe = 1'b0;
    finish_cycle("TX reset reacquires bus");
    send_packet(8'hd2, 8'h42, 0);

    tx_cycle("reset pending STP launch", 0, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0, 0);
    tx_cycle("reset pending STP prime", 0, 0, 0, 0, 0, 8'h42, 0, 1, 0, 0, 0);
    tx_cycle("reset pending STP command", 1, 0, 0, 0, 0, 8'h42, 0, 1, 0, 0, 0);
    begin_cycle();
    rst_n = 1'b0;
    ulpi_nxt = 1'b1;
    want_oe = 1'b0;
    finish_cycle("reset suppresses pending STP and completion");
    begin_cycle();
    rst_n = 1'b1;
    want_oe = 1'b0;
    finish_cycle("pending STP reset reacquires bus");
    send_packet(8'hd2, 8'h42, 0);

    rx_cycle("reset mid-RX start", 1, 1, 0, 0, 1, 0, 1, 0, 0, 0, 0);
    rx_cycle("reset mid-RX error", 1, 0, 1, 8'h3d, 1, 0, 0, 0, 0, 0, 1);
    rx_cycle("reset mid-RX overflow", 1, 1, 1, 8'haa, 0, 0, 0, 1, 0, 0, 0);
    begin_cycle();
    rst_n = 1'b0;
    ulpi_dir = 1'b1;
    ulpi_nxt = 1'b1;
    phy_drive = 1'b1;
    phy_data = 8'hbb;
    want_oe = 1'b0;
    finish_cycle("RX reset suppresses bytes and end events");
    begin_cycle();
    rst_n = 1'b1;
    ulpi_dir = 1'b1;
    phy_drive = 1'b1;
    phy_data = 8'h1d;
    want_oe = 1'b0;
    finish_cycle("RX reset acquisition ignores first status");
    rx_cycle("new active command after RX reset", 1, 0, 1, 8'h1d, 1, 0, 1, 0, 0, 0, 1);
    rx_cycle("new RX data after reset", 1, 1, 1, 8'hd2, 1, 0, 0, 1, 0, 0, 0);
    rx_cycle("reset cleared both error latches", 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0);
    rx_cycle("final idle", 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0);

    $display("Checked %0d rising edges, %0d TX source bytes, %0d RX sink bytes, %0d RX starts/%0d ends, %0d TX completions",
             checked_edges, source_bytes, received_bytes, started_packets, ended_packets, completions);
    $display("PASS");
    $finish;
  end
endmodule
