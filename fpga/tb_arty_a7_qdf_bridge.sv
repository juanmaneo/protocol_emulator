// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_arty_a7_qdf_bridge;
  localparam int BAUD = 100;
  logic clk = 0;
  always #5 clk = ~clk;
  logic rst_n = 0;
  logic rx = 1;
  wire tx, tt_clk, tt_rst_n, tt_load, host_drive, host_select, host_step, host_mosi;
  wire [7:0] ui, uo, uio_out, uio_oe;
  wire [7:0] uio_in = {3'b0, host_drive && host_mosi, host_drive && host_step, host_drive && host_select, 1'b0, tt_load};
  logic suppress_done = 0;
  arty_a7_qdf_bridge #(.UART_CLKS_PER_BIT(BAUD), .RX_GAP_CLOCKS(20000)) bridge (
      .clk, .rst_n, .uart_rx(rx), .uart_tx(tx), .tt_clk, .tt_rst_n,
      .tt_ui(ui), .tt_load, .host_drive, .host_select, .host_step, .host_mosi,
      .host_done(uio_out[5] && !suppress_done), .host_miso(uio_out[6])
  );
  tt_um_protocol_emulator dut (
      .clk(tt_clk), .rst_n(tt_rst_n), .ena(1'b1), .ui_in(ui), .uo_out(uo), .uio_in, .uio_out, .uio_oe
  );
  logic [15:0] imem [0:63];
  logic [7:0] packet [0:511];
  string imem_path;
  integer seq_id = 0;
  integer frames = 0;
  integer bits_seen = 0;
  integer tt_cycles = 0;
  integer last_edge = 0;
  integer min_phase = 1000000;
  integer frame_start = 0;
  integer frame_cycles = 0;
  logic capture = 0;
  logic prev_cs = 1;
  logic prev_sck = 0;
  logic [7:0] received = 0;
  logic [7:0] reply [0:9];
  integer reply_count = 0;
  integer max_done_ticks = 0;
  integer done_ticks = 0;

  function automatic [15:0] crc_byte(input logic [15:0] initial_crc, input logic [7:0] data);
    logic [15:0] crc;
    crc = initial_crc ^ {data, 8'h00};
    for (integer b=0; b<8; b++) crc = crc[15] ? (crc<<1)^16'h1021 : crc<<1;
    return crc;
  endfunction
  function automatic [7:0] reverse(input logic [7:0] data);
    for (integer b=0; b<8; b++) reverse[b] = data[7-b];
  endfunction

  // Independent receiver observes only production pins, including all byte and
  // CS boundaries. No hierarchical memory reads or writes are used anywhere.
  always @(negedge tt_clk) begin
    tt_cycles = tt_cycles + 1;
    if (host_drive && uio_oe[4:2] !== 3'b000) $fatal(1, "FAIL: bus contention during host turnaround");
    if (host_select && !host_step && !uio_out[5]) done_ticks = done_ticks + 1;
    else if (uio_out[5]) begin
      if (done_ticks > max_done_ticks) max_done_ticks = done_ticks;
      done_ticks = 0;
    end else done_ticks = 0;
    if (capture) begin
      if (tt_load || !tt_rst_n) $fatal(1, "FAIL: runtime refill reset the CPU");
      if (!prev_cs && prev_sck && uo[1] && received[0] !== uo[0])
        $fatal(1, "FAIL: DATA changed while SCK high");
      if (prev_cs && !uo[2]) begin
        bits_seen = 0;
        frame_start = tt_cycles;
        last_edge = tt_cycles;
      end
      if (!uo[2] && prev_sck != uo[1]) begin
        if (tt_cycles-last_edge < min_phase) min_phase = tt_cycles-last_edge;
        last_edge = tt_cycles;
      end
      if (!uo[2] && !prev_sck && uo[1]) begin
        received = {received[6:0], uo[0]};
        if (bits_seen >= 4096) $fatal(1, "FAIL: extra QDF bit");
        if (bits_seen % 8 == 7 && received !== packet[bits_seen/8])
          $fatal(1, "FAIL: QDF byte %0d got %02x expected %02x", bits_seen/8, received, packet[bits_seen/8]);
        bits_seen = bits_seen + 1;
      end
      if (!prev_cs && uo[2]) begin
        if (tt_cycles-last_edge < 50) $fatal(1, "FAIL: CS hold too short");
        if (bits_seen != 4096 || uo[1]) $fatal(1, "FAIL: packet length/CS boundary");
        frame_cycles = tt_cycles-frame_start;
        frames = frames + 1;
      end
      prev_cs = uo[2];
      prev_sck = uo[1];
    end
  end

  task automatic uart_byte(input logic [7:0] data);
    @(negedge clk); rx = 0;
    repeat (BAUD) @(negedge clk);
    for (integer b=0; b<8; b++) begin
      rx = data[b]; repeat (BAUD) @(negedge clk);
    end
    rx = 1; repeat (BAUD) @(negedge clk);
  endtask
  initial begin
    forever begin
      @(negedge tx);
      repeat (BAUD+BAUD/2) @(negedge clk);
      for (integer b=0; b<8; b++) begin
        reply[reply_count][b] = tx;
        repeat (BAUD) @(negedge clk);
      end
      if (tx !== 1'b1) $fatal(1, "FAIL: UART stop bit");
      reply_count = reply_count+1;
      if (reply_count > 10) $fatal(1, "FAIL: unsolicited UART response");
    end
  end
  task automatic command(input logic [7:0] opcode, input logic [31:0] data,
                         input logic corrupt_crc, input logic [7:0] status,
                         output logic [15:0] result);
    logic [7:0] request_bytes [0:9];
    logic [15:0] crc;
    integer limit;
    request_bytes[0] = 8'ha5;
    request_bytes[1] = opcode;
    request_bytes[2] = 8'(seq_id);
    request_bytes[3] = 8'(seq_id>>8);
    for (integer b=0; b<4; b++) request_bytes[b+4] = data[b*8 +: 8];
    crc = 16'hffff;
    for (integer b=0; b<8; b++) crc = crc_byte(crc, request_bytes[b]);
    request_bytes[8] = crc[7:0]; request_bytes[9] = crc[15:8] ^ {7'b0, corrupt_crc};
    reply_count = 0;
    for (integer b=0; b<10; b++) uart_byte(request_bytes[b]);
    limit = 0;
    while (reply_count != 10 && limit < 50000) begin @(negedge clk); limit++; end
    if (reply_count != 10) $fatal(1, "FAIL: response timeout opcode %02x", opcode);
    if (reply[0] !== 8'h5a || reply[1] !== opcode || reply[2] !== request_bytes[2] || reply[3] !== request_bytes[3] || reply[6] !== 0 || reply[7] !== status)
      $fatal(1, "FAIL: response identity/status opcode %02x status %02x", opcode, reply[7]);
    crc = 16'hffff;
    for (integer b=0; b<8; b++) crc = crc_byte(crc, reply[b]);
    if ({reply[9], reply[8]} !== crc) $fatal(1, "FAIL: response CRC");
    result = {reply[5], reply[4]};
    seq_id++;
    repeat (BAUD*2) @(negedge clk);
  endtask
  task automatic write_cell(input integer address, input logic [15:0] data);
    logic [15:0] result;
    command(3, 32'h400000 | (32'(address)<<16) | {16'b0,data}, 0, 0, result);
    if (result !== data) $fatal(1, "FAIL: write echo cell %0d", address);
  endtask
  task automatic wait_status(input logic [15:0] expected);
    logic [15:0] result;
    integer polls;
    result = 16'hffff;
    polls = 0;
    while (result != expected && polls < 500) begin
      command(3, 32'h80000, 0, 0, result);
      polls++;
    end
    if (result !== expected) $fatal(1, "FAIL: firmware status timeout expected %0d got %0d", expected, result);
  endtask
  initial begin : run
    logic [15:0] result;
    logic [15:0] crc;
    logic [31:0] word_data;
    integer count;
    integer start_cycles;
    if (!$value$plusargs("IMEM=%s", imem_path)) $fatal(1, "FAIL: missing IMEM");
    $readmemh(imem_path, imem);
    // Valid forward-compatible packet with two unknown messages, exact 512B.
    for (integer b=0; b<512; b++) packet[b] = 8'(b);
    packet[0]=0; packet[1]=2; packet[2]=2; packet[3]=1;
    packet[16]=255; packet[17]=8'h7a;
    packet[271]=239; packet[272]=8'h7b;
    crc=16'hffff;
    for (integer b=0; b<510; b++) crc=crc_byte(crc, packet[b]);
    packet[510]=crc[7:0]; packet[511]=crc[15:8];
    repeat (20) @(negedge clk); rst_n=1;
    command(2, 0, 0, 2, result); // Incomplete IMEM must never boot.
    command(3, 0, 0, 2, result); // No pin drive before enable.
    command(99, 0, 0, 2, result);
    command(1, 32'hffffffff, 0, 2, result);
    command(1, 0, 1, 1, result); // CRC corruption cannot stage a word.
    uart_byte(8'ha5); uart_byte(1); // Incomplete frame expires, no pin effects.
    repeat (21000) @(negedge clk);
    for (integer index=0; index<64; index++) command(1, (32'(index)<<16) | {16'b0, imem[index]}, 0, 0, result);
    command(2, 0, 0, 0, result);
    if (!tt_rst_n || !tt_load || !host_drive) $fatal(1, "FAIL: boot pin state");
    write_cell(8,0); write_cell(9,0);
    write_cell(63,16'ha55a);
    command(4,0,0,0,result);
    wait_status(1);
    capture=1;
    prev_cs=uo[2]; prev_sck=uo[1];
    start_cycles=tt_cycles;
    for (integer chunk=0; chunk<57; chunk++) begin
      wait_status(1);
      if (chunk == 3) repeat (10000) @(negedge clk);
      for (integer slot=0; slot<3; slot++) begin
        word_data=0;
        count=0;
        for (integer b=0; b<3; b++) begin
          if (chunk*9+slot*3+b < 512) begin
            word_data[b*8 +: 8]=reverse(packet[chunk*9+slot*3+b]);
            count++;
          end
        end
        if (count != 0) word_data[count*8]=1;
        write_cell(slot*2, word_data[15:0]); write_cell(slot*2+1, word_data[31:16]);
      end
      write_cell(6, chunk==56 ? 16'd1 : 16'd0); write_cell(7,0);
      command(5,1,0,0,result);
      wait_status(2);
      command(5,0,0,0,result);
    end
    wait_status(1);
    command(3, 32'h3f0000, 0, 0, result);
    if (result !== 16'ha55a) $fatal(1, "FAIL: serializer exceeded its mailbox SRAM");
    command(3, 32'h90000, 0, 0, result);
    if (result !== 0) $fatal(1, "FAIL: status high half changed");
    if (frames != 1 || min_phase < 50) $fatal(1, "FAIL: frame/minimum phase");
    $display("512 bytes, 57 refills: total=%0d TT cycles, CS-low=%0d, min phase=%0d, max DONE wait=%0d", tt_cycles-start_cycles, frame_cycles, min_phase, max_done_ticks);
    // A missing physical DONE faults deterministically, deselects and resets CPU
    // with LOAD, without inventing a successful acknowledgement.
    capture=0; suppress_done=1;
    command(3, 32'h80000, 0, 3, result);
    if (!tt_load || host_select || host_step) $fatal(1, "FAIL: timeout did not stop/deselect");
    $display("PASS");
    $finish;
  end
  initial begin
    #500000000;
    $fatal(1, "FAIL: global simulation watchdog");
  end
endmodule
