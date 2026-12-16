// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_usb_ulpi_fs_device_phy;
  logic clk = 1'b0;
  initial forever #5 clk = !clk;
  logic rst_n = 1'b0;
  logic [7:0] ulpi_data_i = 8'h00;
  logic ulpi_dir = 1'b0;
  logic ulpi_nxt = 1'b0;
  logic [7:0] ulpi_data_o;
  logic ulpi_data_oe;
  logic ulpi_stp;
  logic register_busy;
  logic ready;
  logic [1:0] error;
  logic attached;
  logic bus_reset;
  int cycles = 0;
  int base_cycle;
`ifdef ULPI_NETLIST
  usb_ulpi_fs_device_phy dut (
`else
  usb_ulpi_fs_device_phy #(.CONFIG_TIMEOUT_CYCLES(64)) dut (
`endif
      .clk, .rst_n, .attach_enable(1'b1), .tx_busy(1'b0),
      .rx_cmd_valid(1'b0), .rx_cmd(8'h00), .ulpi_data_i, .ulpi_dir, .ulpi_nxt,
      .ulpi_data_o, .ulpi_data_oe, .ulpi_stp, .register_busy, .ready, .error, .attached, .bus_reset
  );
  initial begin #20000; $fatal(1, "FAIL: PHY control test deadline"); end
  initial forever begin
    @(posedge clk);
    if (rst_n) cycles = cycles + 1;
    else cycles = 0;
    $display("TRACE %0d %b %02x %b %b %b %b %b %b %b", cycles, rst_n, ulpi_data_o,
             ulpi_data_oe, ulpi_stp, register_busy, ready, error, attached, bus_reset);
    if ((!rst_n || ulpi_dir) && (ulpi_data_oe || ulpi_stp))
      $fatal(1, "FAIL: PHY register bus ownership");
  end
  task automatic reset_dut;
    @(negedge clk); rst_n = 1'b0; ulpi_dir = 1'b0; ulpi_nxt = 1'b0;
    repeat (4) @(negedge clk);
    rst_n = 1'b1;
  endtask
  task automatic wait_byte(input logic [7:0] wanted);
    int waited;
    waited = 0;
    while ((!ulpi_data_oe || ulpi_data_o != wanted) && waited < 40) begin
      @(negedge clk); waited = waited + 1;
    end
    if (!ulpi_data_oe || ulpi_data_o !== wanted) $fatal(1, "FAIL: missing PHY command %02x", wanted);
  endtask
  task automatic ack_command(input logic [7:0] wanted);
    wait_byte(wanted);
    repeat (2) @(negedge clk);
    ulpi_nxt = 1'b1;
    @(negedge clk); ulpi_nxt = 1'b0;
  endtask
  task automatic finish_write(input logic [7:0] value_byte);
    if (ulpi_data_o !== value_byte || ulpi_stp) $fatal(1, "FAIL: wrong pending register data");
    ulpi_nxt = 1'b1;
    @(negedge clk); ulpi_nxt = 1'b0;
    if (!ulpi_stp) $fatal(1, "FAIL: missing accepted register write STP");
    @(negedge clk);
  endtask
  task automatic first_write;
    ack_command(8'h8a); finish_write(8'h00); base_cycle = cycles;
  endtask
  task automatic failed;
    repeat (3) @(negedge clk);
    if (ready || attached || register_busy || error != 1 || ulpi_data_oe || ulpi_stp)
      $fatal(1, "FAIL: expired register operation did not fail after legal termination");
  endtask
  initial begin
    // Deadline before command acceptance cannot turn an offered command into NOP.
    reset_dut(); wait_byte(8'h8a);
    while (cycles < 70) begin
      @(negedge clk);
      if (ulpi_data_o !== 8'h8a || ulpi_stp) $fatal(1, "FAIL: deadline changed held command");
    end
    if (error != 1) $fatal(1, "FAIL: missing command deadline error");
    ulpi_nxt = 1'b1; @(negedge clk); ulpi_nxt = 1'b0;
    repeat (5) @(negedge clk);
    finish_write(8'h00); failed();

    // Acknowledged 84 must retain 41, even long after its deadline.
    reset_dut(); first_write(); ack_command(8'h84);
    while (cycles < base_cycle + 75) begin
      @(negedge clk);
      if (ulpi_data_o !== 8'h41 || ulpi_stp) $fatal(1, "FAIL: deadline corrupted Function Control data");
    end
    if (error != 1) $fatal(1, "FAIL: missing data deadline error");
    finish_write(8'h41); failed();

    // Acceptance on the exact deadline edge must still accept 41 and then STP.
    reset_dut(); first_write(); ack_command(8'h84);
    while (cycles < base_cycle + 63) @(negedge clk);
    if (error != 0 || ulpi_data_o !== 8'h41) $fatal(1, "FAIL: early timeout/data mutation");
    ulpi_nxt = 1'b1;
    @(negedge clk); ulpi_nxt = 1'b0;
    if (error != 1 || !ulpi_stp) $fatal(1, "FAIL: exact-edge deadline/ack handling");
    @(negedge clk); failed();

    // DIR preempts a timed-out write without illegal STP or extra data.
    reset_dut(); first_write(); ack_command(8'h84);
    while (cycles < base_cycle + 70) @(negedge clk);
    ulpi_dir = 1'b1;
    @(negedge clk);
    if (ulpi_data_oe || ulpi_stp || error != 1) $fatal(1, "FAIL: expired DIR takeover");
    ulpi_dir = 1'b0; failed();

    // A wrong readable setup register must prevent attachment.
    reset_dut(); first_write(); ack_command(8'h84); finish_write(8'h41);
    ack_command(8'h8d); finish_write(8'h02);
    ack_command(8'h90); finish_write(8'h02);
    ack_command(8'hca);
    ulpi_dir = 1'b1; @(negedge clk); ulpi_data_i = 8'h01; @(negedge clk);
    ulpi_dir = 1'b0; repeat (3) @(negedge clk);
    if (error != 2 || ready || attached || register_busy) $fatal(1, "FAIL: PHY readback mismatch not rejected");
    $display("PASS"); $finish;
  end
endmodule
