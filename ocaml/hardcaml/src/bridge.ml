(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds the brick's shared 64 x 16 SRAM and three-client round-robin arbiter. A grant in clock g
   performs its access on the edge that ends g, and its response is visible in clock g + 2. The SRAM
   starts at zero and clear does not reset it. Clear holds off grants, as reset does in the RTL. *)

open Hardcaml
open Signal

(* Holds the shared-SRAM clients: CPU, single-port eTPU and eFPGA serial client. *)
let clients = 3

(* Holds the words of the brick's shared SRAM. *)
let sram_words = 64

(* Names the shared SRAM for the simulator test bench. *)
let sram_name () = "brick_sram"

(* Holds one client's request for one clock. A read ignores [wdata]. *)
type request = { valid : Signal.t; write : Signal.t; addr : Signal.t; wdata : Signal.t }

(* Holds the arbiter outputs in one clock. Response data is shared, and only its client sees
   [rsp_valid]. *)
type t = { grant : Signal.t array; rsp_valid : Signal.t array; rsp_data : Signal.t }

(* Builds the shared SRAM arbiter with one request per client. *)
let create ~clock ~clear ~(requests : request array) =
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
    multiport_memory sram_words ~name:(sram_name ())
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
  let rr_next = mux2 (winner ==:. (clients - 1)) (zero 2) (winner +:. 1) in
  rr <== reg spec ~enable:any_valid rr_next;
  {
    grant = Array.init clients (fun c -> any_valid &: (winner ==:. c));
    rsp_valid = Array.init clients (fun c -> responding_v &: (responding_c ==:. c));
    rsp_data = rdata;
  }
