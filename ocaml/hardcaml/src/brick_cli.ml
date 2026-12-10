(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs a program on one brick and prints its trace, or its events with --events. It mirrors
   protocol_emulator --brick in crates/protocol_emulator/src/main.rs: the same arguments, messages,
   trace format and exit status. The brick's CPU is 32 bits wide, so --slices must be 8 or omitted.
   The command line is kept here, rather than in [Cli], so the brick needs no change to the
   software model. *)

(* Holds the usage line, which the Rust command line prints too. *)
let usage =
  "usage: protocol_emulator [--slices N] [--events] [--brick] <program.hex> <cycles> [pins-in hex]"

(* Holds the slice count of the brick's CPU, the only count that --brick accepts. *)
let brick_slices = 8

(* Holds the largest slice count, which is the brick's. *)
let max_slices = 8

let ( let* ) = Result.bind

(* Holds the options and the positional arguments of the command line, which keep their order. *)
type options = { slices : string option; events : bool; positional : string list }

(* Holds why a number text is refused. The texts are those of Rust's integer parser, which the Rust
   command line prints, so both command lines fail with the same message. *)
type refusal = Empty | Invalid_digit | Too_large

let refusal_text = function
  | Empty -> "cannot parse integer from empty string"
  | Invalid_digit -> "invalid digit found in string"
  | Too_large -> "number too large to fit in target type"

(* Returns the value of [c] as a digit. A character that is not a letter or a digit gets 36, which
   no radix up to 36 accepts. *)
let digit_value c =
  match c with
  | '0' .. '9' -> Char.code c - Char.code '0'
  | 'a' .. 'z' -> Char.code c - Char.code 'a' + 10
  | 'A' .. 'Z' -> Char.code c - Char.code 'A' + 10
  | _ -> 36

(* Parses [text] as an unsigned number in [radix], which must not exceed [limit]. As Rust's parser
   does, a single leading + is accepted, and the first character that is not a digit, or the digit
   that makes the value too large, decides the refusal. *)
let parse_radix ~radix ~limit text =
  let digits =
    if String.starts_with ~prefix:"+" text then String.sub text 1 (String.length text - 1) else text
  in
  let rec go acc i =
    if i = String.length digits then Ok acc
    else
      let d = digit_value digits.[i] in
      if d >= radix then Error Invalid_digit
      else if acc > (limit - d) / radix then Error Too_large
      else go ((acc * radix) + d) (i + 1)
  in
  if text = "" then Error Empty else if digits = "" then Error Invalid_digit else go 0 0

(* Drops a leading 0x, which the words of a listing and the pins-in value accept. *)
let strip_0x text =
  if String.starts_with ~prefix:"0x" text then String.sub text 2 (String.length text - 2) else text

(* Splits the command line into its options and positional arguments. --slices takes its value in
   the next argument or after an equals sign, and the last one given wins. *)
let rec scan options = function
  | [] -> Ok options
  | [ "--slices" ] -> Error ("--slices needs a value\n" ^ usage)
  | "--slices" :: value :: rest -> scan { options with slices = Some value } rest
  | "--events" :: rest -> scan { options with events = true } rest
  | "--brick" :: rest -> scan options rest
  | arg :: rest when String.starts_with ~prefix:"--slices=" arg ->
      let value = String.sub arg 9 (String.length arg - 9) in
      scan { options with slices = Some value } rest
  | arg :: rest -> scan { options with positional = options.positional @ [ arg ] } rest

(* Checks the --slices value: it must be a slice count, and the brick accepts only 8. Rust reports
   every bad count with the same message, so the refusal itself is not shown. *)
let check_slices = function
  | None -> Ok ()
  | Some text -> (
      match parse_radix ~radix:10 ~limit:max_int text with
      | Ok count when count >= 1 && count <= max_slices ->
          if count = brick_slices then Ok ()
          else Error ("--brick is the 32-bit brick, so --slices must be 8 or omitted\n" ^ usage)
      | Ok _ | Error _ ->
          Error (Printf.sprintf "bad slice count %S, expected 1 to %d" text max_slices))

(* Splits the positional arguments into the program, the cycle count and the optional pins. *)
let positional_args = function
  | [ program; cycles ] -> Ok (program, cycles, None)
  | [ program; cycles; pins ] -> Ok (program, cycles, Some pins)
  | _ -> Error usage

(* Parses one line of the listing. A # starts a comment, and a line with no code is skipped. *)
let parse_line path index line =
  let code =
    match String.index_opt line '#' with
    | Some i -> String.sub line 0 i
    | None -> line
  in
  let code = String.trim code in
  if code = "" then Ok None
  else
    match parse_radix ~radix:16 ~limit:0xFFFF (strip_0x code) with
    | Ok word -> Ok (Some word)
    | Error refusal ->
        Error
          (Printf.sprintf "%s:%d: bad word %S: %s" path (index + 1) code (refusal_text refusal))

(* Reads the listing at [path], one hex word per line. The first bad line is the error. *)
let load_hex path =
  match In_channel.with_open_bin path In_channel.input_all with
  | exception Sys_error message -> Error ("cannot read " ^ message)
  | text ->
      let rec collect index acc = function
        | [] -> Ok (Array.of_list (List.rev acc))
        | line :: rest -> (
            match parse_line path index line with
            | Error message -> Error message
            | Ok None -> collect (index + 1) acc rest
            | Ok (Some word) -> collect (index + 1) (word :: acc) rest)
      in
      collect 0 [] (String.split_on_char '\n' text)

(* Reads the cycle count, which must be decimal. *)
let parse_cycles text =
  match parse_radix ~radix:10 ~limit:max_int text with
  | Ok count -> Ok count
  | Error refusal -> Error (Printf.sprintf "bad cycle count %S: %s" text (refusal_text refusal))

(* Reads the pins-in value, which is an 8-bit hex value, or zero when the argument is absent. *)
let parse_pins = function
  | None -> Ok 0
  | Some text -> (
      match parse_radix ~radix:16 ~limit:0xFF (strip_0x text) with
      | Ok pins -> Ok pins
      | Error refusal ->
          Error (Printf.sprintf "bad pins-in value %S: %s" text (refusal_text refusal)))

(* Prints the events of the clock that just ran, in the order the clock performs them: the pin
   write, the data-memory access, then the trap that halted the brick, if any. *)
let print_events machine trap =
  Option.iter (Printf.printf "out %02X\n") (Brick_machine.out_event machine);
  Option.iter
    (fun { Brick_machine.store; addr; value } ->
      Printf.printf "%s %02X %08X\n" (if store then "st" else "ld") addr value)
    (Brick_machine.access_event machine);
  Option.iter (fun (pc, word) -> Printf.printf "trap %02X %04X\n" pc word) trap

(* Runs the brick for [cycles] clocks. A trap ends the run with its message. With --events the
   trapping clock still prints its events, but in trace mode it prints no line, as the Rust
   command line does. *)
let run_clocks machine ~events ~cycles =
  let rec loop cycle =
    if cycle > cycles then Ok ()
    else begin
      Brick_machine.step machine;
      let trap = if Brick_machine.halted machine then Some (Brick_machine.trap machine) else None in
      if events then print_events machine trap
      else if trap = None then
        Printf.printf "%d %02X %02X\n" cycle (Brick_machine.pc machine)
          (Brick_machine.pins_out machine);
      match trap with
      | Some (pc, word) -> Error (Protocol_emulator.Isa.trap_message ~pc ~word)
      | None -> loop (cycle + 1)
    end
  in
  loop 1

(* Parses the command line, runs the program and prints its trace. Errors come back as a message,
   checked in the order the Rust command line checks them. *)
let run argv =
  (* The first element of argv is the program name. *)
  let args = List.tl (Array.to_list argv) in
  let* options = scan { slices = None; events = false; positional = [] } args in
  let* () = check_slices options.slices in
  let* program, cycles_text, pins_text = positional_args options.positional in
  let* words = load_hex program in
  let* () =
    if Array.length words > Protocol_emulator.Isa.imem_words then
      Error
        (Printf.sprintf "%s: %d words, instruction memory holds %d" program (Array.length words)
           Protocol_emulator.Isa.imem_words)
    else Ok ()
  in
  let* cycles = parse_cycles cycles_text in
  let* pins = parse_pins pins_text in
  let machine = Brick_machine.create () in
  Brick_machine.load machine words;
  Brick_machine.set_pins_in machine pins;
  run_clocks machine ~events:options.events ~cycles

(* Returns the exit status. The trace is flushed before a diagnostic, so stdout keeps the lines of
   the clocks that ran. *)
let main argv =
  match run argv with
  | Ok () -> 0
  | Error message ->
      flush stdout;
      Printf.eprintf "protocol_emulator: %s\n%!" message;
      1
