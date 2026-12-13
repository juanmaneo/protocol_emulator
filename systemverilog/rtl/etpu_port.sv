// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Serial operand mover between the SRAM arbiter and the eTPU operation port.
// A rising start edge in idle captures the addresses and count. The FSM then reads two LOAD words,
// streams stream_count words, issues two READs, and writes both 32-bit results low half first.
// Exactly one SRAM request is outstanding at a time; each state waits for its arbiter response.
// Start edges seen while busy are ignored, and a start held high does not retrigger after done.
module etpu_port (
    input  logic        clk,
    input  logic        rst_n,
    input  logic        start,
    input  logic [5:0]  base_addr,
    input  logic [5:0]  stream_addr,
    input  logic [5:0]  stream_count,
    input  logic [5:0]  result_addr,
    output logic        busy,
    output logic        done,
    output logic        req_valid,
    output logic        req_write,
    output logic [5:0]  req_addr,
    output logic [15:0] req_wdata,
    input  logic        req_ready,
    input  logic        rsp_valid,
    input  logic [15:0] rsp_data,
    output logic [1:0]  op,
    output logic [15:0] op_data,
    input  logic        out_valid,
    input  logic [31:0] out_data
);
  localparam logic [1:0] OP_NOP    = 2'd0;
  localparam logic [1:0] OP_LOAD   = 2'd1;
  localparam logic [1:0] OP_STREAM = 2'd2;
  localparam logic [1:0] OP_READ   = 2'd3;

  typedef enum logic [3:0] {
    ST_IDLE,
    ST_REQ_BASE0,
    ST_WAIT_BASE0,
    ST_REQ_BASE1,
    ST_WAIT_BASE1,
    ST_LOAD0,
    ST_LOAD1,
    ST_REQ_STREAM,
    ST_WAIT_STREAM,
    ST_STREAM,
    ST_READ0,
    ST_WAIT_READ0,
    ST_READ1,
    ST_WAIT_READ1,
    ST_REQ_WRITE,
    ST_WAIT_WRITE
  } state_t;

  state_t       state_q;
  logic         start_q;
  logic [5:0]   base_addr_q;
  logic [5:0]   stream_addr_q;
  logic [5:0]   stream_remaining_q;
  logic [5:0]   result_addr_q;
  logic [15:0]  load_word0_q;
  logic [15:0]  load_word1_q;
  logic [15:0]  stream_word_q;
  logic [3:0][15:0] result_half_q;
  logic [1:0]   write_index_q;

  assign busy = (state_q != ST_IDLE);

  always_comb begin
    req_valid = 1'b0;
    req_write = 1'b0;
    req_addr = '0;
    req_wdata = '0;
    op = OP_NOP;
    op_data = '0;

    case (state_q)
      ST_REQ_BASE0: begin
        req_valid = 1'b1;
        req_addr = base_addr_q;
      end
      ST_REQ_BASE1: begin
        req_valid = 1'b1;
        req_addr = base_addr_q + 6'd1;
      end
      ST_REQ_STREAM: begin
        req_valid = 1'b1;
        req_addr = stream_addr_q;
      end
      ST_REQ_WRITE: begin
        req_valid = 1'b1;
        req_write = 1'b1;
        req_addr = result_addr_q + {4'd0, write_index_q};
        req_wdata = result_half_q[write_index_q];
      end
      ST_LOAD0: begin
        op = OP_LOAD;
        op_data = load_word0_q;
      end
      ST_LOAD1: begin
        op = OP_LOAD;
        op_data = load_word1_q;
      end
      ST_STREAM: begin
        op = OP_STREAM;
        op_data = stream_word_q;
      end
      ST_READ0, ST_READ1: op = OP_READ;
      default: ;
    endcase
  end

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= ST_IDLE;
      start_q <= 1'b0;
      base_addr_q <= '0;
      stream_addr_q <= '0;
      stream_remaining_q <= '0;
      result_addr_q <= '0;
      load_word0_q <= '0;
      load_word1_q <= '0;
      stream_word_q <= '0;
      result_half_q <= '0;
      write_index_q <= '0;
      done <= 1'b0;
    end else begin
      start_q <= start;
      done <= 1'b0;

      case (state_q)
        ST_IDLE: begin
          if (start && !start_q) begin
            base_addr_q <= base_addr;
            stream_addr_q <= stream_addr;
            stream_remaining_q <= stream_count;
            result_addr_q <= result_addr;
            state_q <= ST_REQ_BASE0;
          end
        end
        ST_REQ_BASE0: begin
          if (req_ready) state_q <= ST_WAIT_BASE0;
        end
        ST_WAIT_BASE0: begin
          if (rsp_valid) begin
            load_word0_q <= rsp_data;
            state_q <= ST_REQ_BASE1;
          end
        end
        ST_REQ_BASE1: begin
          if (req_ready) state_q <= ST_WAIT_BASE1;
        end
        ST_WAIT_BASE1: begin
          if (rsp_valid) begin
            load_word1_q <= rsp_data;
            state_q <= ST_LOAD0;
          end
        end
        ST_LOAD0: state_q <= ST_LOAD1;
        ST_LOAD1: begin
          if (stream_remaining_q == 6'd0) state_q <= ST_READ0;
          else state_q <= ST_REQ_STREAM;
        end
        ST_REQ_STREAM: begin
          if (req_ready) state_q <= ST_WAIT_STREAM;
        end
        ST_WAIT_STREAM: begin
          if (rsp_valid) begin
            stream_word_q <= rsp_data;
            state_q <= ST_STREAM;
          end
        end
        ST_STREAM: begin
          stream_remaining_q <= stream_remaining_q - 6'd1;
          stream_addr_q <= stream_addr_q + 6'd1;
          if (stream_remaining_q == 6'd1) state_q <= ST_READ0;
          else state_q <= ST_REQ_STREAM;
        end
        ST_READ0: state_q <= ST_WAIT_READ0;
        ST_WAIT_READ0: begin
          if (out_valid) begin
            result_half_q[0] <= out_data[15:0];
            result_half_q[1] <= out_data[31:16];
            state_q <= ST_READ1;
          end
        end
        ST_READ1: state_q <= ST_WAIT_READ1;
        ST_WAIT_READ1: begin
          if (out_valid) begin
            result_half_q[2] <= out_data[15:0];
            result_half_q[3] <= out_data[31:16];
            write_index_q <= 2'd0;
            state_q <= ST_REQ_WRITE;
          end
        end
        ST_REQ_WRITE: begin
          if (req_ready) state_q <= ST_WAIT_WRITE;
        end
        ST_WAIT_WRITE: begin
          if (rsp_valid) begin
            if (write_index_q == 2'd3) begin
              state_q <= ST_IDLE;
              done <= 1'b1;
            end else begin
              write_index_q <= write_index_q + 2'd1;
              state_q <= ST_REQ_WRITE;
            end
          end
        end
        default: state_q <= ST_IDLE;
      endcase
    end
  end
endmodule
