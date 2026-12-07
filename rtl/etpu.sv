// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// eTPU: a 2 x 2 INT8 weight-stationary multiply-accumulate array with 32-bit accumulators and a
// ReLU on the read-out. It is the RTL of `crates/etpu`, and the two agree cycle for cycle. The
// operation names and codes are the ones in `crates/etpu/src/lib.rs`.
//
// Every operation takes one clock. `op` is the two-bit code and `op_data` the 16-bit word:
//   0 NOP     ignores op_data; out_valid drops and out_data holds
//   1 LOAD    op_data holds two INT8 weights, the low byte first, for the next weight row
//   2 STREAM  op_data holds two INT8 activations, the low byte first; each row's accumulator
//             adds its dot product
//   3 READ    returns ReLU of the next accumulator row on out_data with out_valid high; after
//             the second row, the accumulators clear
// op_data must be zero for NOP and READ. The model rejects other words, so the testbench never
// sends them.
module etpu (
    input  logic        clk,
    input  logic        rst_n,
    input  logic [1:0]  op,
    input  logic [15:0] op_data,
    output logic        out_valid,
    output logic [31:0] out_data
);
  localparam logic [1:0] OP_LOAD = 2'd1;
  localparam logic [1:0] OP_STREAM = 2'd2;
  localparam logic [1:0] OP_READ = 2'd3;

  // Packed arrays, so synthesis keeps them as plain registers rather than inferring memories.
  // Their elements are unsigned, so the products cast the weights to signed, and the sums are
  // the same 32-bit two's complement words either way. A row of weights is one op_data word,
  // low byte in weight[r][0]. Rows are selected whole by load_row and read_row.
  logic [1:0][1:0][7:0] weight;
  logic [1:0][31:0]     acc;
  logic                 load_row;
  logic                 read_row;

  logic signed [7:0]    act0;
  logic signed [7:0]    act1;
  logic [1:0][31:0]     acc_next;
  logic [31:0]          acc_read;
  logic [31:0]          relu_out;

  assign act0 = op_data[7:0];
  assign act1 = op_data[15:8];

  // The products are formed at 32 bits, so an INT8 x INT8 product cannot overflow its operands.
  for (genvar r = 0; r < 2; r++) begin : g_row
    logic signed [31:0] prod0;
    logic signed [31:0] prod1;
    assign prod0 = 32'(signed'(weight[r][0])) * 32'(signed'(act0));
    assign prod1 = 32'(signed'(weight[r][1])) * 32'(signed'(act1));
    assign acc_next[r] = acc[r] + prod0 + prod1;
  end

  assign acc_read = acc[read_row];
  assign relu_out = acc_read[31] ? 32'd0 : acc_read;

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      weight <= '0;
      acc <= '0;
      load_row <= 1'b0;
      read_row <= 1'b0;
      out_valid <= 1'b0;
      out_data <= '0;
    end else begin
      out_valid <= 1'b0;
      case (op)
        OP_LOAD: begin
          weight[load_row] <= op_data;
          load_row <= ~load_row;
        end
        OP_STREAM: begin
          acc <= acc_next;
        end
        OP_READ: begin
          out_valid <= 1'b1;
          out_data <= relu_out;
          read_row <= ~read_row;
          if (read_row) acc <= '0;
        end
        default: ;
      endcase
    end
  end
endmodule
