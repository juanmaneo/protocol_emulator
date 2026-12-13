(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Tests the proposed brick model: one CPU, one shared SRAM, one eTPU and one eFPGA. *)

open Protocol_emulator
open Testkit

let cli = Sys.getenv "PROTOCOL_EMULATOR_CLI"

(* Encodes a load, or a store when [store] is set, of data word [addr] into [reg]. *)
let mem_word ~store reg addr = 0xF000 lor (if store then 0x0800 else 0) lor (reg lsl 8) lor addr
let ldi reg imm = 0xC000 lor (reg lsl 9) lor imm

let run_collecting_accesses brick cycles =
  let accesses = ref [] in
  for cycle = 1 to cycles do
    check "no trap" (Result.is_ok (Brick.step brick));
    Option.iter
      (fun access -> accesses := (cycle, access) :: !accesses)
      (Brick_cpu.last_access (Brick.cpu brick))
  done;
  List.rev !accesses

(* One 64 x 16 SRAM exposes 32 CPU words. Invalid CPU addresses neither wrap nor alias. *)
let single_sram_map () =
  let brick = Brick.create () in
  Brick.set_word brick 31 0xABCD1234;
  Brick.set_word brick 32 0xDEADBEEF;
  Brick.load brick
    [|
      mem_word ~store:false 2 31;
      mem_word ~store:false 3 32;
      ldi 4 0x77;
      mem_word ~store:true 4 30;
      mem_word ~store:true 4 69;
    |];
  let accesses = run_collecting_accesses brick 60 in
  let cpu = Brick.cpu brick in
  check_int "last valid word" ~expected:0xABCD1234 (Brick.word brick 31);
  check_int "invalid word reads zero" ~expected:0 (Brick.word brick 32);
  check_int "invalid word does not alias word zero" ~expected:0 (Brick.word brick 0);
  check_int "valid store" ~expected:0x77 (Brick.word brick 30);
  check_int "invalid store preserves SRAM word 63" ~expected:0xABCD (Brick.sram brick 63);
  check_int "loaded valid word" ~expected:0xABCD1234 (Brick_cpu.reg cpu 2);
  check_int "loaded invalid word" ~expected:0 (Brick_cpu.reg cpu 3);
  let stores =
    List.filter_map
      (fun (cycle, access) ->
        match access with
        | Brick_cpu.Store { addr; _ } -> Some (cycle, addr)
        | Brick_cpu.Load _ -> None)
      accesses
  in
  check "stores retain program order and report both addresses"
    (List.map snd stores = [ 30; 69 ])

(* The default eTPU job consumes SRAM words 0..3 and writes its two results to words 4..7. *)
let etpu_job () =
  let brick = Brick.create () in
  List.iteri (fun index word -> Brick.set_sram brick index word) [ 0xFE03; 0x0401; 0xFF05; 0x02FD ];
  let config = Brick_efpga.new_config () in
  Brick_efpga.config_route_ext config 0 1;
  check "load_config" (Brick.load_config brick config = Ok ());
  Brick.set_ext_in brick 1;
  let busy = ref 0 and done_pulses = ref 0 in
  for _ = 1 to 60 do
    check "no trap" (Result.is_ok (Brick.step brick));
    if Brick.etpu_busy brick then incr busy;
    if Brick.etpu_done brick then incr done_pulses
  done;
  check_int "busy clocks" ~expected:34 !busy;
  check_int "done pulses" ~expected:1 !done_pulses;
  check_int "R0 low" ~expected:4 (Brick.sram brick 4);
  check_int "R0 high" ~expected:0 (Brick.sram brick 5);
  check_int "R1 low" ~expected:6 (Brick.sram brick 6);
  check_int "R1 high" ~expected:0 (Brick.sram brick 7);
  check_int "CPU word 2 is R0" ~expected:4 (Brick.word brick 2);
  check_int "CPU word 3 is R1" ~expected:6 (Brick.word brick 3)

(* The CPU reads the eTPU's final writeback through the same shared SRAM after the job completes. *)
let cpu_observes_etpu_writeback () =
  let brick = Brick.create () in
  Brick.load brick [| mem_word ~store:false 1 2; 0x8000 |];
  List.iteri (fun index word -> Brick.set_sram brick index word)
    [ 0xFE03; 0x0401; 0xFF05; 0x02FD ];
  let config = Brick_efpga.new_config () in
  Brick_efpga.config_route_ext config 0 1;
  check "load_config" (Brick.load_config brick config = Ok ());
  Brick.set_ext_in brick 1;
  let rec wait_for_done remaining =
    if remaining = 0 then false
    else if Result.is_error (Brick.step brick) then false
    else Brick.etpu_done brick || wait_for_done (remaining - 1)
  in
  check "eTPU completes" (wait_for_done 128);
  for _ = 1 to 32 do
    check "no trap" (Result.is_ok (Brick.step brick))
  done;
  check_int "CPU sees eTPU result through shared SRAM" ~expected:4
    (Brick_cpu.reg (Brick.cpu brick) 1)

(* The fabric's registered LUT and direct external route remain cycle-accurate. *)
let fabric_configuration () =
  let brick = Brick.create () in
  Brick.set_ext_in brick 0xFF;
  check_int "unconfigured fabric drives zero" ~expected:0 (Brick.ext_out brick);
  let config = Brick_efpga.new_config () in
  Brick_efpga.config_lut config 0 ~truth:0b01 ~inputs:[| 1; 0; 0; 0 |] ~registered:true;
  Brick_efpga.config_route_ext config 0 9;
  Brick_efpga.config_route_ext config 1 1;
  let before = Brick.cycles brick in
  check "load_config" (Brick.load_config brick config = Ok ());
  check_int "load_config clocks" ~expected:177 (Brick.cycles brick - before);
  Brick.set_ext_in brick 0;
  check "step" (Result.is_ok (Brick.step brick));
  check_int "register takes NOT of ext_in[0] at edge" ~expected:0b01 (Brick.ext_out brick);
  Brick.set_ext_in brick 0b01;
  check_int "wire follows ext_in, register holds" ~expected:0b11 (Brick.ext_out brick);
  check "step" (Result.is_ok (Brick.step brick));
  check_int "register takes NOT of new ext_in[0]" ~expected:0b10 (Brick.ext_out brick)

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
    ("one SRAM maps 32 CPU words without aliasing", single_sram_map);
    ("single-client eTPU job", etpu_job);
    ("CPU observes eTPU writeback through shared SRAM", cpu_observes_etpu_writeback);
    ("eFPGA configuration drives ext_out", fabric_configuration);
    ("CLI brick trace and events", cli_brick);
  ]

let () = run tests
