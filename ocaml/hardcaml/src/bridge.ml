(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds one bridge of a brick without its cache: a 64 x 16 SRAM and the round-robin arbiter of
   rtl/br_sram_arbiter.sv, with four clients. A grant in clock g performs its access on the edge
   that ends g, and its response is visible in clock g + 2, as crates/protocol_emulator/src/brick/
   bridge.rs does. The SRAM starts at zero and clear does not reset it. Clear holds off grants, as
   reset does in the RTL. *)

open Hardcaml
open Signal

(* Holds the arbiter clients of one bridge: the CPU, two eTPU ports and the eFPGA client. *)
let clients = 4

(* Holds the words of one bridge SRAM. *)
let sram_words = 64

(* Names the SRAM of bridge [bridge]. The test bench finds it by this name to preload and read it,
   without an access. *)
let sram_name bridge = Printf.sprintf "bridge%d_sram" bridge

(* Holds one client's request for one clock. A read ignores [wdata]. *)
type request = { valid : Signal.t; write : Signal.t; addr : Signal.t; wdata : Signal.t }

(* Holds what the bridge drives in one clock. The response data is shared by all clients, and only
   the client that the response is for sees [rsp_valid]. *)
type t = { grant : Signal.t array; rsp_valid : Signal.t array; rsp_data : Signal.t }

(* Builds bridge [bridge] with one request per client. *)
let create ~bridge ~clock ~clear ~(requests : request array) =
  let spec = Reg_spec.create ~clear () ~clock in
  let valid = Array.to_list (Array.map (fun r -> r.valid &: ~:clear) requests) in
  (* The round robin starts at [rr] and tries each client once, wrapping after the last. The first
     requesting client in that order wins, so each start gives one winner. *)
  let rr = wire 2 in
  let winner_from start =
    List.fold_right
      (fun offset rest ->
        let client = (start + offset) mod clients in
        mux2 (List.nth valid client) (of_int ~width:2 client) rest)
      (List.init clients Fun.id) (zero 2)
  in
  let winner = mux rr (List.init clients winner_from) in
  let any_valid = List.fold_left ( |: ) gnd valid in
  let picked field = mux winner (Array.to_list (Array.map field requests)) in
  let write = picked (fun r -> r.write) in
  let addr = picked (fun r -> r.addr) in
  let wdata = picked (fun r -> r.wdata) in
  let write_enable = any_valid &: write in
  let sram =
    multiport_memory sram_words ~name:(sram_name bridge)
      ~write_ports:
        [|
          {
            Write_port.write_clock = clock;
            write_address = addr;
            write_enable;
            write_data = wdata;
          };
        |]
      ~read_addresses:[| addr |]
  in
  (* The SRAM output is the word that the grant read, or the word it wrote. Both are captured on
     the grant's edge, and the response follows two edges later. *)
  let sram_out = reg spec ~enable:any_valid (mux2 write wdata sram.(0)) in
  let rdata = reg spec sram_out in
  let granted_v = reg spec any_valid and granted_c = reg spec winner in
  let responding_v = reg spec granted_v and responding_c = reg spec granted_c in
  rr <== reg spec ~enable:any_valid (winner +:. 1);
  {
    grant = Array.init clients (fun c -> any_valid &: (winner ==:. c));
    rsp_valid = Array.init clients (fun c -> responding_v &: (responding_c ==:. c));
    rsp_data = rdata;
  }
