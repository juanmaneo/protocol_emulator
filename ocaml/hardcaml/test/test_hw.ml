(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Tests the Hardcaml netlist against the OCaml software model. Random programs with random pins
   run on both in lockstep, and every cycle must agree on the step result, the pc and pins_out.
   The command-line tests run the built executable. The program exits with status 1 if any check
   fails. *)

open Protocol_emulator
open Isa
open Testkit

(* Draws one random instruction. ALU words are the most common kind because they exercise the
   datapath most, and long delays are rare so that programs keep moving. *)
let random_instr st =
  let reg () = Random.State.int st num_regs in
  let pin () = Random.State.int st 8 in
  let pick table = table.(Random.State.int st (Array.length table)) in
  match Random.State.int st 11 with
  | 0 | 1 | 2 | 3 ->
      Alu { op = pick alu_ops; src = pick srcs; dst = pick dsts; a = reg (); b = reg () }
  | 4 -> Jmp { cond = pick conds; pin = pin (); addr = Random.State.int st imem_words }
  | 5 -> Out { reg = reg () }
  | 6 -> In { reg = reg () }
  | 7 -> Wait { high = Random.State.bool st; pin = pin () }
  | 8 -> Ldi { reg = reg (); imm = Random.State.int st 256 }
  | 9 ->
      let cycles =
        if Random.State.int st 8 = 0 then Random.State.int st 4096 else Random.State.int st 4
      in
      Dly { cycles }
  | _ -> Nop

(* Returns an encoded instruction, or rarely a raw 16-bit value that may be illegal, so the trap
   path is compared as well. *)
let random_word st =
  if Random.State.int st 128 = 0 then Random.State.int st 0x10000 else encode (random_instr st)

(* Builds a random program of 1 to 64 words. The load pads the rest of memory with NOP, so the PC
   can run past the end of a short program without trapping. *)
let random_program st = Array.init (1 + Random.State.int st imem_words) (fun _ -> random_word st)

(* Turns a step result into text, so a trap in either model shows up as a string mismatch. *)
let show = function Ok () -> "ok" | Error message -> "error: " ^ message

(* Runs one random program on the netlist and the software model in lockstep, until [cycles]
   pass or a trap stops both. The seed fixes the program and the pins, so a failure can be
   reproduced. *)
let same_as_software ~slices ~seed ~cycles () =
  let st = Random.State.make [| seed; slices |] in
  let program = random_program st in
  let reference = Cli.software ~slices () in
  let hardware = Pe_hardcaml.Machine.create ~slices () in
  reference.Cli.load program;
  hardware.Cli.load program;
  (* Names the slice count, seed and cycle in a failure message, so a failing run can be
     replayed. *)
  let where cycle what = Printf.sprintf "slices %d seed %d cycle %d %s" slices seed cycle what in
  (* A mismatch carries into every later cycle, so the loop stops at the first divergence and the
     report names the cause. *)
  let rec go cycle =
    if cycle <= cycles then begin
      let before = !failures in
      let pins = Random.State.int st 256 in
      reference.Cli.set_pins_in pins;
      hardware.Cli.set_pins_in pins;
      let expected = reference.Cli.step () in
      let actual = hardware.Cli.step () in
      check_string (where cycle "step") ~expected:(show expected) (show actual);
      match (expected, actual) with
      | Ok (), Ok () ->
          check_int (where cycle "pc") ~expected:(reference.Cli.pc ()) (hardware.Cli.pc ());
          check_int (where cycle "pins_out") ~expected:(reference.Cli.pins_out ())
            (hardware.Cli.pins_out ());
          if !failures = before then go (cycle + 1)
      | Error _, _ | Ok (), Error _ -> ()
    end
  in
  go 1

(* Runs 40 seeded programs at each slice count from 1 to 4, which covers every datapath width that
   the software model supports. *)
let differential () =
  for slices = 1 to 4 do
    for seed = 1 to 40 do
      same_as_software ~slices ~seed ~cycles:300 ()
    done
  done

(* dune builds the executable and passes its path in HARDCAML_EMULATOR_CLI. The tests run it as a
   subprocess, so the exit status and the output are checked as a user sees them. *)
let cli = Sys.getenv "HARDCAML_EMULATOR_CLI"

(* Partially applied to [cli], so each case names only its arguments and its expected output. *)
let expect_cli = Testkit.expect_cli cli

let cli_trap () =
  with_temp_file ".hex" "C605\n9600\nE000\nE000\n8E00\n" (fun path ->
      expect_cli "trap" ~status:1
        ~stdout:(trace [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 05 05"; "6 06 05" ])
        ~stderr:"protocol_emulator: illegal instruction 0x8E00 at pc 0x04\n"
        [ path; "10" ]);
  with_temp_file ".hex" "C605\nF105\n" (fun path ->
      expect_cli "load refused" ~status:1 ~stdout:""
        ~stderr:
          (Printf.sprintf
             "protocol_emulator: %s: load or store 0xF105 at pc 0x01 is not modelled \
              here, use the Rust emulator\n"
             path)
        [ path; "10" ])

let cli_toggle () =
  with_temp_file ".hex" "C201\n9200\nD003\nC200\n9200\nD003\n8000\n" (fun path ->
      expect_cli "toggle" ~status:0
        ~stdout:
          (trace
             [
               "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 04 01"; "6 04 01";
               "7 04 01"; "8 05 01"; "9 06 01"; "10 07 01";
             ])
        ~stderr:"" [ path; "10" ])

let () =
  run
    ([
       ("random programs match the software model", differential);
       ("CLI trap", cli_trap);
       ("CLI toggle", cli_toggle);
     ]
    @ Test_brick.tests)
