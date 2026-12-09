// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Self-checking bench for br_brick, one stand-alone brick (HAS_LO and HAS_HI clear), simulated with
// the PDK behavioural macro model (-DFUNCTIONAL). One program runs on the CPU, which stores, loads
// and outputs through the cache hierarchy, and the bench checks three things:
//   (b) an eFPGA configuration written through bridge 0's cfg_* lines (ext_in[0] routed to ext_out[0]
//       and ext_out[1]), while the CPU is already running;
//   (a) the LD/ST program: the pin sequence, the request windows on the cache's client-0 ports, and one
//       L3 read hit for the re-read of word 0x23;
//   (c) one eTPU job, started by ext_out[0][0] (sel from ext_out[0][1] = 0, port a) once the CPU has
//       stored its operands and shows the marker 77. The job's result is read back by the CPU (06).
//
// Usage: vvp -n tb_br_brick.vvp     (no plusargs). Prints one line per test, then PASS, or FAIL lines.
// Inputs change 1 time unit after a rising edge, and the checks sample at that point.
module tb_br_brick;
  // br_efpga with the defaults of br_brick: 4 LUTs of 33 bits, then 8 external and 3 internal
  // outputs of 4 bits each (see rtl/br_efpga.sv).
  localparam int CFG_BITS = 4 * 33 + 11 * 4;
  // Cycles a wait may take before the run fails.
  localparam int LIMIT = 5000;
  localparam int IMEM_WORDS = 64;

  logic        clk;
  logic        rst_n;
  logic [7:0]  pins_in;
  logic [7:0]  pins_out;
  logic [5:0]  pc;
  logic        imem_we;
  logic [5:0]  imem_addr;
  logic [15:0] imem_data;
  logic        trap;
  logic [5:0]  trap_pc;
  logic [15:0] trap_word;
  logic        carry_hi_out;
  logic        zero_hi_out;
  logic        shl_hi_out_f;
  logic        shl_hi_out_q;
  logic        shr_lo_out_f;
  logic        shr_lo_out_q;
  logic        flag_c_lo_out;
  logic        flag_z_lo_out;
  logic [3:0][7:0] ext_in;
  logic [3:0][7:0] ext_out;
  logic [3:0]      cfg_shift;
  logic [3:0]      cfg_in;
  logic [3:0]      cfg_update;
  logic [3:0]      etpu_busy;
  logic [3:0]      etpu_done;

  // Link outputs are not used by a stand-alone brick.
  wire _unused = &{carry_hi_out, zero_hi_out, shl_hi_out_f, shl_hi_out_q, shr_lo_out_f,
                   shr_lo_out_q, flag_c_lo_out, flag_z_lo_out, pc, trap_pc, trap_word, 1'b0};

  always #5 clk = ~clk;

  br_brick dut (
      .clk,
      .rst_n,
      .pins_in,
      .pins_out,
      .pc,
      .imem_we,
      .imem_addr,
      .imem_data,
      .trap,
      .trap_pc,
      .trap_word,
      .carry_lo_in (1'b0),
      .carry_hi_out,
      .zero_lo_in  (1'b1),
      .zero_hi_out,
      .shl_lo_in_f (1'b0),
      .shl_lo_in_q (1'b0),
      .shl_hi_out_f,
      .shl_hi_out_q,
      .shr_hi_in_f (1'b0),
      .shr_hi_in_q (1'b0),
      .shr_lo_out_f,
      .shr_lo_out_q,
      .flag_c_hi_in(1'b0),
      .flag_z_hi_in(1'b0),
      .flag_c_lo_out,
      .flag_z_lo_out,
      .ext_in,
      .ext_out,
      .cfg_shift,
      .cfg_in,
      .cfg_update,
      .etpu_busy,
      .etpu_done
  );

  // Monitor, sampled at the rising edge: values are those before the edge's updates.
  int           nreq;             // accepted client-0 requests of all four bridges
  int           req_now;          // accepted client-0 requests in the current cycle
  int           l3_read_hits;     // accepted L3 read hits
  int           done_cnt [4];     // etpu_done pulses per eTPU
  int           busy_cnt [4];     // cycles etpu_busy is high per eTPU
  int           npins;            // changes of pins_out
  logic [7:0]   pin_val [8];      // pins_out after each change (first 8)
  int           pin_req [8];      // nreq at each change (first 8)
  logic [7:0]   pins_seen;
  int           errors;

  logic [3:0] req_fire;
  assign req_fire = dut.cache.br_req_valid & dut.cache.br_req_ready;

  always_comb begin
    req_now = 0;
    for (int b = 0; b < 4; b++) req_now = req_now + int'(req_fire[b]);
  end

  initial begin : init
    clk = 1'b0;
    rst_n = 1'b0;
    pins_in = 8'h00;
    imem_we = 1'b0;
    imem_addr = 6'd0;
    imem_data = 16'h0000;
    ext_in = '0;
    cfg_shift = '0;
    cfg_in = '0;
    cfg_update = '0;
    nreq = 0;
    l3_read_hits = 0;
    npins = 0;
    pins_seen = 8'h00;
    errors = 0;
    for (int k = 0; k < 4; k++) begin
      done_cnt[k] = 0;
      busy_cnt[k] = 0;
    end
  end

  always @(posedge clk) begin
    if (rst_n) begin
      nreq <= nreq + req_now;
      for (int b = 0; b < 4; b++) begin
        if (etpu_done[b]) done_cnt[b] <= done_cnt[b] + 1;
        if (etpu_busy[b]) busy_cnt[b] <= busy_cnt[b] + 1;
      end
      if (dut.cache.u_l3.req_valid && dut.cache.u_l3.req_ready && dut.cache.u_l3.req_hit &&
          !dut.cache.u_l3.req_write) begin
        l3_read_hits <= l3_read_hits + 1;
      end
      if (pins_out != pins_seen) begin
        pins_seen <= pins_out;
        if (npins < 8) begin
          pin_val[npins] <= pins_out;
          pin_req[npins] <= nreq;
        end
        npins <= npins + 1;
      end
    end
  end

  // The program, one word per index; the rest of instruction memory is NOP. Words 0 to 14 store and
  // load through the cache, word 17 waits for the job, and word 18 reads its result.
  function automatic logic [15:0] prog_word(input int i);
    case (i)
      0:       prog_word = 16'hC25A;  // ldi r1, 5A
      1:       prog_word = 16'hF923;  // st r1, 23
      2:       prog_word = 16'hC4C3;  // ldi r2, C3
      3:       prog_word = 16'hFA45;  // st r2, 45
      4:       prog_word = 16'hC611;  // ldi r3, 11
      5:       prog_word = 16'hF323;  // ld r3, 23
      6:       prog_word = 16'h9600;  // out r3
      7:       prog_word = 16'hF445;  // ld r4, 45
      8:       prog_word = 16'h9800;  // out r4
      9:       prog_word = 16'hF523;  // ld r5, 23 (re-read: L3 hit)
      10:      prog_word = 16'h9A00;  // out r5
      11:      prog_word = 16'hC202;  // ldi r1, 2
      12:      prog_word = 16'hF900;  // st r1, 0   (bridge 0 operand row 0)
      13:      prog_word = 16'hC403;  // ldi r2, 3
      14:      prog_word = 16'hFA01;  // st r2, 1   (bridge 0 stream word)
      15:      prog_word = 16'hCC77;  // ldi r6, 77
      16:      prog_word = 16'h9C00;  // out r6
      17:      prog_word = 16'hB800;  // wait high, pin 0 (released after the job)
      18:      prog_word = 16'hF702;  // ld r7, 2   (bridge 0 result, word 4)
      19:      prog_word = 16'h9E00;  // out r7
      20:      prog_word = 16'h8014;  // jmp 20
      default: prog_word = 16'hE000; // nop
    endcase
  endfunction

  // Records a failed check; the run then prints FAIL lines and no PASS line.
  task automatic check(input bit ok, input string what);
    if (!ok) begin
      $display("FAIL: %s", what);
      errors = errors + 1;
    end
  endtask

  // Holds reset while the program is written into instruction memory, one word per cycle.
  task automatic reset_and_load();
    rst_n = 1'b0;
    for (int i = 0; i < IMEM_WORDS; i++) begin
      @(posedge clk);
      #1;
      imem_we   = 1'b1;
      imem_addr = 6'(i);
      imem_data = prog_word(i);
    end
    @(posedge clk);
    #1;
    imem_we = 1'b0;
    rst_n   = 1'b1;
  endtask

  // Shifts c into bridge b's configuration chain (the first bit shifted in ends at bit CFG_BITS-1),
  // then pulses cfg_update for one cycle.
  task automatic load_config(input logic [1:0] b, input logic [CFG_BITS-1:0] c);
    cfg_shift[b] = 1'b1;
    for (int i = CFG_BITS - 1; i >= 0; i--) begin
      cfg_in[b] = c[i];
      @(posedge clk);
      #1;
    end
    cfg_shift[b] = 1'b0;
    cfg_update[b] = 1'b1;
    @(posedge clk);
    #1;
    cfg_update[b] = 1'b0;
  endtask

  // Steps the clock until pins_out equals v. ok is 0 on timeout.
  task automatic wait_pins(input logic [7:0] v, output bit ok);
    ok = 1'b0;
    for (int i = 0; i < LIMIT && !ok; i++) begin
      @(posedge clk);
      #1;
      ok = (pins_out == v);
    end
  endtask

  initial begin : main
    logic [CFG_BITS-1:0] cfg_word;
    bit ok;
    int cyc;

    // Bridge 0, external output 0 <- external input 0 (field value 1 at bits 132..135) and
    // external output 1 <- external input 1 (field value 2 at bits 136..139).
    cfg_word = '0;
    cfg_word[132] = 1'b1;
    cfg_word[137] = 1'b1;

    // (b) The configuration is loaded while the CPU runs its program. ext_in[0] = 02 sets sel
    // (ext_out[0][1]) and no start, so the job cannot begin early.
    reset_and_load();
    ext_in[0] = 8'h02;
    check(ext_out[0] == 8'h00, "ext_out[0] is not zero before the configuration is loaded");
    load_config(0, cfg_word);
    check(ext_out[0] == 8'h02, $sformatf("bridge 0 ext_out %h after load, want 02", ext_out[0]));
    check(ext_out[1] == 8'h00 && ext_out[2] == 8'h00 && ext_out[3] == 8'h00,
          "bridges 1 to 3 drive ext_out without a configuration");
    $display("(b) eFPGA config: bridge 0 ext_out %h (want 02), bridges 1-3 %h %h %h (want 00)",
             ext_out[0], ext_out[1], ext_out[2], ext_out[3]);

    // (a) The CPU stores, loads and outputs. Marker 77 appears after the two stores.
    wait_pins(8'h77, ok);
    check(ok, "timeout before the marker 77");

    // (c) Start the job on eTPU 0: start = ext_out[0][0] rises and sel = ext_out[0][1] falls in
    // the same step, so the job runs from port a. The job's result then feeds the CPU's last load.
    ext_in[0] = 8'h01;
    cyc = 0;
    while (done_cnt[0] == 0 && cyc < LIMIT) begin
      @(posedge clk);
      #1;
      cyc = cyc + 1;
    end
    check(done_cnt[0] == 1, "eTPU 0 did not signal done");
    pins_in[0] = 1'b1;
    wait_pins(8'h06, ok);
    check(ok, "timeout before the result 06");
    // The start line stays high: the job must not restart.
    repeat (50) begin
      @(posedge clk);
      #1;
    end

    check(npins == 5 && pin_val[0] == 8'h5A && pin_val[1] == 8'hC3 && pin_val[2] == 8'h5A &&
          pin_val[3] == 8'h77 && pin_val[4] == 8'h06,
          $sformatf("pin sequence has %0d changes, want 5A C3 5A 77 06", npins));
    check(pin_req[1] > pin_req[0], "no requests reached the bridges between 5A and C3");
    check(pin_req[2] == pin_req[1], "requests reached the bridges between C3 and the re-read 5A");
    check(l3_read_hits == 1, $sformatf("%0d L3 read hits, want 1", l3_read_hits));
    $display("(a) LD/ST through the cache: pins %h %h %h %h %h, requests 5A->C3 %0d, C3->5A %0d, L3 read hits %0d",
             pin_val[0], pin_val[1], pin_val[2], pin_val[3], pin_val[4],
             pin_req[1] - pin_req[0], pin_req[2] - pin_req[1], l3_read_hits);

    check(done_cnt[0] == 1 && done_cnt[1] == 0 && done_cnt[2] == 0 && done_cnt[3] == 0,
          $sformatf("done pulses %0d %0d %0d %0d, want 1 0 0 0", done_cnt[0], done_cnt[1],
                    done_cnt[2], done_cnt[3]));
    check(busy_cnt[0] > 0, "eTPU 0 was never busy");
    check(!trap, "the CPU trapped");
    $display("(c) eTPU 0 job: busy for %0d cycles, done pulses %0d, result read back as %h",
             busy_cnt[0], done_cnt[0], pin_val[4]);

    if (errors == 0) begin
      $display("PASS");
    end else begin
      $display("FAIL: %0d check(s) failed", errors);
    end
    $finish;
  end
endmodule
