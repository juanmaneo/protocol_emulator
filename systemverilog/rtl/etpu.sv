// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// eTPU: a 2 x 2 INT8 weight-stationary multiply-accumulate array with ACC_W-bit accumulators and a
// ReLU on the read-out. It is the RTL of `crates/etpu`, and the two agree cycle for cycle. The
// operation names and codes are the ones in `crates/etpu/src/lib.rs`.
//
// `op` and `op_data` are registered on entry, so an operation takes effect one clock after the
// edge that samples it. `op` is the two-bit code and `op_data` the 16-bit word:
//   0 NOP     ignores op_data; out_valid drops and out_data holds
//   1 LOAD    op_data holds two INT8 weights, the low byte first, for the next weight row
//   2 STREAM  op_data holds two INT8 activations, the low byte first; each row's accumulator
//             adds its dot product
//   3 READ    returns ReLU of the next accumulator row on out_data with out_valid high; after
//             the second row, the accumulators clear
// A READ sampled on edge n shows on out_valid and out_data after edge n+1. op_data must be zero
// for NOP and READ. The model rejects other words, so the testbench never sends them.
//
// The MAC is two-stage so no cycle carries both the multipliers and the accumulator adder: the
// clock after a STREAM registers the four products, and the next clock adds them into the
// accumulators. A READ that lands on the completing clock returns the completing value through
// one extra mux on out_data, so its result is the same word the older one-cycle MAC would have
// given, and the port needs no extra wait state.
//
// The accumulators wrap modulo 2^ACC_W, and the ReLU reads bit ACC_W-1 as the sign. A STREAM adds
// at most 2^15 in magnitude to a row (two products of -128 x -128). With worst-case operands,
// 2^(ACC_W-16)-1 STREAMs after a clear cannot wrap, and the next one can: 255 at 24 bits, 65,535
// at 32. out_data is 32 bits, zero-extended from ACC_W. ACC_W must be 8 to 32: a narrower
// accumulator would drop operand bits, which -Wall flags as unused. The default, 32, matches
// DEFAULT_ACC_W in `crates/etpu/src/lib.rs`, which must change with it.
module etpu #(
    parameter int ACC_W = 32
) (
    input  logic        clk,
    input  logic        rst_n,
    input  logic [1:0]  op,
    input  logic [15:0] op_data,
    output logic        out_valid,
    output logic [31:0] out_data
);
  localparam logic [1:0] OP_NOP = 2'd0;
  localparam logic [1:0] OP_LOAD = 2'd1;
  localparam logic [1:0] OP_STREAM = 2'd2;
  localparam logic [1:0] OP_READ = 2'd3;

  if (ACC_W < 8 || ACC_W > 32) begin : g_acc_w_range
    $error("ACC_W must be 8 to 32");
  end

  // The input registers start the MAC path. op_data needs no reset: the core reads it only for
  // LOAD and STREAM, and op_reg is reset to NOP.
  logic [1:0]  op_reg;
  logic [15:0] op_data_reg;

  always_ff @(posedge clk) begin
    if (!rst_n) op_reg <= OP_NOP;
    else op_reg <= op;
  end

  always_ff @(posedge clk) op_data_reg <= op_data;

  // Packed arrays, so synthesis keeps them as plain registers rather than inferring memories.
  // Their elements are unsigned, so the products cast the weights to signed, and the sums are
  // the same ACC_W-bit two's complement words either way. A row of weights is one op_data word,
  // low byte in weight[r][0]. Rows are selected whole by load_row and read_row.
  logic [1:0][1:0][7:0]  weight;
  logic [1:0][ACC_W-1:0] acc;
  logic                  load_row;
  logic                  read_row;

  logic signed [7:0]     act0;
  logic signed [7:0]     act1;
  // Stage 1 products, extended to accumulator width, and their registered copy. prod_q holds one
  // clock of MAC work so no clock carries both the multipliers and the accumulator adder.
  logic [1:0][1:0][ACC_W-1:0] prod_d;
  logic [1:0][1:0][ACC_W-1:0] prod_q;
  logic                        s1_valid;
  logic [1:0][ACC_W-1:0] acc_next;
  logic [ACC_W-1:0]      acc_read;
  logic [ACC_W-1:0]      read_val;
  logic [31:0]           relu_out;

  assign act0 = op_data_reg[7:0];
  assign act1 = op_data_reg[15:8];

  // An INT8 x INT8 product lies between -16256 and 16384, so it fits in 16 bits. An accumulator
  // narrower than 16 bits keeps only the low ACC_W bits of a product, which is the same modulo
  // 2^ACC_W, so the products are formed at min(ACC_W, 16) bits and every product bit is used. The
  // two products and the accumulator are carry-save compressed before one ACC_W-bit addition. This
  // avoids serial carry-propagate additions and keeps the accumulator modulo 2^ACC_W.
  localparam int PROD_W = ACC_W < 16 ? ACC_W : 16;
  localparam int ADD_LEVELS = $clog2(ACC_W);

  for (genvar r = 0; r < 2; r++) begin : g_row
    logic signed [PROD_W-1:0] prod0;
    logic signed [PROD_W-1:0] prod1;
    logic [ACC_W-1:0]         csa_sum;
    logic [ACC_W-1:0]         csa_carry;
    logic [ACC_W*ADD_LEVELS-1:0]         add_p;
    logic [ACC_W*(ADD_LEVELS+1)-1:0]     add_g;
    assign prod0 = PROD_W'(signed'(weight[r][0])) * PROD_W'(signed'(act0));
    assign prod1 = PROD_W'(signed'(weight[r][1])) * PROD_W'(signed'(act1));
    assign prod_d[r][0] = ACC_W'(prod0);
    assign prod_d[r][1] = ACC_W'(prod1);
    // Stage 2: the carry-save compression reads the registered products, so the clock that adds
    // them into the accumulator carries no multiplier delay.
    assign csa_sum = acc[r] ^ prod_q[r][0] ^ prod_q[r][1];
    assign csa_carry =
        ((acc[r] & prod_q[r][0]) | (acc[r] & prod_q[r][1]) | (prod_q[r][0] & prod_q[r][1])) << 1;

    // Parallel-prefix carry computation avoids the long carry-propagation chain of a plain '+'
    // across the full accumulator width.
    // One ordered process exposes the feed-forward levels to event-driven tools instead of
    // making each slice a separate driver of a vector that it also reads. Synthesis unrolls
    // the constant loops into the same prefix tree; blocking copies retain four-state values.
    always_comb begin
      add_p = '0;
      add_g = '0;
      add_p[0 +: ACC_W] = csa_sum ^ csa_carry;
      add_g[0 +: ACC_W] = csa_sum & csa_carry;
      for (int level = 0; level < ADD_LEVELS; level++) begin
        for (int bit_index = 0; bit_index < ACC_W; bit_index++) begin
          if (bit_index >= (1 << level)) begin
            add_g[(level + 1) * ACC_W + bit_index] =
                add_g[level * ACC_W + bit_index] |
                (add_p[level * ACC_W + bit_index] &
                 add_g[level * ACC_W + bit_index - (1 << level)]);
            if (level + 1 < ADD_LEVELS) begin
              add_p[(level + 1) * ACC_W + bit_index] =
                  add_p[level * ACC_W + bit_index] &
                  add_p[level * ACC_W + bit_index - (1 << level)];
            end
          end else begin
            add_g[(level + 1) * ACC_W + bit_index] = add_g[level * ACC_W + bit_index];
            if (level + 1 < ADD_LEVELS) begin
              add_p[(level + 1) * ACC_W + bit_index] = add_p[level * ACC_W + bit_index];
            end
          end
        end
      end
    end
    for (genvar bit_index = 0; bit_index < ACC_W; bit_index++) begin : g_sum_bit
      if (bit_index == 0) begin : g_lsb
        assign acc_next[r][bit_index] = add_p[bit_index];
      end else begin : g_upper
        assign acc_next[r][bit_index] =
            add_p[bit_index] ^ add_g[ADD_LEVELS * ACC_W + bit_index - 1];
      end
    end
  end

  // A READ on the completing clock returns the stage-2 value instead of the old accumulator. The
  // select is registered, so the extra mux adds one level after the adder, not a new path.
  logic read_mac;
  assign read_mac = (op_reg == OP_READ) && s1_valid;
  assign acc_read = acc[read_row];
  assign read_val = read_mac ? acc_next[read_row] : acc_read;
  assign relu_out = read_val[ACC_W-1] ? 32'd0 : 32'(read_val);

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      weight <= '0;
      acc <= '0;
      load_row <= 1'b0;
      read_row <= 1'b0;
      out_valid <= 1'b0;
      out_data <= '0;
      s1_valid <= 1'b0;
      prod_q <= '0;
    end else begin
      out_valid <= 1'b0;
      // Stage 2: one clock after the STREAM registered its products, add them into the
      // accumulators. This runs every clock s1_valid is high, regardless of the case below.
      if (s1_valid) acc <= acc_next;
      case (op_reg)
        OP_LOAD: begin
          weight[load_row] <= op_data_reg;
          load_row <= ~load_row;
        end
        OP_READ: begin
          out_valid <= 1'b1;
          out_data <= relu_out;
          read_row <= ~read_row;
          // A third READ one clock after the second would clear over the stage-2 write; the port
          // never issues one, because it waits for out_valid between READs.
          if (read_row) acc <= '0;
        end
        default: ;
      endcase
      // Stage 1: register the products on the STREAM clock itself.
      if (op_reg == OP_STREAM) begin
        prod_q <= prod_d;
        s1_valid <= 1'b1;
      end else begin
        s1_valid <= 1'b0;
      end
    end
  end
endmodule
