(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Serves the CPU's data memory from the bridges, as crates/protocol_emulator/src/brick/port.rs
   does. A 32-bit access is two 16-bit SRAM accesses on client 0 of one bridge, the low half first,
   and it completes when the high half's response arrives, so EX stalls until then. *)

type phase = Idle | Wait_low | Issue_high | Wait_high

type t = {
  mutable phase : phase;
  mutable bridge : int;
  mutable word : int;
  mutable write : bool;
  mutable wdata : int;
  mutable low : int;
  mutable responses : int option array;
  mutable request : (int * Brick_bridge.request) option;
}

let create () =
  {
    phase = Idle;
    bridge = 0;
    word = 0;
    write = false;
    wdata = 0;
    low = 0;
    responses = Array.make Brick_bridge.clients None;
    request = None;
  }

(* Starts a cycle with the response that each bridge gives client 0, and drops last cycle's
   request. *)
let begin_cycle p responses =
  p.responses <- responses;
  p.request <- None

let request p = p.request

(* A granted request moves the access on to its response. *)
let grant p granted =
  if granted then
    match p.phase with
    | Idle -> p.phase <- Wait_low
    | Issue_high -> p.phase <- Wait_high
    | Wait_low | Wait_high -> ()

(* Returns the request for one half of the current access: 0 for the low half, 1 for the high. *)
let half p half_index : int * Brick_bridge.request =
  let wdata = if half_index = 0 then p.wdata land 0xFFFF else p.wdata lsr 16 in
  (p.bridge, { Brick_bridge.write = p.write; addr = p.word + half_index; wdata })

(* Returns the word that the access completes with, or [None] while it is pending. The pending
   access is retried on every cycle, so its request stays on the bus until it is granted. *)
let access p ~write ~addr ~wdata =
  match p.phase with
  | Idle ->
      p.bridge <- addr lsr 5;
      p.word <- (addr land 31) lsl 1;
      p.write <- write;
      p.wdata <- wdata;
      p.request <- Some (half p 0);
      None
  | Wait_low -> (
      match p.responses.(p.bridge) with
      | Some low ->
          p.low <- low;
          p.phase <- Issue_high;
          p.request <- Some (half p 1);
          None
      | None -> None)
  | Issue_high ->
      p.request <- Some (half p 1);
      None
  | Wait_high -> (
      match p.responses.(p.bridge) with
      | Some high ->
          p.phase <- Idle;
          Some ((high lsl 16) lor p.low)
      | None -> None)
