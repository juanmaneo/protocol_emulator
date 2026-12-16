// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_usb_ulpi_phy_config #(
    parameter bit LOW_SPEED = 1'b0
);
  logic clk = 1'b0;
  initial forever #5 clk = !clk;
  logic rst_n = 1'b0;
  logic [7:0] ulpi_data_i = 8'h00;
  logic ulpi_dir = 1'b0;
  logic ulpi_nxt = 1'b0;
  logic [7:0] ulpi_data_o;
  logic ulpi_data_oe;
  logic ulpi_stp;
  logic ready;
  logic [1:0] error;
  int edges = 0;
  int config_cycles = 0;
  localparam int DEADLINE_CYCLES = 160;
  localparam logic [7:0] FUNCTION_VALUE = LOW_SPEED ? 8'h46 : 8'h45;
`ifdef ULPI_NETLIST
  usb_ulpi_phy_config dut (
`else
  usb_ulpi_phy_config #(.LOW_SPEED(LOW_SPEED), .TIMEOUT_CYCLES(DEADLINE_CYCLES)) dut (
`endif
      .clk, .rst_n, .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o, .ulpi_data_oe, .ulpi_stp, .ready, .error
  );
  initial forever begin
    @(posedge clk);
    edges = edges + 1;
    if (!rst_n) config_cycles = 0;
    else config_cycles = config_cycles + 1;
    $display("TRACE config %0d %b %02x %b %b %b %b", edges, rst_n,
             ulpi_data_o, ulpi_data_oe, ulpi_stp, ready, error);
    if ((!rst_n || ulpi_dir) && ({ulpi_data_oe, ulpi_stp} !== 2'b00))
      $fatal(1, "FAIL: reset/DIR must suppress register drive and STP");
  end
  initial begin
    #20000;
    $fatal(1, "FAIL: config bench deadline");
  end
  task automatic reset_link;
    @(negedge clk);
    rst_n = 1'b0;
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    repeat (3) @(negedge clk);
    rst_n = 1'b1;
  endtask
  task automatic find_command(input logic [7:0] command_byte);
    int cycles;
    cycles = 0;
    while (!(ulpi_data_oe && (ulpi_data_o == command_byte)) && cycles < 20) begin
      @(negedge clk);
      cycles = cycles + 1;
    end
    if (!ulpi_data_oe || (ulpi_data_o !== command_byte))
      $fatal(1, "FAIL: expected immediate command %02x, got %02x", command_byte, ulpi_data_o);
    // Cover the mandatory prime cycle and a genuine NXT stall.
    repeat (3) begin
      @(negedge clk);
      if (ulpi_data_o !== command_byte || ulpi_stp !== 1'b0)
        $fatal(1, "FAIL: register command changed during NXT stall");
    end
  endtask
  task automatic write_reg(input logic [7:0] cmd, input logic [7:0] data_byte,
                           input bit stop_takeover);
    find_command(cmd);
    ulpi_nxt = 1'b1;
    @(negedge clk);
    ulpi_nxt = 1'b0;
    repeat (3) begin
      if (ulpi_data_o !== data_byte || ulpi_stp !== 1'b0)
        $fatal(1, "FAIL: wrong/stalled register write data");
      @(negedge clk);
    end
    ulpi_nxt = 1'b1;
    @(negedge clk);
    ulpi_nxt = 1'b0;
    if (ulpi_stp !== 1'b1 || ulpi_data_o !== 8'h00)
      $fatal(1, "FAIL: register write must terminate with 00+STP");
    if (stop_takeover) ulpi_dir = 1'b1;
    @(negedge clk);
    ulpi_dir = 1'b0;
  endtask
  task automatic read_reg(input logic [7:0] cmd, input logic [7:0] data_byte,
                          input int preempt_stage);
    find_command(cmd);
    ulpi_nxt = 1'b1;
    @(negedge clk);
    ulpi_dir = 1'b1;
    ulpi_nxt = (preempt_stage == 1);
    @(negedge clk);
    ulpi_nxt = (preempt_stage == 2);
    ulpi_data_i = data_byte;
    @(negedge clk);
    ulpi_dir = 1'b0;
    ulpi_nxt = 1'b0;
    ulpi_data_i = 8'h00;
    @(negedge clk);
  endtask
  task automatic before_deadline;
    while (config_cycles < DEADLINE_CYCLES - 1) @(negedge clk);
    if (error !== 2'd0 || ready !== 1'b0)
      $fatal(1, "FAIL: configuration deadline fired before its specified edge");
  endtask
  task automatic check_timed_out;
    if (config_cycles < DEADLINE_CYCLES || error !== 2'd1 || ready !== 1'b0)
      $fatal(1, "FAIL: deadline must latch failure on the specified edge, including an ACK edge");
  endtask
  task automatic check_function_offer;
    if (ulpi_data_oe !== 1'b1 || ulpi_data_o !== FUNCTION_VALUE || ulpi_stp !== 1'b0)
      $fatal(1, "FAIL: timed-out Function Control write must preserve its outstanding data");
  endtask
  task automatic check_retired;
    repeat (3) begin
      @(negedge clk);
      check_timed_out();
      if (ulpi_data_o !== 8'h00 || ulpi_stp !== 1'b0)
        $fatal(1, "FAIL: timed-out access must retire without issuing another command");
    end
  endtask
  task automatic deadline_during_write(input int scenario);
    reset_link();
    write_reg(8'h8a, 8'h00, 1'b0);
    find_command(8'h84);
    ulpi_nxt = 1'b1;
    @(negedge clk);
    ulpi_nxt = 1'b0;
    check_function_offer();
    if (scenario == 4) begin
      while (config_cycles < DEADLINE_CYCLES - 2) @(negedge clk);
      ulpi_nxt = 1'b1;
      @(negedge clk);
      ulpi_nxt = 1'b0;
      if (ulpi_stp !== 1'b1 || ulpi_data_o !== 8'h00)
        $fatal(1, "FAIL: write stop must be offered before the deadline edge");
    end
    before_deadline();
    if (scenario == 1) ulpi_nxt = 1'b1;
    if (scenario == 3) begin
      ulpi_dir = 1'b1;
      ulpi_nxt = 1'b1;
    end
    @(negedge clk);
    check_timed_out();
    if (scenario == 0 || scenario == 2) begin
      repeat (3) begin
        check_function_offer();
        @(negedge clk);
      end
      if (scenario == 2) ulpi_dir = 1'b1;
      ulpi_nxt = 1'b1;
      // Check what the PHY will actually accept, before advancing the edge.
      if (scenario == 0) check_function_offer();
      @(negedge clk);
    end
    if (scenario == 0 || scenario == 1) begin
      if (ulpi_stp !== 1'b1 || ulpi_data_o !== 8'h00 || ulpi_data_oe !== 1'b1)
        $fatal(1, "FAIL: deadline/late data ACK must still be followed by 00+STP");
      ulpi_nxt = 1'b0;
      @(negedge clk);
    end
    if (scenario == 2 || scenario == 3) begin
      if (ulpi_data_oe !== 1'b0 || ulpi_stp !== 1'b0)
        $fatal(1, "FAIL: deadline preemption must relinquish the bus without STP");
      ulpi_dir = 1'b0;
      ulpi_nxt = 1'b0;
    end
    check_retired();
  endtask
  initial begin
    reset_link();
    find_command(8'h8a);
    ulpi_dir = 1'b1;
    repeat (3) @(negedge clk);
    ulpi_dir = 1'b0;
    write_reg(8'h8a, 8'h00, 1'b1);
    write_reg(8'h84, FUNCTION_VALUE, 1'b0);
    read_reg(8'hca, 8'h80, 1);
    read_reg(8'hca, 8'h80, 2);
    read_reg(8'hca, 8'h80, 0);
    read_reg(8'hc4, FUNCTION_VALUE, 0);
    if (ready !== 1'b1 || error !== 2'b00)
      $fatal(1, "FAIL: verified configuration did not enable transport");
    repeat (4) @(negedge clk);
    if (ulpi_stp !== 1'b0 || ulpi_data_o !== 8'h00)
      $fatal(1, "FAIL: configuration repeated after success");

    reset_link();
    write_reg(8'h8a, 8'h00, 1'b0);
    write_reg(8'h84, FUNCTION_VALUE, 1'b0);
    read_reg(8'hca, 8'h01, 0);
    if (ready !== 1'b0 || error !== 2'd2)
      $fatal(1, "FAIL: readback mismatch must fail closed");
    repeat (4) @(negedge clk);
    if (error !== 2'd2) $fatal(1, "FAIL: mismatch must stay latched");

    // No command may begin after expiry while the PHY owns the bus.
    reset_link();
    ulpi_dir = 1'b1;
    before_deadline();
    @(negedge clk);
    check_timed_out();
    ulpi_dir = 1'b0;
    check_retired();

    // Even command acceptance on the deadline must drain the complete write.
    reset_link();
    find_command(8'h8a);
    before_deadline();
    ulpi_nxt = 1'b1;
    @(negedge clk);
    check_timed_out();
    ulpi_nxt = 1'b0;
    repeat (3) begin
      if (ulpi_data_o !== 8'h00 || ulpi_stp !== 1'b0)
        $fatal(1, "FAIL: deadline command ACK skipped its write data phase");
      @(negedge clk);
    end
    ulpi_nxt = 1'b1;
    @(negedge clk);
    if (ulpi_stp !== 1'b1) $fatal(1, "FAIL: timed-out accepted command lost its write STP");
    ulpi_nxt = 1'b0;
    @(negedge clk);
    check_retired();

    // Unaccepted nonzero commands, not just data, remain stable after timeout.
    reset_link();
    write_reg(8'h8a, 8'h00, 1'b0);
    find_command(8'h84);
    before_deadline();
    @(negedge clk);
    check_timed_out();
    repeat (3) begin
      if (ulpi_data_o !== 8'h84 || ulpi_stp !== 1'b0 || ulpi_data_oe !== 1'b1)
        $fatal(1, "FAIL: deadline corrupted an outstanding register command");
      @(negedge clk);
    end
    ulpi_nxt = 1'b1;
    @(negedge clk);
    check_function_offer();
    ulpi_nxt = 1'b0;
    repeat (3) @(negedge clk);
    check_function_offer();
    ulpi_nxt = 1'b1;
    @(negedge clk);
    if (ulpi_stp !== 1'b1) $fatal(1, "FAIL: late command/data acceptance lost STP");
    ulpi_nxt = 1'b0;
    @(negedge clk);
    check_retired();

    // Late ACK, exact-deadline ACK, late/exact preemption, and STP at expiry.
    for (int scenario = 0; scenario < 5; scenario = scenario + 1)
      deadline_during_write(scenario);

    reset_link();
    write_reg(8'h8a, 8'h00, 1'b0);
    find_command(8'h84);
    ulpi_nxt = 1'b1;
    @(negedge clk);
    ulpi_nxt = 1'b0;
    ulpi_dir = 1'b1;
    @(negedge clk);
    ulpi_dir = 1'b0;
    write_reg(8'h84, FUNCTION_VALUE, 1'b0);
    find_command(8'hca);
    reset_link();
    if (ready !== 1'b0 || error !== 2'b00)
      $fatal(1, "FAIL: reset must flush active configuration/error");
    $display("PASS");
    $finish;
  end
endmodule
