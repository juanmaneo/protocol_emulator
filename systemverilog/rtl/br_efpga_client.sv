// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Serial SRAM client that lets the bridge eFPGA fabric (br_efpga) use one br_sram_arbiter slot,
// intended for client 3. Fabric LUT outputs are single bits, so commands go in and responses come
// out through one shared shift chain.
//
// Fabric side (bit_in, shift, go from the fabric; busy, rsp_bit to the fabric):
// - On a rising edge with shift high while idle, cmd_q <= {cmd_q[21:0], bit_in} and
//   rsp_q <= {rsp_q[14:0], 1'b0}. After 23 shifts cmd_q holds {write, addr[5:0], wdata[15:0]},
//   with write the first bit shifted in. rsp_bit is rsp_q[15], so the previous response comes out
//   MSB first: rsp_bit shows bit 15 before the first shift, bit 14 after it, and so on. The first
//   16 shifts of a command therefore read out the whole previous response.
// - A request starts on a rising edge that samples go high while the previous edge sampled it low,
//   and the client is idle. A shift on that same edge still applies, so go may rise together with
//   the last command bit. A go held high does not start another request, and a go edge sampled
//   while busy is ignored, even if go is still high once the client is idle again.
// - Shifts sampled while busy are ignored: cmd_q and rsp_q hold, and cmd_q drives the arbiter
//   request directly. A later go without new shifts repeats the same command.
//
// Timing, with E the edge that samples the go rising edge, and G the edge that ends the grant cycle
// (the first cycle after E in which req_ready is high):
//   after E    busy and req_valid go high; the request is cmd_q.
//   edge G     the SRAM performs the access; req_valid drops and the client waits for the response.
//   edge G+2   the response cycle ends: rsp_q <= rsp_data and busy drops.
// Without contention busy is high for three cycles: the grant cycle, the wait cycle and the response
// cycle. Each cycle the grant is delayed adds one. A delay is either another client's grant, of
// which there are at most three because each one advances the round-robin pointer toward this
// client, or a cycle in which the bridge hides this client after a client 0 read (br_bridge).
// Hidden cycles are never consecutive: after a client 0 read, the bridge does not accept another
// one while this client requests (cpu_yield), so each hidden cycle is followed by a grant, and
// there are at most four. That gives at most seven delays and ten busy cycles. The bound follows
// from the arbiter and bridge rules; no bench sweep checks it. The client is idle from edge G+2, so
// the next shift or go is sampled on edge G+3 at the earliest. A shift or go sampled on edge G+2 is
// ignored. A write response is the word written, since the SRAM is write-through.
//
// Arbiter side, the same shape as br_cache's arb_* port (from br_sram_arbiter):
// - req_ready is the combinational grant; the SRAM performs the access on that rising edge.
// - rsp_valid/rsp_data are valid two cycles after the grant cycle, with no backpressure.
// req_valid and req_write are low in reset. req_addr and req_wdata always show cmd_q, which the
// arbiter only uses while req_valid is high (and req_wdata only for writes).
//
// Reset is synchronous and active low. It clears cmd_q, rsp_q, the go edge detector and any
// request in flight. The edge detector resets to go low, so a go already high when reset ends
// counts as a rising edge; the fabric drives zero after reset unless configured otherwise.
module br_efpga_client (
    input  logic        clk,
    input  logic        rst_n,

    // Fabric side.
    input  logic        bit_in,
    input  logic        shift,
    input  logic        go,
    output logic        busy,
    output logic        rsp_bit,

    // Arbiter side, connected to this client's slot of br_sram_arbiter.
    output logic        req_valid,
    output logic        req_write,
    output logic [5:0]  req_addr,
    output logic [15:0] req_wdata,
    input  logic        req_ready,
    input  logic        rsp_valid,
    input  logic [15:0] rsp_data
);
  typedef enum logic [1:0] {
    IDLE,
    ISSUE,
    WAIT
  } state_t;

  state_t      state_q;
  logic        go_q;
  logic [22:0] cmd_q;
  logic [15:0] rsp_q;

  assign busy = (state_q != IDLE);
  assign rsp_bit = rsp_q[15];

  assign req_valid = rst_n && (state_q == ISSUE);
  assign req_write = req_valid && cmd_q[22];
  assign req_addr = cmd_q[21:16];
  assign req_wdata = cmd_q[15:0];

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      state_q <= IDLE;
      go_q <= 1'b0;
      cmd_q <= '0;
      rsp_q <= '0;
    end else begin
      go_q <= go;

      case (state_q)
        IDLE: begin
          if (shift) begin
            cmd_q <= {cmd_q[21:0], bit_in};
            rsp_q <= {rsp_q[14:0], 1'b0};
          end
          if (go && !go_q) state_q <= ISSUE;
        end

        ISSUE: begin
          if (req_ready) state_q <= WAIT;
        end

        WAIT: begin
          if (rsp_valid) begin
            rsp_q <= rsp_data;
            state_q <= IDLE;
          end
        end

        default: state_q <= IDLE;
      endcase
    end
  end
endmodule
