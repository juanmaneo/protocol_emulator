(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Tests the brick model with the values that docs/brick_model.md states: loads and stores through
   the four bridges, one eTPU job, and one eFPGA configuration. The command-line test runs the
   built executable with --brick, so bin/main.ml's brick path is covered too. *)

open Protocol_emulator
open Testkit

let cli = Sys.getenv "PROTOCOL_EMULATOR_CLI"

(* Encodes a load, or a store when [store] is set, of data word [addr] into [reg]: sub-opcode 7,
   with bit 11 selecting the store. *)
let mem_word ~store reg addr = 0xF000 lor (if store then 0x0800 else 0) lor (reg lsl 8) lor addr
let ldi reg imm = 0xC000 lor (reg lsl 9) lor imm

(* Runs [brick] for [cycles] clocks, and returns the completed accesses with their clocks. *)
let run_collecting_accesses brick cycles =
  let accesses = ref [] in
  for cycle = 1 to cycles do
    check "no trap" (Result.is_ok (Brick.step brick));
    Option.iter
      (fun access -> accesses := (cycle, access) :: !accesses)
      (Brick_cpu.last_access (Brick.cpu brick))
  done;
  List.rev !accesses

(* A 32-bit word moves through all four bridges. CPU words 0, 35, 70 and 127 are on bridges 0 to
   3, and an access to each takes its low half, then its high half. *)
let bridge_round_trip () =
  let brick = Brick.create () in
  Brick.set_word brick 35 0xABCD1234;
  Brick.load brick
    [|
      mem_word ~store:false 2 35;
      mem_word ~store:true 2 0;
      mem_word ~store:true 2 70;
      mem_word ~store:true 2 127;
      mem_word ~store:false 3 127;
      ldi 4 0x77;
      mem_word ~store:true 4 35;
    |];
  let accesses = run_collecting_accesses brick 60 in
  let cpu = Brick.cpu brick in
  check_int "loaded r2" ~expected:0xABCD1234 (Brick_cpu.reg cpu 2);
  check_int "loaded r3 from bridge 3" ~expected:0xABCD1234 (Brick_cpu.reg cpu 3);
  check_int "word on bridge 0" ~expected:0xABCD1234 (Brick.word brick 0);
  check_int "word on bridge 2" ~expected:0xABCD1234 (Brick.word brick 70);
  check_int "word on bridge 3" ~expected:0xABCD1234 (Brick.word brick 127);
  (* CPU word 70 is bridge 2, SRAM words 12 and 13, and CPU word 127 is bridge 3, SRAM words 62
     and 63. *)
  check_int "bridge 2 low SRAM word" ~expected:0x1234 (Brick.sram brick 2 12);
  check_int "bridge 2 high SRAM word" ~expected:0xABCD (Brick.sram brick 2 13);
  check_int "bridge 3 high SRAM word" ~expected:0xABCD (Brick.sram brick 3 63);
  check_int "last store" ~expected:0x77 (Brick.word brick 35);
  let stores =
    List.filter_map
      (fun (cycle, access) ->
        match access with
        | Brick_cpu.Store { addr; _ } -> Some (cycle, addr)
        | Brick_cpu.Load _ -> None)
      accesses
  in
  match stores with
  | [ (c0, 0); (c1, 70); (c2, 127); (_, 35) ] ->
      (* Two accesses in a row complete 5 clocks apart, uncontended. *)
      check_int "stores 5 clocks apart" ~expected:5 (c1 - c0);
      check_int "stores 5 clocks apart" ~expected:5 (c2 - c1)
  | _ -> check "stores in program order" false

(* The job of an eTPU, with the default job shape of spec section 5.3 and operands chosen for this
   test. Port a runs it on bridge 0, where the weight rows
   are at words 0 and 1 and the stream at words 2 and 3. Each row holds two INT8 values, low byte
   first, so the rows are [3, -2] and [1, 4], and the stream words are [5, -1] and [-3, 2]. The
   results are R0 = 3*5 + (-2)*(-1) + 3*(-3) + (-2)*2 = 4 and R1 = 1*5 + 4*(-1) + 1*(-3) + 4*2 = 6. *)
let etpu_job () =
  let brick = Brick.create () in
  List.iteri (fun index word -> Brick.set_sram brick 0 index word) [ 0xFE03; 0x0401; 0xFF05; 0x02FD ];
  (* Bit 0 of the ext_out of bridge 0 starts eTPU 0. The fabric routes ext_in[0] to it. *)
  let config = Brick_efpga.new_config () in
  Brick_efpga.config_route_ext config 0 1;
  check "load_config" (Brick.load_config brick 0 config = Ok ());
  (* A start held high runs one job. Bit 1 stays low, so the job runs on port a. *)
  Brick.set_ext_in brick 0 1;
  let busy = ref 0 and done_pulses = ref 0 in
  for _ = 1 to 60 do
    check "no trap" (Result.is_ok (Brick.step brick));
    if Brick.etpu_busy brick 0 then incr busy;
    if Brick.etpu_done brick 0 then incr done_pulses
  done;
  (* Uncontended, the busy time is 26 + 4 N clocks, here N = 2. *)
  check_int "busy clocks" ~expected:34 !busy;
  check_int "done pulses" ~expected:1 !done_pulses;
  check_int "R0 low" ~expected:4 (Brick.sram brick 0 4);
  check_int "R0 high" ~expected:0 (Brick.sram brick 0 5);
  check_int "R1 low" ~expected:6 (Brick.sram brick 0 6);
  check_int "R1 high" ~expected:0 (Brick.sram brick 0 7);
  check_int "CPU word 2 is R0" ~expected:4 (Brick.word brick 2);
  check_int "CPU word 3 is R1" ~expected:6 (Brick.word brick 3)

(* A fabric starts with an all-zero configuration. The configuration loaded here puts LUT 0, the
   NOT of ext_in[0], behind its output register on ext_out[0], and wires ext_in[0] to ext_out[1]. *)
let fabric_configuration () =
  let brick = Brick.create () in
  Brick.set_ext_in brick 1 0xFF;
  check_int "unconfigured fabric drives zero" ~expected:0 (Brick.ext_out brick 1);
  let config = Brick_efpga.new_config () in
  Brick_efpga.config_lut config 0 ~truth:0b01 ~inputs:[| 1; 0; 0; 0 |] ~registered:true;
  Brick_efpga.config_route_ext config 0 9;
  Brick_efpga.config_route_ext config 1 1;
  let before = Brick.cycles brick in
  check "load_config" (Brick.load_config brick 1 config = Ok ());
  check_int "load_config clocks" ~expected:177 (Brick.cycles brick - before);
  Brick.set_ext_in brick 1 0;
  check "step" (Result.is_ok (Brick.step brick));
  check_int "register takes NOT of ext_in[0] at the edge" ~expected:0b01 (Brick.ext_out brick 1);
  Brick.set_ext_in brick 1 0b01;
  check_int "wire follows ext_in, register holds" ~expected:0b11 (Brick.ext_out brick 1);
  check "step" (Result.is_ok (Brick.step brick));
  check_int "register takes NOT of the new ext_in[0]" ~expected:0b10 (Brick.ext_out brick 1)

(* LDI r1, 0x5A, then OUT r1. The OUT drives the pins in MEM, on the fifth clock. *)
let cli_brick () =
  with_temp_file ".hex" "C25A\n9200\n" (fun path ->
      expect_cli cli "brick trace" ~status:0 ~stderr:""
        ~stdout:(trace [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 05 5A"; "6 06 5A" ])
        [ "--brick"; path; "6" ];
      expect_cli cli "brick events" ~status:0 ~stderr:"" ~stdout:(trace [ "out 5A" ])
        [ "--brick"; "--events"; path; "6" ];
      expect_cli cli "events need brick" ~status:1 ~stdout:""
        ~stderr:"protocol_emulator: --events needs --brick\n" [ "--events"; path; "6" ])

let tests =
  [
    ("loads and stores through the four bridges", bridge_round_trip);
    ("eTPU job from the default operands", etpu_job);
    ("eFPGA configuration drives ext_out", fabric_configuration);
    ("CLI brick trace and events", cli_brick);
  ]

let () = run tests
