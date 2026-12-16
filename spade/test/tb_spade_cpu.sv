// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_cpu #(
    parameter int SLICES = 2
);
  localparam int W = 4 * SLICES;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic [7:0] pins_in = '0;
  logic imem_we = 1'b0;
  logic [5:0] imem_addr = '0;
  logic [15:0] imem_data = '0;
  logic mem_req_ready = 1'b0;
  logic mem_rsp_valid = 1'b0;
  logic [31:0] mem_rsp_data = '0;
  wire [85:0] actual;
  wire [23:0] cascade_actual;
  wire cascade_ready, cascade_pending;
  wire [5:0] cascade_pc;
  wire [15:0] cascade_word;
  wire [85:0] expected_ports;
  wire [7:0] pins_out;
  wire [5:0] pc;
  wire trap;
  wire [5:0] trap_pc;
  wire [15:0] trap_word;
  wire req_valid, req_write;
  wire [6:0] req_addr;
  wire [31:0] req_wdata;
  wire carry, zero_flag, shl_f, shl_q, shr_f, shr_q, flag_c, flag_z;
  logic [W-1:0] operand_a, operand_b, expected_result;
  integer seed = 42021;
  integer checks = 0;
  integer stores = 0;
  integer waiting = 0;
  integer trial = 0;
  integer phase = 0;
  integer operation = 0;

  always #5 clk = ~clk;

  cpu_case translated(
      .clk_i(clk), .rst_n_i(rst_n), .pins_in_i(pins_in),
      .imem_we_i(imem_we), .imem_addr_i(imem_addr), .imem_data_i(imem_data),
      .mem_req_ready_i(mem_req_ready), .mem_rsp_valid_i(mem_rsp_valid),
      .mem_rsp_data_i(mem_rsp_data), .carry_lo_in_i(1'b0), .zero_lo_in_i(1'b1),
      .shl_lo_in_f_i(1'b0), .shl_lo_in_q_i(1'b0),
      .shr_hi_in_f_i(1'b0), .shr_hi_in_q_i(1'b0),
      .flag_c_hi_in_i(1'b0), .flag_z_hi_in_i(1'b0),
            .cascade_advance_i(1'b1), .output__({actual, cascade_actual})
  );
  reference_protocol_emulator #(.SLICES(SLICES)) native(
      .clk, .rst_n, .pins_in, .pins_out, .pc, .imem_we, .imem_addr, .imem_data,
      .trap, .trap_pc, .trap_word,
      .mem_req_valid(req_valid), .mem_req_write(req_write),
      .mem_req_addr(req_addr), .mem_req_wdata(req_wdata),
      .mem_req_ready, .mem_rsp_valid, .mem_rsp_data,
      .carry_lo_in(1'b0), .carry_hi_out(carry),
      .zero_lo_in(1'b1), .zero_hi_out(zero_flag),
      .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0),
      .shl_hi_out_f(shl_f), .shl_hi_out_q(shl_q),
      .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0),
      .shr_lo_out_f(shr_f), .shr_lo_out_q(shr_q),
      .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0),
      .flag_c_lo_out(flag_c), .flag_z_lo_out(flag_z),
      .cascade_advance(1'b1), .cascade_ready(cascade_ready),
      .cascade_trap_pending(cascade_pending), .cascade_trap_pc(cascade_pc),
      .cascade_trap_word(cascade_word)
  );
  assign expected_ports = {pins_out, pc, trap, trap_pc, trap_word,
      req_valid, req_write, req_addr, req_wdata,
      carry, zero_flag, shl_f, shl_q, shr_f, shr_q, flag_c, flag_z};

  task automatic compare_ports;
    // The datapath views can depend on invalid/uninitialised pipeline words.
    // Control, architectural outputs, and valid requests are always checked;
    // link outputs are checked once both pipeline and register data are known.
    if (actual[85:78] !== pins_out || actual[77:72] !== pc ||
        actual[71] !== trap || actual[48:47] !== {req_valid, req_write})
      $fatal(1, "FAIL: CPU control mismatch phase=%0d trial=%0d actual=%h native=%h",
             phase, trial, actual, expected_ports);
    if (trap && actual[70:49] !== {trap_pc, trap_word})
      $fatal(1, "FAIL: CPU trap metadata mismatch");
    if (req_valid && actual[46:8] !== {req_addr, req_wdata})
      $fatal(1, "FAIL: CPU memory request mismatch actual=%h native=%h", actual, expected_ports);
    if (!$isunknown(expected_ports[7:0]) && actual[7:0] !== expected_ports[7:0])
      $fatal(1, "FAIL: CPU known link mismatch actual=%h native=%h", actual, expected_ports);
    if (cascade_actual[23:22] !== {cascade_ready, cascade_pending})
      $fatal(1, "FAIL: CPU cascade status mismatch");
    if (cascade_pending && cascade_actual[21:0] !== {cascade_pc, cascade_word})
      $fatal(1, "FAIL: CPU cascade trap metadata mismatch");
    checks = checks + 1;
  endtask

  task automatic tick;
    @(posedge clk);
    #1;
    compare_ports();
    @(negedge clk);
    #1;
    compare_ports();
  endtask

  task automatic write_instruction(input logic [5:0] address, input logic [15:0] word_value);
    imem_we = 1'b1;
    imem_addr = address;
    imem_data = word_value;
    tick();
    imem_we = 1'b0;
  endtask

  initial begin
    @(negedge clk);
    #1;
    for (int address = 0; address < 64; address++)
      write_instruction(6'(address), 16'h8004);
    write_instruction(6'd0, 16'hF100);
    write_instruction(6'd1, 16'hF201);
    write_instruction(6'd3, 16'hFA02);
    for (trial = 0; trial < 96; trial++) begin
      rst_n = 1'b0;
      mem_rsp_valid = 1'b0;
      mem_req_ready = 1'b0;
      tick();
      operation = trial % 3;
      case (operation)
        0: write_instruction(6'd2, 16'h028A); // ADD R1,R2 -> R2
        1: write_instruction(6'd2, 16'h228A); // SUB R1,R2 -> R2
        2: write_instruction(6'd2, 16'h628A); // XOR R1,R2 -> R2
        default: $fatal(1, "FAIL: invalid test operation");
      endcase
      operand_a = W'($random(seed));
      operand_b = W'($random(seed));
      if (trial % 8 == 0) begin operand_a = '1; operand_b = W'(1); end
      case (operation)
        0: expected_result = operand_a + operand_b;
        1: expected_result = operand_a - operand_b;
        2: expected_result = operand_a ^ operand_b;
        default: $fatal(1, "FAIL: invalid test operation");
      endcase
      stores = 0;
      waiting = 0;
      rst_n = 1'b1;
      for (int cycle = 0; cycle < 70; cycle++) begin
        mem_rsp_valid = 1'b0;
        mem_req_ready = (cycle % 4 != 0);
        if (waiting > 0) begin
          waiting = waiting - 1;
          if (waiting == 0) mem_rsp_valid = 1'b1;
        end
        if (req_valid && mem_req_ready) begin
          waiting = 3;
          if (req_write) begin
            if (req_addr !== 7'd2 || req_wdata !== 32'(expected_result))
              $fatal(1, "FAIL: CPU independent arithmetic trial=%0d got=%h expected=%h",
                     trial, req_wdata, expected_result);
            stores = stores + 1;
            mem_rsp_data = '0;
          end else begin
            case (req_addr)
              7'd0: mem_rsp_data = 32'(operand_a);
              7'd1: mem_rsp_data = 32'(operand_b);
              default: $fatal(1, "FAIL: unexpected CPU read address");
            endcase
          end
        end
        tick();
        if (trap) $fatal(1, "FAIL: arithmetic program trapped");
      end
      if (stores != 1) $fatal(1, "FAIL: expected exactly one accepted store, got %0d", stores);
    end

    phase = 1;
    rst_n = 1'b0;
    mem_rsp_valid = 1'b0;
    tick();
    write_instruction(6'd0, 16'hC05A); // LDI R0, 5A
    write_instruction(6'd1, 16'h9000); // OUT R0
    write_instruction(6'd2, 16'hD003); // DLY 3
    write_instruction(6'd3, 16'hBB00); // WAIT pin3 high
    write_instruction(6'd4, 16'h8AC6); // JMP pin3 high, 6
    write_instruction(6'd5, 16'h0A00); // Illegal ALU source: must be skipped
    write_instruction(6'd6, 16'h8E00); // Reserved JMP condition: must trap
    rst_n = 1'b1;
    pins_in = '0;
    repeat (30) tick();
    if (trap || pins_out !== 8'h5A) $fatal(1, "FAIL: WAIT/DLY/OUT independent expectation");
    pins_in = 8'h08;
    repeat (20) tick();
    if (!trap || trap_pc !== 6'd6 || trap_word !== 16'h8E00)
      $fatal(1, "FAIL: pin jump/trap independent expectation");
    repeat (4) tick();
    $display("PASS: full CPU SLICES=%0d, %0d public-port checks, 96 arithmetic programs", SLICES, checks);
    $display("PASS");
    $finish;
  end
endmodule
