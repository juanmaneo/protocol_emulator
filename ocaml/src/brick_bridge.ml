(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models the brick's shared 64 x 16 SRAM and its three-client round-robin arbiter: CPU, eTPU and
   eFPGA serial client. A grant in cycle g performs the access on the clock that ends it, and the
   response is visible in cycle g + 2. The model has no cache, so a response is the SRAM word itself. *)

let sram_words = 64
let clients = 3

(* The arbiter clients are the CPU, the eTPU and the eFPGA serial client. *)
type request = { write : bool; addr : int; wdata : int }

type t = {
  sram : int array;
  mutable rr_start : int;
  mutable granted_q : int option;
  mutable responding_q : int option;
  mutable sram_out : int;
  mutable rdata_q : int;
}

let create () =
  {
    sram = Array.make sram_words 0;
    rr_start = 0;
    granted_q = None;
    responding_q = None;
    sram_out = 0;
    rdata_q = 0;
  }

let word bridge addr = bridge.sram.(addr)
let set_word bridge addr value = bridge.sram.(addr) <- value

(* Returns the first requesting client, counting from the round-robin start. *)
let arbitrate bridge (requests : request option array) =
  let rec find offset =
    if offset = clients then None
    else
      let client = (bridge.rr_start + offset) mod clients in
      match requests.(client) with
      | Some request -> Some (client, request)
      | None -> find (offset + 1)
  in
  find 0

let response bridge client =
  match bridge.responding_q with
  | Some owner when owner = client -> Some bridge.rdata_q
  | _ -> None

(* A write commits on this edge, and a read returns the word as it is now. *)
let clock bridge grant =
  bridge.rdata_q <- bridge.sram_out;
  bridge.responding_q <- bridge.granted_q;
  bridge.granted_q <- Option.map fst grant;
  match grant with
  | None -> ()
  | Some (client, request) ->
      if request.write then bridge.sram.(request.addr) <- request.wdata;
      bridge.sram_out <- bridge.sram.(request.addr);
      bridge.rr_start <- (client + 1) mod clients
