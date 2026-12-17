// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_packed_views;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic write_enable = 1'b0;
  logic [2:0] write_address = 3'd0;
  logic [2:0] read_address = 3'd0;
  logic [3:0] write_data = 4'd0;
  logic [3:0] alu_f = 4'd0;
  logic [3:0] q = 4'd0;
  logic [3:0] shift_links = 4'd0;
  logic [31:0] port_data = 32'd0;
  logic [59:0] wide_data = 60'd0;
  logic single_bit = 1'b0;
  logic [3:0] immediate = 4'd0;
  logic memwb_valid = 1'b0;
  logic check_canonical = 1'b0;
  logic [31:0] expected_registers = 'x;
  wire [31:0] canonical_registers;
  wire [58:0] spade_views;
  wire [58:0] rtl_views;
  wire [136:0] spade_ports;
  wire [136:0] rtl_ports;
  wire [136:0] expected_ports = {
    port_data[7:0], (port_data[7:4] == port_data[3:0]), {3{wide_data[3:0]}},
    port_data, port_data[3:0], port_data[31:28], port_data[23:12],
    port_data[19:17], wide_data, single_bit
  };
  logic [1:0] expected_scalar_words = 'x;
  wire [4:0] spade_rank;
  wire [4:0] rtl_rank;
  wire [4:0] expected_rank = {
    expected_scalar_words[write_address[0]], write_data[0], write_data[0],
    expected_scalar_words[write_address[0]], expected_scalar_words[write_address[0]]
  };
  wire [58:0] expected_views = {
    expected_registers, q,
    {shift_links[3], alu_f[3:1]}, {alu_f[2:0], shift_links[1]},
    {shift_links[2], q[3:1]}, {q[2:0], shift_links[0]},
    expected_registers[4*read_address+:4],
    expected_registers[4*read_address+1+:3]
  };
  integer checks = 0;
  integer sample;
  integer address;

  always #5 clk = ~clk;

  spade_nibble_packed_views translated_views (
    .clk_i(clk), .write_enable_i(write_enable), .write_address_i(write_address),
    .read_address_i(read_address), .write_data_i(write_data), .alu_f_i(alu_f), .q_i(q),
    .shr_in_f_i(shift_links[3]), .shr_in_q_i(shift_links[2]),
    .shl_in_f_i(shift_links[1]), .shl_in_q_i(shift_links[0]), .output__(spade_views)
  );
  reference_spade_nibble_packed_views reference_views (
    .clk(clk), .write_enable(write_enable), .write_address(write_address),
    .read_address(read_address), .write_data(write_data), .alu_f(alu_f), .q(q),
    .shr_in_f(shift_links[3]), .shr_in_q(shift_links[2]),
    .shl_in_f(shift_links[1]), .shl_in_q(shift_links[0]),
    .reg_view(rtl_views[58:27]), .q_view(rtl_views[26:23]),
    .wb_shr_view(rtl_views[22:19]), .wb_shl_view(rtl_views[18:15]),
    .q_shr_view(rtl_views[14:11]), .q_shl_view(rtl_views[10:7]),
    .read_word(rtl_views[6:3]), .read_slice(rtl_views[2:0])
  );
  spade_packed_ports translated_ports (
    .data_i(port_data), .wide_data_i(wide_data), .single_bit_i(single_bit),
    .output__(spade_ports)
  );
  reference_spade_packed_ports reference_ports (
    .data(port_data), .wide_data(wide_data), .single_bit(single_bit),
    .joined_words(rtl_ports[136:129]), .equal_words(rtl_ports[128]),
    .repeated_slice(rtl_ports[127:116]), .whole(rtl_ports[115:84]), .low_word(rtl_ports[83:80]),
    .high_word(rtl_ports[79:76]), .middle_words(rtl_ports[75:64]),
    .nested_slice(rtl_ports[63:61]), .wide_high(rtl_ports[60:53]),
    .wide_low(rtl_ports[52:1]), .single_result(rtl_ports[0])
  );

  spade_packed_rank translated_rank (
    .clk_i(clk), .write_enable_i(write_enable), .address_i(write_address[0]),
    .data_i(write_data[0]), .output__(spade_rank)
  );
  reference_spade_packed_rank reference_rank (
    .clk(clk), .write_enable(write_enable), .address(write_address[0]),
    .data(write_data[0]), .scalar_word(rtl_rank[4]), .vector_bit(rtl_rank[3]),
    .vector_slice(rtl_rank[2]), .array_bit(rtl_rank[1]), .array_slice(rtl_rank[0])
  );

  // The actual nibble commits the same data through its two WB pipeline stages.
  // No hierarchical reads, force statements or production test hooks are used.
  pe_nibble canonical (
    .clk(clk), .rst_n(rst_n), .run(1'b1), .fn(pe_pkg::ALU_OR), .src(pe_pkg::SRC_ZA),
    .reg_a(3'd0), .reg_b(3'd0), .ctl_reg(3'd0), .mem_rn(3'd0),
    .exmem_wb_v(1'b0), .exmem_wb_reg(3'd0),
    .memwb_v(memwb_valid), .memwb_reg(write_address),
    .wb_sel(pe_pkg::WB_IMM), .q_sel(pe_pkg::Q_HOLD), .imm(immediate), .mem_rsp(4'd0),
    .carry_in(1'b0), .shl_in_f(1'b0), .shl_in_q(1'b0),
    .shr_in_f(1'b0), .shr_in_q(1'b0),
    .zero_sel_in(1'b0), .carry_group_g(), .carry_group_p(), .zero_sel_out(),
    .result_zero(),
    .shl_out_f(), .shl_out_q(), .shr_out_f(), .shr_out_q(),
    .op_c(), .op_m(), .reg_view(canonical_registers), .q_view()
  );

  function automatic logic [3:0] four_state_word(input integer encoding);
    integer digit;
    for (digit = 0; digit < 4; digit = digit + 1) begin
      case ((encoding >> (2*digit)) & 3)
        0: four_state_word[digit] = 1'b0;
        1: four_state_word[digit] = 1'b1;
        2: four_state_word[digit] = 1'bx;
        3: four_state_word[digit] = 1'bz;
        default: $fatal(1, "FAIL: invalid four-state digit");
      endcase
    end
  endfunction

  task automatic compare;
    checks = checks + 1;
    if (spade_views[58:27] !== expected_registers)
      $fatal(1, "FAIL: packed register word order differs from independent expectation");
    if (spade_views !== rtl_views || spade_views !== expected_views)
      $fatal(1, "FAIL: packed nibble views differ at check %0d: Spade=%h RTL=%h expected=%h",
        checks, spade_views, rtl_views, expected_views);
    if (spade_ports !== rtl_ports || spade_ports !== expected_ports)
      $fatal(1, "FAIL: packed port slices differ at check %0d", checks);
    if (spade_rank !== rtl_rank || spade_rank !== expected_rank)
      $fatal(1, "FAIL: scalar words or explicit one-bit vector selects differ at check %0d", checks);
    if (check_canonical && spade_views[58:27] !== canonical_registers)
      $fatal(1, "FAIL: register view differs from canonical pe_nibble at check %0d", checks);
  endtask

  task automatic tick;
    @(posedge clk);
    if (write_enable) begin
      expected_registers[4*write_address+:4] = write_data;
      expected_scalar_words[write_address[0]] = write_data[0];
    end
    #1;
    compare();
  endtask

  task automatic commit_value(input logic [2:0] target, input logic [3:0] value);
    @(negedge clk);
    immediate = value;
    write_enable = 1'b0;
    memwb_valid = 1'b0;
    tick();
    tick();
    @(negedge clk);
    write_address = target;
    read_address = target;
    write_data = value;
    write_enable = 1'b1;
    memwb_valid = 1'b1;
    tick();
    @(negedge clk);
    write_enable = 1'b0;
    memwb_valid = 1'b0;
  endtask

  initial begin
    for (address = 0; address < pe_pkg::NUM_REGS; address = address + 1) begin
      @(negedge clk);
      write_address = 3'(address);
      read_address = 3'(address);
      write_enable = 1'b1;
      tick();
    end
    @(negedge clk);
    write_enable = 1'b0;
    rst_n = 1'b1;
    check_canonical = 1'b1;
    tick();

    for (sample = 0; sample < 16; sample = sample + 1)
      for (address = 0; address < pe_pkg::NUM_REGS; address = address + 1)
        commit_value(3'(address), 4'(sample));

    for (sample = 0; sample < 4096; sample = sample + 1) begin
      @(negedge clk);
      alu_f = 4'(sample);
      q = 4'(sample >> 4);
      shift_links = 4'(sample >> 8);
      read_address = 3'(sample);
      port_data = {4'(sample), 4'(sample >> 4), 4'(sample >> 8), 4'(sample ^ 7),
                   4'(sample >> 2), 4'(sample >> 6), 4'(sample ^ 3), 4'(sample >> 1)};
      wide_data = {8'(sample), 44'habcde123456, 8'(sample >> 4)};
      single_bit = 1'(sample);
      tick();
    end

    // Only data carries X/Z. Unknown controls, indices and one-bit Z coercion are outside this gate.
    for (sample = 0; sample < 256; sample = sample + 1) begin
      @(negedge clk);
      alu_f = four_state_word(sample);
      q = four_state_word(255 - sample);
      shift_links = 4'b0101;
      port_data = {8{four_state_word(sample)}};
      wide_data = {15{four_state_word(255 - sample)}};
      tick();
      commit_value(3'(sample), four_state_word(sample));
    end

    $display("PASS: 4096 packed/shift cases, 256 X/Z slice cases, 384 canonical nibble writes; %0d checks", checks);
    $display("PASS");
    $finish;
  end
endmodule
