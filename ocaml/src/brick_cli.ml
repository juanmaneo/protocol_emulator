(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs a program on one whole brick and prints its trace, as [trace_brick] in
   crates/protocol_emulator/src/main.rs does: one line per cycle, or with [events] the events of
   each cycle. It reuses the argument helpers of [Cli]. *)

let usage = "usage: protocol_emulator --brick [--events] <program.hex> <cycles> [pins-in hex]"
let ( let* ) = Result.bind

(* Prints the events of the cycle that just ran, in the order the cycle performs them: the pin
   write, the memory access, then the trap that halted the machine. *)
let write_events brick stepped =
  let cpu = Brick.cpu brick in
  let pin = Option.map (Printf.sprintf "out %02X") (Brick_cpu.last_out cpu) in
  let access =
    Option.map
      (function
        | Brick_cpu.Load { addr; value } -> Printf.sprintf "ld %02X %08X" addr value
        | Brick_cpu.Store { addr; value } -> Printf.sprintf "st %02X %08X" addr value)
      (Brick_cpu.last_access cpu)
  in
  let halt =
    match stepped with
    | Ok () -> None
    | Error { Cpu.trap_pc; trap_word } -> Some (Printf.sprintf "trap %02X %04X" trap_pc trap_word)
  in
  List.iter (Printf.printf "%s\n") (List.filter_map Fun.id [ pin; access; halt ])

(* Runs [cycles] clocks. A trap stops the loop after the trap's events, so the trace ends on the
   last cycle that completed. *)
let trace ~events brick cycles =
  let rec loop cycle =
    if cycle > cycles then Ok ()
    else
      let stepped = Brick.step brick in
      if events then write_events brick stepped
      else if Result.is_ok stepped then
        Printf.printf "%d %02X %02X\n" (Brick.cycles brick) (Brick.pc brick)
          (Brick.pins_out brick);
      match stepped with
      | Error trap -> Error (Cpu.string_of_trap trap)
      | Ok () -> loop (cycle + 1)
  in
  loop 1

let run ~events argv =
  let* () = if Array.length argv = 3 || Array.length argv = 4 then Ok () else Error usage in
  let* words = Cli.load_hex argv.(1) in
  let* cycles = Cli.parse_cycles argv.(2) in
  let* pins_in = if Array.length argv = 4 then Cli.parse_pins argv.(3) else Ok 0 in
  let brick = Brick.create () in
  Brick.load brick words;
  Brick.set_pins_in brick pins_in;
  trace ~events brick cycles

(* Returns the status, and prints the first error as [Cli.main] does. *)
let main ~events argv =
  match run ~events argv with
  | Ok () -> 0
  | Error message ->
      flush stdout;
      Printf.eprintf "protocol_emulator: %s\n%!" message;
      1
