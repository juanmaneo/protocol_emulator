(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models the command line shared by the OCaml emulators. It mirrors src/main.rs: the same
   arguments, trace format and exit status. An executable differs only in the [machine] it passes
   to [main]. *)

(* Sets the slice count the command line runs with. It matches the default of docs/isa.md section
   1, so a plain run uses the specified 8-bit datapath. *)
let slices = 2

(* The record lets each executable pick its model without the command line knowing which one it
   is. *)
type machine = {
  load : int array -> unit;
  set_pins_in : int -> unit;
  step : unit -> (unit, string) result;
  pc : unit -> int;
  pins_out : unit -> int;
}

(* Each field closes over the same Cpu.t, so the command line drives the model through the
   interface the netlist also uses. *)
let software ~slices () =
  let cpu = Cpu.create slices in
  {
    load = Cpu.load cpu;
    set_pins_in = Cpu.set_pins_in cpu;
    step = (fun () -> Result.map_error Cpu.string_of_trap (Cpu.step cpu));
    pc = (fun () -> Cpu.pc cpu);
    pins_out = (fun () -> Cpu.pins_out cpu);
  }

(* The message printed for a wrong argument count. The tests compare it byte for byte. *)
let usage = "usage: protocol_emulator <program.hex> <cycles> [pins-in hex]"

(* Binds results in sequence and stops at the first Error, so each step of the command line can
   fail without a nested match. *)
let ( let* ) = Result.bind

(* Checks whether [c] is a hex digit, so parse_hex rejects any other character. *)
let is_hex_digit = function '0' .. '9' | 'a' .. 'f' | 'A' .. 'F' -> true | _ -> false

(* Checks whether [c] is a decimal digit, so parse_cycles rejects any other character. *)
let is_digit = function '0' .. '9' -> true | _ -> false

(* Parses a hex value with an optional 0x prefix, no larger than [max]. It returns None rather than
   an error, so each caller can give its own message. *)
let parse_hex ~max text =
  let digits =
    if String.starts_with ~prefix:"0x" text then String.sub text 2 (String.length text - 2)
    else text
  in
  if digits <> "" && String.for_all is_hex_digit digits then
    match int_of_string_opt ("0x" ^ digits) with
    | Some value when value <= max -> Some value
    | Some _ | None -> None
  else None

(* Parses the cycle count. int_of_string_opt also accepts signs and underscores, so the digit check
   is needed to keep -1 and 1_0 out. *)
let parse_cycles text =
  match int_of_string_opt text with
  | Some count when String.for_all is_digit text -> Ok count
  | Some _ | None -> Error (Printf.sprintf "bad cycle count %S" text)

(* Pins are 8 bits wide (docs/isa.md section 1), so anything above 0xFF is rejected here. *)
let parse_pins text =
  match parse_hex ~max:0xFF text with
  | Some pins -> Ok pins
  | None -> Error (Printf.sprintf "bad pins-in value %S" text)

(* Reads one hex word per line. A # starts a comment and an optional 0x prefix is accepted, so the
   annotated examples in examples/ load as they are. *)
let load_hex path =
  let* text =
    try Ok (In_channel.with_open_bin path In_channel.input_all)
    with Sys_error message -> Error ("cannot read " ^ message)
  in
  (* The comment is cut first, so a # never reaches the hex parser and a comment-only line is
     blank. *)
  let parse_line index line =
    let code =
      match String.index_opt line '#' with
      | Some i -> String.sub line 0 i
      | None -> line
    in
    let code = String.trim code in
    if code = "" then Ok None
    else
      match parse_hex ~max:0xFFFF code with
      | Some word -> Ok (Some word)
      | None -> Error (Printf.sprintf "%s:%d: bad word %S" path (index + 1) code)
  in
  (* Folding left to right keeps the first bad line as the error, so the message names it. *)
  let* words =
    String.split_on_char '\n' text
    |> List.mapi parse_line
    |> List.fold_left
         (fun acc parsed ->
           let* acc = acc in
           let* parsed = parsed in
           Ok (match parsed with Some word -> word :: acc | None -> acc))
         (Ok [])
  in
  let words = Array.of_list (List.rev words) in
  if Array.length words > Isa.imem_words then
    Error
      (Printf.sprintf "%s: %d words, instruction memory holds %d" path
         (Array.length words) Isa.imem_words)
  else Ok words

(* Load and store words (sub-opcode 7, docs/isa.md section 3.3) need a data memory, which these
   models do not have. The program is refused before its first cycle, so no partial trace is
   printed. *)
let refuse_memory_words path words =
  match Array.find_index (fun word -> word land 0xF000 = 0xF000) words with
  | Some pc ->
      Error
        (Printf.sprintf
           "%s: load or store 0x%04X at pc 0x%02X is not modelled here, use the Rust emulator"
           path words.(pc) pc)
  | None -> Ok ()

(* Runs the command line and returns its first error as a message, so [main] can print it and set
   the exit status. The trace line for each cycle is printed as the cycle completes, so a trap
   leaves the trace before it on stdout. *)
let run make argv =
  let* () = if Array.length argv = 3 || Array.length argv = 4 then Ok () else Error usage in
  let* words = load_hex argv.(1) in
  let* cycles = parse_cycles argv.(2) in
  let* pins_in = if Array.length argv = 4 then parse_pins argv.(3) else Ok 0 in
  let* () = refuse_memory_words argv.(1) words in
  let machine = make () in
  machine.load words;
  machine.set_pins_in pins_in;
  (* A trap stops the loop before its trace line, so the trace ends on the last cycle that
     completed. *)
  let rec loop cycle =
    if cycle > cycles then Ok ()
    else
      let* () = machine.step () in
      Printf.printf "%d %02X %02X\n" cycle (machine.pc ()) (machine.pins_out ());
      loop (cycle + 1)
  in
  loop 1

(* Returns the status instead of calling exit, so the binaries decide when the process ends. *)
let main make argv =
  match run make argv with
  | Ok () -> 0
  | Error message ->
      (* The trace before a trap must reach stdout before the diagnostic on stderr. *)
      flush stdout;
      Printf.eprintf "protocol_emulator: %s\n%!" message;
      1
