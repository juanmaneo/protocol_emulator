(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models one eTPU, as rtl/etpu_dual.sv and rtl/etpu_port.sv do: a 2 x 2 matrix unit and two
   operand ports. A job runs from the port that [sel] picks, and each port steps through it one
   SRAM request at a time. The matrix unit follows crates/etpu/src/lib.rs. *)

let dim = 2

(* Holds the addresses and count of a job, as SRAM word addresses that wrap modulo 64. *)
type job = { base : int; stream_addr : int; stream_count : int; result_addr : int }

let default_job = { base = 0; stream_addr = 2; stream_count = 2; result_addr = 4 }

(* The operation that a port presents to the matrix unit. *)
type op = Nop | Load of int | Stream of int | Read
type output = { valid : bool; data : int }

type matrix = {
  mutable pending : op;
  weights : int array array;
  acc : int array;
  (* Registered products of the stream in flight, one per row, low operand first. The MAC
     completes on the step after the stream, as the RTL's stage-1 registers do. *)
  s1 : int array array;
  mutable s1_valid : bool;
  mutable load_row : int;
  mutable read_row : int;
  mutable out : output;
}

let new_matrix () =
  {
    pending = Nop;
    weights = Array.make_matrix dim dim 0;
    acc = Array.make dim 0;
    s1 = Array.make_matrix dim dim 0;
    s1_valid = false;
    load_row = 0;
    read_row = 0;
    out = { valid = false; data = 0 };
  }

let signed8 byte = if byte >= 128 then byte - 256 else byte

(* Wraps [value] to a 32-bit two's complement word, which is how the accumulators hold it. *)
let wrap32 value = ((value + 0x80000000) land 0xFFFFFFFF) - 0x80000000

(* Applies the operation presented on the last clock, and presents [op] for the next one. The
   output reflects the operation of the clock before, so a READ is visible two clocks later. The
   MAC is two-stage, as in rtl/etpu.sv: a STREAM registers its products on the step it applies and
   adds them into the accumulators on the next step, and a READ that lands on that completing step
   returns the completing value. *)
let matrix_step m op =
  let applied = m.pending in
  m.pending <- op;
  m.out <- { m.out with valid = false };
  let mac_busy = m.s1_valid in
  (* Stage 2 value: the sums the completing step stores into the accumulators. Computed before any
     write so a READ on this step sees the value that the step itself stores. *)
  let mac_value = Array.init dim (fun r -> wrap32 (m.acc.(r) + m.s1.(r).(0) + m.s1.(r).(1))) in
  if mac_busy then m.acc <- mac_value;
  match applied with
  | Nop -> ()
  | Load word ->
      m.weights.(m.load_row) <- [| signed8 (word land 0xFF); signed8 (word lsr 8) |];
      m.load_row <- (m.load_row + 1) mod dim
  | Stream word ->
      (* Stage 1: register the products; the MAC completes on the next step. *)
      let a0 = signed8 (word land 0xFF) and a1 = signed8 (word lsr 8) in
      Array.iteri
        (fun r row ->
          m.s1.(r).(0) <- wrap32 (row.(0) * a0);
          m.s1.(r).(1) <- wrap32 (row.(1) * a1))
        m.weights
  | Read ->
      let value = if mac_busy then mac_value.(m.read_row) else m.acc.(m.read_row) in
      m.out <- { valid = true; data = max 0 value };
      m.read_row <- (m.read_row + 1) mod dim;
      if m.read_row = 0 then Array.fill m.acc 0 dim 0;
  (* The MAC is busy only on the step after the STREAM that registered its products, exactly as the
     RTL clears its stage-1 valid every clock without a STREAM. *)
  m.s1_valid <- (match applied with Stream _ -> true | _ -> false)

type state =
  | Idle
  | Req_base0
  | Wait_base0
  | Req_base1
  | Wait_base1
  | Load0
  | Load1
  | Req_stream
  | Wait_stream
  | Feed
  | Read0
  | Wait_read0
  | Read1
  | Wait_read1
  | Req_write
  | Wait_write

type port = {
  mutable state : state;
  mutable base_addr : int;
  mutable stream_at : int;
  mutable remaining : int;
  mutable result_at : int;
  load : int array;
  mutable stream_word : int;
  result : int array;
  mutable write_index : int;
}

let new_port () =
  {
    state = Idle;
    base_addr = 0;
    stream_at = 0;
    remaining = 0;
    result_at = 0;
    load = Array.make 2 0;
    stream_word = 0;
    result = Array.make 4 0;
    write_index = 0;
  }

let read_request addr = { Brick_bridge.write = false; addr; wdata = 0 }
let port_busy p = p.state <> Idle

let port_request p =
  match p.state with
  | Req_base0 -> Some (read_request p.base_addr)
  | Req_base1 -> Some (read_request ((p.base_addr + 1) land 63))
  | Req_stream -> Some (read_request p.stream_at)
  | Req_write ->
      Some
        {
          Brick_bridge.write = true;
          addr = (p.result_at + p.write_index) land 63;
          wdata = p.result.(p.write_index);
        }
  | Idle | Wait_base0 | Wait_base1 | Load0 | Load1 | Wait_stream | Feed | Read0 | Wait_read0
  | Read1 | Wait_read1 | Wait_write ->
      None

let port_op p =
  match p.state with
  | Load0 -> Load p.load.(0)
  | Load1 -> Load p.load.(1)
  | Feed -> Stream p.stream_word
  | Read0 | Read1 -> Read
  | Idle | Req_base0 | Wait_base0 | Req_base1 | Wait_base1 | Req_stream | Wait_stream | Wait_read0
  | Wait_read1 | Req_write | Wait_write ->
      Nop

(* Advances the port by one clock, and returns true in the clock that finishes the job. A
   [start] is only taken while the port is idle. *)
let port_clock p ~start (job : job) ~granted ~response out =
  let finished = ref false in
  (match p.state with
  | Idle ->
      if start then begin
        p.base_addr <- job.base land 63;
        p.stream_at <- job.stream_addr land 63;
        p.remaining <- job.stream_count land 63;
        p.result_at <- job.result_addr land 63;
        p.state <- Req_base0
      end
  | Req_base0 -> if granted then p.state <- Wait_base0
  | Wait_base0 -> (
      match response with
      | Some word ->
          p.load.(0) <- word;
          p.state <- Req_base1
      | None -> ())
  | Req_base1 -> if granted then p.state <- Wait_base1
  | Wait_base1 -> (
      match response with
      | Some word ->
          p.load.(1) <- word;
          p.state <- Load0
      | None -> ())
  | Load0 -> p.state <- Load1
  | Load1 -> p.state <- (if p.remaining = 0 then Read0 else Req_stream)
  | Req_stream -> if granted then p.state <- Wait_stream
  | Wait_stream -> (
      match response with
      | Some word ->
          p.stream_word <- word;
          p.state <- Feed
      | None -> ())
  | Feed ->
      let last = p.remaining = 1 in
      p.remaining <- p.remaining - 1;
      p.stream_at <- (p.stream_at + 1) land 63;
      p.state <- (if last then Read0 else Req_stream)
  | Read0 -> p.state <- Wait_read0
  | Wait_read0 ->
      if out.valid then begin
        p.result.(0) <- out.data land 0xFFFF;
        p.result.(1) <- out.data lsr 16;
        p.state <- Read1
      end
  | Read1 -> p.state <- Wait_read1
  | Wait_read1 ->
      if out.valid then begin
        p.result.(2) <- out.data land 0xFFFF;
        p.result.(3) <- out.data lsr 16;
        p.write_index <- 0;
        p.state <- Req_write
      end
  | Req_write -> if granted then p.state <- Wait_write
  | Wait_write -> (
      match response with
      | Some _ ->
          if p.write_index = 3 then begin
            p.state <- Idle;
            finished := true
          end
          else begin
            p.write_index <- p.write_index + 1;
            p.state <- Req_write
          end
      | None -> ()));
  !finished

type etpu = {
  matrix : matrix;
  mutable start_q : bool;
  ports : port array;
  mutable finished : bool;
}

let new_etpu () =
  { matrix = new_matrix (); start_q = false; ports = [| new_port (); new_port () |]; finished = false }

let etpu_busy e = port_busy e.ports.(0) || port_busy e.ports.(1)
let etpu_port_request e port = port_request e.ports.(port)

(* The RTL ORs the two ports' codes, and only one port is busy at a time. *)
let combine a b = if a = Nop then b else a

(* Advances the eTPU by one clock. A rising [start] while both ports are idle starts a job on the
   port that [sel] picks. *)
let etpu_clock e ~start ~sel (job : job) ~(granted : bool array) ~(responses : int option array) =
  let accept = start && (not e.start_q) && not (etpu_busy e) in
  let op = combine (port_op e.ports.(0)) (port_op e.ports.(1)) in
  let out = e.matrix.out in
  let picked = if sel then 1 else 0 in
  let finished = ref false in
  Array.iteri
    (fun index port ->
      let start_port = accept && index = picked in
      if
        port_clock port ~start:start_port job ~granted:granted.(index)
          ~response:responses.(index) out
      then finished := true)
    e.ports;
  matrix_step e.matrix op;
  e.finished <- !finished;
  e.start_q <- start
