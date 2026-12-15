// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking test of the Arty A7 top, one Matriochki brick. SW3 holds the brick in reset while
// the bench streams commands over the USB-UART, one bit per 16 clocks, so every byte goes through
// arty_a7_uart_rx and arty_a7_brick_loader. The bench configures the single eFPGA and loads the
// program named by +IMEM=<file> (one hex word per line, no comments), then drops SW3. The OLED and
// SPI monitors check the SSD1331 init, two complete waveform images and the first two Mode-0 SPI
// frames on JC. Last, the bench loads a program that traps and checks the trap outputs.
module tb_arty_a7_top;
  localparam int POWER_WAIT_CYCLES = 1000;
  localparam int RESET_CYCLES = 320;
  localparam int RESET_RECOVERY_CYCLES = 300;
  localparam int CLEAR_WAIT_CYCLES = 100;
  localparam int VCC_WAIT_CYCLES = 1000;
  localparam int DISPLAY_WAIT_CYCLES = 1000;
  localparam int UART_CLKS_PER_BIT = 16;
  localparam int SETUP_BYTES = 51;
  localparam int PIXEL_BYTES = 96 * 64 * 2;
  localparam int REFRESH_WAIT_CYCLES = 100;
  localparam int TOTAL_BYTES = SETUP_BYTES + 2 * PIXEL_BYTES;
  localparam int IMEM_WORDS = 64;
  localparam int CFG_BYTES = 22;
  localparam int CFG_BITS = 176;
  localparam int TRAP_PC = 2;
  localparam logic [15:0] NOP_WORD = 16'hE000;
  localparam logic [15:0] ILLEGAL_WORD = 16'hF080;

  logic       clk100 = 1'b0;
  logic [3:0] btn = '0;
  logic [3:0] sw = '0;  // SW3, the load switch, starts down
  logic       uart_txd_in = 1'b1;
  wire        uart_rxd_out;
  wire  [3:0] led;
  wire  [7:0] ja;
  wire  [7:0] jb;
  wire  [7:0] jd;
  wire  [3:0] jc;
  wire  [2:0] led0, led1, led2, led3;

  arty_a7_top #(
      .UART_CLKS_PER_BIT(UART_CLKS_PER_BIT),
      .POWER_WAIT_CYCLES(POWER_WAIT_CYCLES),
      .RESET_CYCLES(RESET_CYCLES),
      .RESET_RECOVERY_CYCLES(RESET_RECOVERY_CYCLES),
      .CLEAR_WAIT_CYCLES(CLEAR_WAIT_CYCLES),
      .VCC_WAIT_CYCLES(VCC_WAIT_CYCLES),
      .DISPLAY_WAIT_CYCLES(DISPLAY_WAIT_CYCLES),
      .DEMO_REFRESH_WAIT_CYCLES(REFRESH_WAIT_CYCLES)
  ) dut (
      .clk100      (clk100),
      .btn         (btn),
      .sw          (sw),
      .uart_txd_in (uart_txd_in),
      .uart_rxd_out(uart_rxd_out),
      .led         (led),
      .ja          (ja),
      .jb          (jb),
      .jd          (jd),
      .jc          (jc),
      .led0        (led0),
      .led1        (led1),
      .led2        (led2),
      .led3        (led3)
  );

  always #5 clk100 = ~clk100;

  string imem_file;
  logic [15:0] program_words[IMEM_WORDS];
  logic [15:0] trap_words[IMEM_WORDS];

  int cycle_count = 0;
  int reset_release_startup_cycle = -1;
  int reset_assert_cycle = -1;
  int reset_release_cycle = -1;
  int clear_end_cycle = -1;
  int vcc_on_cycle = -1;
  int display_on_cycle = -1;
  int oled_bits = 0;
  int oled_bytes = 0;
  int spi_bits = 0;
  int spi_frames = 0;
  logic [7:0] oled_shift;
  logic [7:0] spi_tx_shift;
  logic [7:0] spi_rx_shift;
  logic two_images_done = 1'b0;
  logic have_first_trace = 1'b0;
  logic [927:0] first_trace_snapshot;
  int trace_cs_transitions;
  int trace_sck_transitions;
  int trace_mosi_changes;
  int trace_miso_changes;
  int sample_index;
  logic [7:0] pixel_high_byte;
  int rendered_cs_high_pixels;
  int rendered_cs_low_pixels;
  int rendered_sck_high_pixels;
  int rendered_sck_low_pixels;

  always @(posedge clk100) cycle_count = cycle_count + 1;
  always @(negedge dut.reset) reset_release_startup_cycle = cycle_count;
  always @(negedge jd[5]) reset_assert_cycle = cycle_count;
  always @(posedge jd[5]) reset_release_cycle = cycle_count;
  always @(posedge jd[6]) vcc_on_cycle = cycle_count;

  // JA is the fetch PC with the trap flag. JB is pins_out while out_sel is 0 (checked in the trap
  // phase too, through the view selected there).
  always @(posedge clk100) begin
    #1;
    if (ja !== {1'b0, dut.trap, dut.pc}) $fatal(1, "JA must show trap and pc, got %b", ja);
    if (dut.out_sel == 4'd0 && jb !== dut.pins_out) begin
      $fatal(1, "JB must show pins_out while out_sel is 0, got %h", jb);
    end
  end

  initial begin
    #100_000_000;
    $fatal(1, "timeout: received %0d of %0d OLED bytes and %0d SPI frames", oled_bytes,
           TOTAL_BYTES, spi_frames);
  end

  // The UART bit, byte and command helpers. They change the input right after a rising edge.
  task automatic wait_clocks(input int count);
    repeat (count) @(posedge clk100);
    #1;
  endtask

  task automatic uart_bit(input logic level);
    uart_txd_in = level;
    wait_clocks(UART_CLKS_PER_BIT);
  endtask

  // One 8N1 byte, least significant bit first.
  task automatic send_byte(input logic [7:0] value);
    uart_bit(1'b0);
    for (int i = 0; i < 8; i++) uart_bit(value[i]);
    uart_bit(1'b1);
  endtask

  task automatic send_imem(input bit trap_image);
    logic [15:0] word;
    send_byte(8'h00);
    for (int i = 0; i < IMEM_WORDS; i++) begin
      word = trap_image ? trap_words[i] : program_words[i];
      send_byte(word[15:8]);
      send_byte(word[7:0]);
    end
  endtask

  // The eFPGA test pattern: byte i is 0x5A + 17 * i, so every byte differs.
  function automatic logic [7:0] cfg_byte(input int index);
    cfg_byte = 8'h5A + 8'(index) * 8'h11;
  endfunction

  // Byte 0 ends at the top of the chain, as the chain shifts the first bit to bit CFG_BITS-1.
  function automatic logic [CFG_BITS-1:0] expected_chain();
    expected_chain = '0;
    for (int i = 0; i < CFG_BYTES; i++) begin
      expected_chain = {expected_chain[CFG_BITS-9:0], cfg_byte(i)};
    end
  endfunction

  task automatic send_config(input logic [1:0] bridge);
    send_byte({4'h1, 2'b00, bridge});
    for (int i = 0; i < CFG_BYTES; i++) send_byte(cfg_byte(i));
  endtask

  task automatic check_efpga_config(input logic [CFG_BITS-1:0] expected);
    if (dut.brick.fabric.cfg !== expected) begin
      $fatal(1, "eFPGA configuration is %h, expected %h", dut.brick.fabric.cfg, expected);
    end
  endtask

  initial begin
    if (!$value$plusargs("IMEM=%s", imem_file)) $fatal(1, "run with +IMEM=<file of hex words>");
    for (int i = 0; i < IMEM_WORDS; i++) begin
      program_words[i] = NOP_WORD;
      trap_words[i] = NOP_WORD;
    end
    trap_words[TRAP_PC] = ILLEGAL_WORD;
    $readmemh(imem_file, program_words);

    // SW3 starts down with no program loaded, so the brick must stay in reset.
    wait_clocks(1);
    if (dut.reset !== 1'b1) $fatal(1, "cold boot did not assert internal reset");
    if ({led0, led1, led2, led3} !== 12'b0) begin
      $fatal(1, "RGB outputs must stay low to keep the board LEDs off");
    end
    repeat (2) begin
      wait_clocks(1);
      if (dut.reset !== 1'b1) $fatal(1, "FAIL: cold boot reset must span all four synchronizer stages");
    end
    wait_clocks(1);
    if (dut.reset !== 1'b0) $fatal(1, "FAIL: cold boot reset must release after four clocks");
    wait_clocks(5);
    if (dut.brick_rst_n !== 1'b0 || dut.program_loaded !== 1'b0 || led[2] !== 1'b0) begin
      $fatal(1, "the brick must stay in reset until a program is loaded");
    end

    // SW3 up holds the brick in reset while the loader takes the stream.
    sw[3] = 1'b1;
    wait_clocks(8);
    if (dut.brick_rst_n !== 1'b0) $fatal(1, "SW3 up must hold the brick in reset");
    check_efpga_config('0);

    // The single eFPGA chain is shifted now but applied only when SW3 drops.
    send_config(2'd0);
    wait_clocks(40);
    if (dut.brick.fabric.cfg_chain !== expected_chain()) begin
      $fatal(1, "eFPGA configuration chain is %h, expected %h",
             dut.brick.fabric.cfg_chain, expected_chain());
    end
    check_efpga_config('0);

    send_imem(1'b0);
    wait_clocks(20);
    if (dut.program_loaded !== 1'b1) $fatal(1, "the last IMEM byte did not set program_loaded");
    if (dut.pc !== 6'd0 || dut.trap !== 1'b0) $fatal(1, "brick must not run while SW3 is up");

    // SW3 down releases the brick and applies the eFPGA configuration.
    sw[3] = 1'b0;
    wait_clocks(4);
    if (dut.brick_rst_n !== 1'b1) $fatal(1, "brick must leave reset when SW3 drops");
    check_efpga_config(expected_chain());
    if (led[2] !== 1'b1 || led[3] !== 1'b0) $fatal(1, "LEDs must show a loaded program, got %b", led);

    wait (two_images_done);

    // SW3 up again: the trap view on JB (out_sel 6), then the trapping program, then SW3 down.
    sw[3] = 1'b1;
    wait_clocks(4);
    send_byte({4'h2, 4'd6});
    send_imem(1'b1);
    wait_clocks(20);
    sw[3] = 1'b0;
    for (int n = 0; n < 1000 && !dut.trap; n++) wait_clocks(1);
    if (!dut.trap) $fatal(1, "brick did not trap on the illegal word");
    if (dut.trap_pc !== 6'(TRAP_PC) || dut.trap_word !== ILLEGAL_WORD) begin
      $fatal(1, "trap recorded pc %0d word %h, expected pc %0d word %h", dut.trap_pc,
             dut.trap_word, TRAP_PC, ILLEGAL_WORD);
    end
    if (led[3] !== 1'b1) $fatal(1, "LD7 must light on a trap, got %b", led);
    if (jb !== 8'(TRAP_PC)) $fatal(1, "JB must show trap_pc %0d with out_sel 6, got %h", TRAP_PC, jb);
    begin
      logic [5:0] trapped_pc;
      trapped_pc = dut.pc;
      wait_clocks(20);
      if (dut.pc !== trapped_pc || dut.trap !== 1'b1) $fatal(1, "a trapped brick must stop");
    end

    // BTN0 resets the brick: the trap clears, and IMEM and program_loaded are kept, so the brick traps
    // again at the same word. The eFPGA configurations and out_sel are cleared.
    btn[0] = 1'b1;
    wait_clocks(8);
    if (dut.trap !== 1'b0 || led[3] !== 1'b0) $fatal(1, "BTN0 must clear the trap");
    if (dut.program_loaded !== 1'b1 || dut.brick_rst_n !== 1'b0) begin
      $fatal(1, "FAIL: BTN0 must hold the brick in reset without clearing the loaded program");
    end
    btn[0] = 1'b0;
    wait_clocks(8);
    if (dut.program_loaded !== 1'b1) $fatal(1, "BTN0 must keep the program loaded");
    if (dut.out_sel !== 4'd0) $fatal(1, "BTN0 must clear out_sel, got %0d", dut.out_sel);
    check_efpga_config('0);
    for (int n = 0; n < 1000 && !dut.trap; n++) wait_clocks(1);
    if (dut.trap_pc !== 6'(TRAP_PC) || dut.trap_word !== ILLEGAL_WORD) begin
      $fatal(1, "after BTN0 the kept IMEM must trap at pc %0d again, got pc %0d word %h", TRAP_PC,
             dut.trap_pc, dut.trap_word);
    end

    // Replacing only one word must invalidate the old image through the public board interface.
    sw[3] = 1'b1;
    wait_clocks(4);
    send_byte(8'h00);
    if (led[2] !== 1'b0) $fatal(1, "FAIL: an IMEM header must clear LD6 before replacement");
    send_byte(8'hE0);
    send_byte(8'h00);
    sw[3] = 1'b0;
    wait_clocks(32);
    if (led[2] !== 1'b0 || ja !== 8'h00) begin
      $fatal(1, "FAIL: an interrupted replacement must leave LD6 off and the brick reset");
    end
    btn[0] = 1'b1;
    wait_clocks(8);
    btn[0] = 1'b0;
    wait_clocks(32);
    if (led[2] !== 1'b0 || ja !== 8'h00) begin
      $fatal(1, "FAIL: BTN0 must not make an interrupted replacement executable");
    end

    $display("PASS: brick loaded over UART: %0d SPI frames, two OLED images, trap at pc %0d, reload interlock",
             spi_frames, TRAP_PC);
    $display("PASS");
    $finish;
  end

  // Both initialization and the pixel stream use the production 160 ns SPI period.
  time oled_cs_assert_time;
  time oled_last_sample_time;
  time first_image_end_time;
  always @(negedge jd[0]) begin
    if (oled_bytes == SETUP_BYTES + PIXEL_BYTES
        && $time - first_image_end_time < REFRESH_WAIT_CYCLES * 10) begin
      $fatal(1, "OLED redraw started before the refresh interval elapsed");
    end
    if (oled_bytes == SETUP_BYTES || oled_bytes == SETUP_BYTES + PIXEL_BYTES) begin
      if (!have_first_trace) begin
        first_trace_snapshot = dut.oled_demo.trace_snapshot;
        trace_cs_transitions = 0;
        trace_sck_transitions = 0;
        for (sample_index = 1; sample_index < 232; sample_index = sample_index + 1) begin
          if (first_trace_snapshot[sample_index*4 + 3]
              !== first_trace_snapshot[(sample_index-1)*4 + 3]) begin
            trace_cs_transitions = trace_cs_transitions + 1;
          end
          if (first_trace_snapshot[sample_index*4 + 2]
              !== first_trace_snapshot[(sample_index-1)*4 + 2]) begin
            trace_sck_transitions = trace_sck_transitions + 1;
          end
        end
        if (trace_cs_transitions == 0) begin
          $fatal(1, "rolling capture contains no CS# transitions");
        end
        if (trace_sck_transitions < 12) begin
          $fatal(1, "captured SCK has only %0d transitions", trace_sck_transitions);
        end
        have_first_trace = 1'b1;
      end else if (oled_bytes == SETUP_BYTES + PIXEL_BYTES) begin
        trace_mosi_changes = 0;
        trace_miso_changes = 0;
        for (sample_index = 0; sample_index < 232; sample_index = sample_index + 1) begin
          if (dut.oled_demo.trace_snapshot[sample_index*4 + 1]
              !== first_trace_snapshot[sample_index*4 + 1]) begin
            trace_mosi_changes = trace_mosi_changes + 1;
          end
          if (dut.oled_demo.trace_snapshot[sample_index*4]
              !== first_trace_snapshot[sample_index*4]) begin
            trace_miso_changes = trace_miso_changes + 1;
          end
        end
        if (trace_mosi_changes == 0 || trace_miso_changes == 0) begin
          $fatal(1, "refreshed SPI trace did not change MOSI and MISO data");
        end
      end
    end
    oled_cs_assert_time = $time;
    if (jd[3] !== 1'b1) $fatal(1, "OLED mode-3 SCK must idle high at CS# assertion");
  end
  always @(negedge jd[3]) begin
    if (jd[0] === 1'b0 && $time - oled_cs_assert_time < 75) begin
      $fatal(1, "OLED CS# setup time is less than the SSD1331 minimum of 75 ns");
    end
  end

  always @(posedge jd[0] or posedge jd[3]) begin
    if (jd[0] === 1'b1) begin
      if (oled_bits != 0) $fatal(1, "OLED CS# rose inside a byte after byte %0d", oled_bytes);
      if (oled_bytes != 0 && (jd[3] !== 1'b1 || $time - oled_last_sample_time < 60)) begin
        $fatal(1, "OLED CS# rose without 60 ns of idle-high SCK after byte %0d", oled_bytes);
      end
      if (oled_bytes != 0 && oled_bytes != 44 && oled_bytes != 45 && oled_bytes != SETUP_BYTES
          && oled_bytes != SETUP_BYTES + PIXEL_BYTES && oled_bytes != TOTAL_BYTES) begin
        $fatal(1, "unexpected OLED CS# boundary after byte %0d", oled_bytes);
      end
      if (oled_bytes == SETUP_BYTES + PIXEL_BYTES) first_image_end_time = $time;
      if (oled_bytes == TOTAL_BYTES) begin
        if (spi_frames < 2) $fatal(1, "OLED trace rendered before two SPI frames completed");
        if (!have_first_trace || !dut.oled_demo_started) begin
          $fatal(1, "OLED waveform renderer did not start from a valid trace");
        end
        if (rendered_cs_high_pixels == 0 || rendered_cs_low_pixels == 0
            || rendered_sck_high_pixels == 0 || rendered_sck_low_pixels == 0) begin
          $fatal(1, "rendered CS#/SCK traces are missing high or low waveform levels");
        end
        two_images_done = 1'b1;
      end
    end else if (jd[0] === 1'b0) begin
      oled_last_sample_time = $time;
      oled_shift = {oled_shift[6:0], jd[1]};
      oled_bits = oled_bits + 1;
      if (oled_bits == 8) begin
        check_oled_byte(oled_bytes, oled_shift, jd[4]);
        oled_bytes = oled_bytes + 1;
        oled_bits = 0;
      end
    end
  end

  // JC pin order: CS#, MOSI, SCK and the monitor's modeled MISO response.
  always @(posedge jc[2]) begin
    if (jc[0] === 1'b0) begin
      spi_tx_shift = {spi_tx_shift[6:0], jc[1]};
      spi_rx_shift = {spi_rx_shift[6:0], jc[3]};
      spi_bits = spi_bits + 1;
      if (spi_bits > 8) $fatal(1, "SPI frame contained more than 8 rising edges");
    end
  end

  always @(posedge jc[0]) begin
    if (spi_bits != 0) begin
      if (spi_bits != 8) $fatal(1, "SPI CS# rose after only %0d sampled bits", spi_bits);
      case (spi_frames)
        0: begin
          if (spi_tx_shift !== 8'h00 || spi_rx_shift !== 8'hA5) begin
            $fatal(1, "first SPI frame TX/RX was %h/%h, expected 00/A5", spi_tx_shift,
                   spi_rx_shift);
          end
        end
        1: begin
          if (spi_tx_shift !== 8'hA5) begin
            $fatal(1, "second SPI frame sent %h, expected echoed MISO byte A5", spi_tx_shift);
          end
        end
        default: ;
      endcase
      spi_frames = spi_frames + 1;
      spi_bits = 0;
    end
  end

  function automatic logic [7:0] expected_setup_byte(input int index);
    case (index)
      0: expected_setup_byte = 8'hFD;
      1: expected_setup_byte = 8'h12;
      2: expected_setup_byte = 8'hAE;
      3: expected_setup_byte = 8'hA0;
      4: expected_setup_byte = 8'h72;
      5: expected_setup_byte = 8'hA1;
      6: expected_setup_byte = 8'h00;
      7: expected_setup_byte = 8'hA2;
      8: expected_setup_byte = 8'h00;
      9: expected_setup_byte = 8'hA4;
      10: expected_setup_byte = 8'hA8;
      11: expected_setup_byte = 8'h3F;
      12: expected_setup_byte = 8'hAD;
      13: expected_setup_byte = 8'h8E;
      14: expected_setup_byte = 8'hB0;
      15: expected_setup_byte = 8'h0B;
      16: expected_setup_byte = 8'hB1;
      17: expected_setup_byte = 8'h31;
      18: expected_setup_byte = 8'hB3;
      19: expected_setup_byte = 8'hF0;
      20: expected_setup_byte = 8'h8A;
      21: expected_setup_byte = 8'h64;
      22: expected_setup_byte = 8'h8B;
      23: expected_setup_byte = 8'h78;
      24: expected_setup_byte = 8'h8C;
      25: expected_setup_byte = 8'h64;
      26: expected_setup_byte = 8'hBB;
      27: expected_setup_byte = 8'h3A;
      28: expected_setup_byte = 8'hBE;
      29: expected_setup_byte = 8'h3E;
      30: expected_setup_byte = 8'h87;
      31: expected_setup_byte = 8'h06;
      32: expected_setup_byte = 8'h81;
      33: expected_setup_byte = 8'h91;
      34: expected_setup_byte = 8'h82;
      35: expected_setup_byte = 8'h50;
      36: expected_setup_byte = 8'h83;
      37: expected_setup_byte = 8'h7D;
      38: expected_setup_byte = 8'h2E;
      39: expected_setup_byte = 8'h25;
      40: expected_setup_byte = 8'h00;
      41: expected_setup_byte = 8'h00;
      42: expected_setup_byte = 8'h5F;
      43: expected_setup_byte = 8'h3F;
      44: expected_setup_byte = 8'hAF;
      45: expected_setup_byte = 8'h15;
      46: expected_setup_byte = 8'h00;
      47: expected_setup_byte = 8'h5F;
      48: expected_setup_byte = 8'h75;
      49: expected_setup_byte = 8'h00;
      50: expected_setup_byte = 8'h3F;
      default: expected_setup_byte = 8'hFF;
    endcase
  endfunction

  task automatic check_oled_byte(input int index, input logic [7:0] value, input logic dc);
    int pixel_byte;
    begin
      if (index < SETUP_BYTES) begin
        if (value !== expected_setup_byte(index) || dc !== 1'b0) begin
          $fatal(1, "OLED setup byte %0d: got %h with D/C# %b, expected %h with D/C# 0", index,
                 value, dc, expected_setup_byte(index));
        end
      end else begin
        if (!dc) $fatal(1, "OLED pixel byte %0d must use D/C# high", index);
        pixel_byte = (index - SETUP_BYTES) % PIXEL_BYTES;
        if (index == SETUP_BYTES) begin
          rendered_cs_high_pixels = 0;
          rendered_cs_low_pixels = 0;
          rendered_sck_high_pixels = 0;
          rendered_sck_low_pixels = 0;
        end
        if (!pixel_byte[0]) begin
          pixel_high_byte = value;
        end else if (index < SETUP_BYTES + PIXEL_BYTES) begin
          int pixel_index;
          int pixel_x;
          int pixel_y;
          logic [15:0] color;
          pixel_index = pixel_byte / 2;
          pixel_x = pixel_index % 96;
          pixel_y = pixel_index / 96;
          color = {pixel_high_byte, value};
          if (pixel_x >= 22) begin
            if (pixel_y == 14 && color == 16'h07FF) rendered_cs_high_pixels++;
            if (pixel_y == 20 && color == 16'h07FF) rendered_cs_low_pixels++;
            if (pixel_y == 26 && color == 16'hFFE0) rendered_sck_high_pixels++;
            if (pixel_y == 32 && color == 16'hFFE0) rendered_sck_low_pixels++;
          end
        end
        if ((pixel_byte < 2 && value !== 8'h00)
            || ((pixel_byte == 392 || pixel_byte == 393) && value !== 8'hFF)) begin
          $fatal(1, "unexpected OLED demo pixel byte %0d: %h", pixel_byte, value);
        end
      end
      if (jd[7] !== 1'b1) $fatal(1, "PMODEN must remain enabled");
      if (jd[2] !== 1'b0) $fatal(1, "JD pin 3 is unused and must stay low");
      if (index == 0) begin
        if (reset_release_startup_cycle < 0
            || reset_assert_cycle - reset_release_startup_cycle < POWER_WAIT_CYCLES) begin
          $fatal(1, "OLED reset asserted before the PMODEN settling interval elapsed");
        end
        if (reset_release_cycle - reset_assert_cycle < RESET_CYCLES) begin
          $fatal(1, "RES# low for only %0d cycles", reset_release_cycle - reset_assert_cycle);
        end
        if (cycle_count - reset_release_cycle < RESET_RECOVERY_CYCLES) begin
          $fatal(1, "first OLED command arrived before reset recovery completed");
        end
        if (jd[5] !== 1'b1 || jd[6] !== 1'b0 || jd[3] !== 1'b1) begin
          $fatal(1, "first OLED command requires RES# high, VCCEN low and mode-3 SCK high");
        end
      end
      if (index == 43) clear_end_cycle = cycle_count;
      if (index == 44) begin
        display_on_cycle = cycle_count;
        if (vcc_on_cycle < 0 || vcc_on_cycle - clear_end_cycle < CLEAR_WAIT_CYCLES) begin
          $fatal(1, "VCCEN rose before the clear-window operation settled");
        end
        if (cycle_count - vcc_on_cycle < VCC_WAIT_CYCLES) begin
          $fatal(1, "display-on command arrived before the VCC settling interval");
        end
        if (jd[6] !== 1'b1) $fatal(1, "VCCEN must be high before display-on");
      end
      if (index == 45 && cycle_count - display_on_cycle < DISPLAY_WAIT_CYCLES) begin
        $fatal(1, "column command arrived before the display settling interval");
      end
      if (index >= SETUP_BYTES && (jd[5] !== 1'b1 || jd[6] !== 1'b1)) begin
        $fatal(1, "OLED reset and VCC must remain enabled during the waveform stream");
      end
      // LD5 lights once the OLED stream belongs to the SPI demo, not to the power-up sequence.
      if (led[1] !== (index >= SETUP_BYTES)) begin
        $fatal(1, "LD5 must indicate OLED renderer ownership, got LEDs %b", led);
      end
      if ({led0, led1, led2, led3} !== 12'b0) begin
        $fatal(1, "RGB outputs must remain dark, got %b", {led0, led1, led2, led3});
      end
    end
  endtask
endmodule
