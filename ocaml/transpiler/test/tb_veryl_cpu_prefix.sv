// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_veryl_cpu_prefix #(
    parameter int SLICES = 3
);
  localparam int W = 4 * SLICES;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic imem_we = 1'b0;
  logic [5:0] imem_addr = '0;
  logic [15:0] imem_data = '0;
  logic req_valid;
  logic req_write;
  logic [6:0] req_addr;
  logic [31:0] req_wdata;
  logic rsp_valid = 1'b0;
  logic [31:0] rsp_data = '0;
  logic [W-1:0] operand_a;
  logic [W-1:0] operand_b;
  logic [W-1:0] expected;
  logic stored = 1'b0;
  logic trap;
  integer seed = 42;

  always #5 clk = ~clk;

  protocol_emulator #(.SLICES(SLICES)) dut (
      .clk, .rst_n, .pins_in(8'b0), .pins_out(), .pc(),
      .imem_we, .imem_addr, .imem_data, .trap, .trap_pc(), .trap_word(),
      .mem_req_valid(req_valid), .mem_req_write(req_write),
      .mem_req_addr(req_addr), .mem_req_wdata(req_wdata),
      .mem_req_ready(1'b1), .mem_rsp_valid(rsp_valid), .mem_rsp_data(rsp_data),
      .carry_lo_in(1'b0), .carry_hi_out(), .zero_lo_in(1'b1), .zero_hi_out(),
      .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0), .shl_hi_out_f(), .shl_hi_out_q(),
      .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0), .shr_lo_out_f(), .shr_lo_out_q(),
      .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0), .flag_c_lo_out(), .flag_z_lo_out(),
      .cascade_advance(1'b1), .cascade_ready(), .cascade_trap_pending(),
      .cascade_trap_pc(), .cascade_trap_word()
  );

  // A serial bit recurrence is independent of the production grouped prefix tree and
  // retains known bits above an unknown carry whenever a generate/kill bit resolves it.
  function automatic logic [W-1:0] sum_bits(
      input logic [W-1:0] a, input logic [W-1:0] b);
    logic carry;
    carry = 1'b0;
    for (int i = 0; i < W; i++) begin
      sum_bits[i] = a[i] ^ b[i] ^ carry;
      carry = (a[i] & b[i]) | ((a[i] ^ b[i]) & carry);
    end
  endfunction

  always @(posedge clk) begin
    if (!rst_n) begin
      rsp_valid <= 1'b0;
      stored <= 1'b0;
    end else begin
      rsp_valid <= req_valid;
      if (req_valid) begin
        if (req_write) begin
          if (req_addr !== 7'd2 || req_wdata !== 32'(expected))
            $fatal(1, "FAIL: CPU SLICES=%0d a=%h b=%h stored=%h expected=%h",
                   SLICES, operand_a, operand_b, req_wdata, expected);
          stored <= 1'b1;
          rsp_data <= '0;
        end else begin
          case (req_addr)
            7'd0: rsp_data <= 32'(operand_a);
            7'd1: rsp_data <= 32'(operand_b);
            default: $fatal(1, "FAIL: unexpected CPU read address %h", req_addr);
          endcase
        end
      end
      if (trap) $fatal(1, "FAIL: CPU prefix program trapped");
    end
  end

  initial begin
    // Load only through the production instruction and data-memory interfaces.
    for (int address = 0; address < 64; address++) begin
      @(negedge clk);
      imem_we = 1'b1;
      imem_addr = 6'(address);
      case (address)
        0: imem_data = 16'hF100; // LD R1, [0]
        1: imem_data = 16'hF201; // LD R2, [1]
        2: imem_data = 16'h028A; // ADD AB, RAM, R1, R2
        3: imem_data = 16'hFA02; // ST R2, [2]
        default: imem_data = 16'h8004; // JMP 4
      endcase
    end
    @(negedge clk);
    imem_we = 1'b0;
    for (int trial = 0; trial < 128; trial++) begin
      rst_n = 1'b0;
      repeat (2) @(negedge clk);
      operand_a = W'($random(seed));
      operand_b = W'($random(seed));
      case (trial % 8)
        0: begin operand_a = '1; operand_b = W'(1); end
        1: begin operand_a = '0; operand_b = '0; end
        2: operand_a[trial % W] = 1'bx;
        3: operand_b[trial % W] = 1'bz;
        4: begin operand_a = '1; operand_b[trial % W] = 1'bx; end
        5: begin operand_b = '0; operand_a[trial % W] = 1'bz; end
        default: ;
      endcase
      expected = sum_bits(operand_a, operand_b);
      rst_n = 1'b1;
      repeat (50) @(negedge clk);
      if (!stored) $fatal(1, "FAIL: CPU did not store prefix result, SLICES=%0d", SLICES);
    end
    $display("PASS: 128 production CPU prefix cases SLICES=%0d including X/Z", SLICES);
    $display("PASS");
    $finish;
  end
endmodule
