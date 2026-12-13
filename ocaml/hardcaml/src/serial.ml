(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds the serial client of systemverilog/rtl/br_efpga_client.sv, which lets a fabric use one arbiter client.
   While idle, each shift takes one bit into a 23-bit command {write, addr, data} and moves the
   response out by one bit. A rising go starts the command, which waits for its grant and then its
   response. The fabric reads busy and rsp_bit, and both are registers. *)

open Hardcaml
open Signal

(* Holds the phases of the client. *)
let phase_idle = 0
let phase_issue = 1
let phase_wait = 2

(* Holds the client's outputs: the fabric's busy and rsp_bit, and the request for the arbiter. *)
type t = { busy : Signal.t; rsp_bit : Signal.t; request : Bridge.request }

(* Builds the client. [bit_in], [shift] and [go] are the fabric's outputs. [granted], [rsp_valid]
   and [rsp_data] are the arbiter's grant and response for this client. *)
let create ~clock ~clear ~bit_in ~shift ~go ~granted ~rsp_valid ~rsp_data =
  let spec = Reg_spec.create ~clear () ~clock in
  let phase = wire 2 in
  let go_q = reg spec go in
  let go_edge = go &: ~:go_q in
  let idle = phase ==:. phase_idle and issue = phase ==:. phase_issue in
  let wait = phase ==:. phase_wait in
  let cmd = wire 23 and rsp = wire 16 in
  (* Shifts are taken only while idle, and a response is taken only while waiting for it. *)
  let shifting = idle &: shift in
  let responded = wait &: rsp_valid in
  cmd <== reg spec ~enable:shifting (concat_msb [ select cmd 21 0; bit_in ]);
  rsp
  <== reg spec
        ~enable:(shifting |: responded)
        (mux2 responded rsp_data (concat_msb [ select rsp 14 0; gnd ]));
  let k p = of_int ~width:2 p in
  phase
  <== reg spec
        (mux phase
           [
             mux2 go_edge (k phase_issue) (k phase_idle);
             mux2 granted (k phase_wait) (k phase_issue);
             mux2 rsp_valid (k phase_idle) (k phase_wait);
             zero 2;
           ]);
  {
    busy = ~:idle;
    rsp_bit = bit rsp 15;
    request =
      {
        Bridge.valid = issue;
        write = issue &: bit cmd 22;
        addr = select cmd 21 16;
        wdata = select cmd 15 0;
      };
  }
