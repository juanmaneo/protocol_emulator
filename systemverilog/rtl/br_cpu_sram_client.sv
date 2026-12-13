// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Adapts the CPU's 32-bit word requests to one 64 x 16 shared-SRAM client.
// CPU addresses 0..31 map to two consecutive SRAM halfwords, low half first. Addresses 32..127
// return zero for reads and discard writes without issuing an SRAM request.
module br_cpu_sram_client (
    input  logic        clk,
    input  logic        rst_n,

    input  logic        cpu_req_valid,
    input  logic        cpu_req_write,
    input  logic [6:0]  cpu_req_addr,
    input  logic [31:0] cpu_req_wdata,
    output logic        cpu_req_ready,
    output logic        cpu_rsp_valid,
    output logic [31:0] cpu_rsp_data,

    output logic        sram_req_valid,
    output logic        sram_req_write,
    output logic [5:0]  sram_req_addr,
    output logic [15:0] sram_req_wdata,
    input  logic        sram_req_ready,
    input  logic        sram_rsp_valid,
    input  logic [15:0] sram_rsp_data
);
  typedef enum logic [2:0] {
    IDLE,
    ISSUE_LO,
    WAIT_LO,
    ISSUE_HI,
    WAIT_HI,
    RESP_OUT_OF_RANGE
  } state_t;

  state_t      state_q;
  logic [4:0]  addr_q;
  logic        write_q;
  logic [31:0] wdata_q;
  logic [15:0] low_q;

  assign cpu_req_ready = rst_n && (state_q == IDLE);
  assign cpu_rsp_valid = rst_n &&
                         ((state_q == RESP_OUT_OF_RANGE) ||
                          ((state_q == WAIT_HI) && sram_rsp_valid));
  assign cpu_rsp_data = (state_q == RESP_OUT_OF_RANGE) ? 32'd0 : {sram_rsp_data, low_q};

  assign sram_req_valid = rst_n && ((state_q == ISSUE_LO) || (state_q == ISSUE_HI));
  assign sram_req_write = write_q;
  assign sram_req_addr = {addr_q, (state_q == ISSUE_HI)};
  assign sram_req_wdata = (state_q == ISSUE_HI) ? wdata_q[31:16] : wdata_q[15:0];

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= IDLE;
      addr_q <= '0;
      write_q <= 1'b0;
      wdata_q <= '0;
      low_q <= '0;
    end else begin
      case (state_q)
        IDLE: begin
          if (cpu_req_valid) begin
            if (cpu_req_addr[6:5] != 2'b00) begin
              state_q <= RESP_OUT_OF_RANGE;
            end else begin
              addr_q <= cpu_req_addr[4:0];
              write_q <= cpu_req_write;
              wdata_q <= cpu_req_wdata;
              if (cpu_req_write) low_q <= cpu_req_wdata[15:0];
              state_q <= ISSUE_LO;
            end
          end
        end
        ISSUE_LO: if (sram_req_ready) state_q <= WAIT_LO;
        WAIT_LO: begin
          if (sram_rsp_valid) begin
            if (!write_q) low_q <= sram_rsp_data;
            state_q <= ISSUE_HI;
          end
        end
        ISSUE_HI: if (sram_req_ready) state_q <= WAIT_HI;
        WAIT_HI: if (sram_rsp_valid) state_q <= IDLE;
        RESP_OUT_OF_RANGE: state_q <= IDLE;
        default: state_q <= IDLE;
      endcase
    end
  end
endmodule
