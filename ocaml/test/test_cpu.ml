(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Tests the OCaml model with values that follow from docs/isa.md, the same values the Rust tests
   use. The command-line tests run the built executable, so bin/main.ml is covered too. The
   program exits with status 1 if any check fails. *)

open Protocol_emulator
open Isa
open Testkit

(* Pins the bit layout of docs/isa.md section 3, so an encoding change fails here first. *)

let known_encodings () =
  check_int "encode nop" ~expected:0xE000 (encode Nop);
  check_int "encode ldi" ~expected:0xC201 (encode (Ldi { reg = 1; imm = 1 }));
  check_int "encode dly" ~expected:0xD003 (encode (Dly { cycles = 3 }));
  check_int "encode out" ~expected:0x9200 (encode (Out { reg = 1 }));
  check_int "encode jmp" ~expected:0x8000
    (encode (Jmp { cond = Always; pin = 0; addr = 0 }));
  check_int "encode wait" ~expected:0xB800 (encode (Wait { high = true; pin = 0 }));
  check_int "encode alu" ~expected:0x028A
    (encode (Alu { op = Add; src = Ab; dst = DstRam; a = 1; b = 2 }))

(* Lists one instance of every opcode, source, destination, condition and register, so the
   round-trip checks cover the whole encoding. *)
let all_instructions () =
  let alus =
    List.concat_map
      (fun op ->
        List.concat_map
          (fun src ->
            List.map (fun dst -> Alu { op; src; dst; a = 7; b = 0 }) (Array.to_list dsts))
          (Array.to_list srcs))
      (Array.to_list alu_ops)
  in
  let jumps =
    List.concat_map
      (fun cond -> List.init 8 (fun pin -> Jmp { cond; pin; addr = 63 }))
      (Array.to_list conds)
  in
  let regs =
    List.concat_map
      (fun reg -> [ Out { reg }; In { reg }; Ldi { reg; imm = 0xA5 } ])
      (List.init num_regs Fun.id)
  in
  let waits =
    List.concat_map
      (fun high -> List.init 8 (fun pin -> Wait { high; pin }))
      [ false; true ]
  in
  alus @ jumps @ regs @ waits @ [ Dly { cycles = 0xFFF }; Nop ]

let every_instruction_round_trips () =
  List.iter
    (fun instr ->
      let word = encode instr in
      match decode word with
      | Ok back when back = instr -> ()
      | Ok _ | Error _ -> fail "round trip" (Printf.sprintf "word 0x%04X" word))
    (all_instructions ())

(* Every word that decodes must re-encode to itself, so the encoder and decoder agree. *)
let decodable_words_are_canonical () =
  for word = 0 to 0xFFFF do
    match decode word with
    | Error _ -> ()
    | Ok instr -> (
        match decode (encode instr) with
        | Ok back when back = instr -> ()
        | Ok _ | Error _ -> fail "canonical" (Printf.sprintf "word 0x%04X" word))
  done

let reserved_fields_are_illegal () =
  List.iter
    (fun word ->
      match decode word with
      | Error w when w = word -> ()
      | Ok _ | Error _ -> fail "reserved" (Printf.sprintf "word 0x%04X" word))
    [ 0x0A00; 0x0C00; 0x0E00; 0x0140; 0x0180; 0x01C0; 0x8E00 ]

(* Sub-opcode 7 is load or store in the Rust model. This model has no data memory, so decode
   rejects every such word. *)
let memory_words_are_not_modelled () =
  List.iter
    (fun word ->
      match decode word with
      | Error w when w = word -> ()
      | Ok _ | Error _ -> fail "memory" (Printf.sprintf "word 0x%04X" word))
    [ 0xF000; 0xF105; 0xF905; 0xFF7F ]

let out_of_range_fields_are_rejected () =
  rejects "alu a" (fun () -> encode (Alu { op = Add; src = Aq; dst = DstQ; a = 8; b = 0 }));
  rejects "alu b" (fun () -> encode (Alu { op = Add; src = Aq; dst = DstQ; a = 0; b = -1 }));
  rejects "jmp pin" (fun () -> encode (Jmp { cond = Always; pin = 8; addr = 0 }));
  rejects "jmp addr" (fun () -> encode (Jmp { cond = Always; pin = 0; addr = 64 }));
  rejects "out reg" (fun () -> encode (Out { reg = 8 }));
  rejects "in reg" (fun () -> encode (In { reg = -1 }));
  rejects "wait pin" (fun () -> encode (Wait { high = true; pin = 8 }));
  rejects "ldi reg" (fun () -> encode (Ldi { reg = 8; imm = 0 }));
  rejects "ldi imm" (fun () -> encode (Ldi { reg = 0; imm = 256 }));
  rejects "dly below range" (fun () -> encode (Dly { cycles = -1 }));
  rejects "dly above range" (fun () -> encode (Dly { cycles = 4096 }))

(* Checks the datapath against integer arithmetic, because a carry that drops at a slice boundary
   only shows with operands that span slices. *)

(* Computes the expected 8-bit result and carry of [op] with ordinary integer arithmetic, so the
   slices are checked against a model that shares no code with them. *)
let reference op r s cin =
  match op with
  | Add | Adc ->
      let t = r + s + cin in
      (t land 0xFF, Some (t > 0xFF))
  | Sub | Sbc ->
      let borrow = 1 - cin in
      let t = r - s - borrow in
      (t land 0xFF, Some (r >= s + borrow))
  | And -> (r land s, None)
  | Or -> (r lor s, None)
  | Xor -> (r lxor s, None)
  | Andn -> (r land lnot s land 0xFF, None)

let eight_bit_alu_matches_integer_reference () =
  let dp = Slice.create 2 in
  Array.iter
    (fun op ->
      for cin = 0 to 1 do
        for r = 0 to 255 do
          for s = 0 to 255 do
            let out = Slice.alu dp op r s (cin = 1) in
            let f, carry = reference op r s cin in
            if out.Slice.f <> f || out.Slice.carry <> carry then
              fail "alu reference"
                (Printf.sprintf "r=%02X s=%02X cin=%d f=%02X/%02X" r s cin out.Slice.f f)
          done
        done
      done)
    alu_ops

let carry_ripples_across_sixteen_bits () =
  let dp = Slice.create 4 in
  let add = Slice.alu dp Add 0x00FF 1 false in
  check_int "16-bit add" ~expected:0x0100 add.Slice.f;
  check_opt_bool "16-bit add carry" ~expected:(Some false) add.Slice.carry;
  let sub = Slice.alu dp Sub 0x0100 1 true in
  check_int "16-bit sub" ~expected:0x00FF sub.Slice.f;
  check_opt_bool "16-bit sub carry" ~expected:(Some true) sub.Slice.carry

let logic_ops_leave_carry_alone () =
  let dp = Slice.create 1 in
  check_opt_bool "xor carry" ~expected:None (Slice.alu dp Xor 0xF 0x3 true).Slice.carry

let register_is_split_into_nibbles () =
  let dp = Slice.create 2 in
  Slice.write_reg dp 3 0xA5;
  check_int "read back" ~expected:0xA5 (Slice.read_reg dp 3);
  check_int "low slice" ~expected:0x5 dp.Slice.ram.(0).(3);
  check_int "high slice" ~expected:0xA dp.Slice.ram.(1).(3);
  Slice.set_q dp 0x3C;
  check_int "q" ~expected:0x3C (Slice.q dp)

let shifts_are_masked_to_width () =
  let dp = Slice.create 2 in
  check_int "shift left" ~expected:0x02 (Slice.shift_left dp 0x81);
  check_int "shift right" ~expected:0x40 (Slice.shift_right dp 0x81)

let slice_count_is_checked () =
  rejects "zero slices" (fun () -> Slice.create 0);
  rejects "five slices" (fun () -> Slice.create 5)

(* Built from instructions rather than read from examples/toggle.hex, so this test does not
   depend on that file. *)
let toggle =
  [|
    Ldi { reg = 1; imm = 1 };
    Out { reg = 1 };
    Dly { cycles = 3 };
    Ldi { reg = 1; imm = 0 };
    Out { reg = 1 };
    Dly { cycles = 3 };
    Jmp { cond = Always; pin = 0; addr = 0 };
  |]

(* The words of [toggle] as docs/isa.md section 7 lists them, so the encoder is checked against
   the spec. *)
let toggle_word_values = [| 0xC201; 0x9200; 0xD003; 0xC200; 0x9200; 0xD003; 0x8000 |]

(* Loads [program] into a two-slice CPU, the default width of docs/isa.md section 1. *)
let cpu_with program =
  let cpu = Cpu.create 2 in
  Cpu.load cpu (Array.map encode program);
  cpu

(* Runs [n] cycles and fails the test on a trap, because only first_trap expects one. *)
let steps cpu n =
  for _ = 1 to n do
    match Cpu.step cpu with
    | Ok () -> ()
    | Error trap -> fail "unexpected trap" (Cpu.string_of_trap trap)
  done

(* Returns the first trap within [n] cycles, if there is one. A test that expects a trap needs it
   as a value, not as a failure. *)
let first_trap cpu n =
  let rec go remaining =
    if remaining = 0 then None
    else match Cpu.step cpu with Error trap -> Some trap | Ok () -> go (remaining - 1)
  in
  go n

(* Builds a program that sets Z and C by adding R1 to itself, so a jump test needs no setup of
   its own. Zero gives Z=1 and C=0, 1 gives Z=0 and C=0, and 0xFF gives Z=0 and C=1. *)
let set_flags_by_adding value =
  [|
    Ldi { reg = 1; imm = value };
    Alu { op = Add; src = Ab; dst = DstNone; a = 1; b = 1 };
  |]

let toggle_words_match_example () =
  check "toggle encoding"
    (Array.map encode toggle = toggle_word_values)

let alu_result_is_forwarded_from_mem_stage () =
  let cpu =
    cpu_with
      [|
        Ldi { reg = 1; imm = 5 };
        Ldi { reg = 2; imm = 7 };
        Alu { op = Add; src = Ab; dst = DstRam; a = 1; b = 2 };
        Out { reg = 2 };
      |]
  in
  steps cpu 7;
  check_int "forwarded sum" ~expected:12 (Cpu.reg cpu 2);
  check_int "pins" ~expected:12 (Cpu.pins_out cpu)

let toggle_example_has_period_15 () =
  let cpu = cpu_with toggle in
  let edges = ref [] in
  let previous = ref 0 in
  for _ = 1 to 100 do
    steps cpu 1;
    let pin = Cpu.pins_out cpu land 1 in
    if pin = 1 && !previous = 0 then edges := Cpu.cycles cpu :: !edges;
    previous := pin
  done;
  let edges = List.rev !edges in
  check "at least four rising edges" (List.length edges >= 4);
  let rec periods = function
    | a :: (b :: _ as rest) ->
        check_int "period" ~expected:15 (b - a);
        periods rest
    | [ _ ] | [] -> ()
  in
  periods edges

let wait_stalls_until_pin_is_high () =
  let cpu =
    cpu_with
      [|
        Wait { high = true; pin = 0 };
        Ldi { reg = 1; imm = 9 };
        Out { reg = 1 };
      |]
  in
  steps cpu 20;
  check_int "pins while waiting" ~expected:0 (Cpu.pins_out cpu);
  Cpu.set_pins_in cpu 1;
  steps cpu 10;
  check_int "pins after wait" ~expected:9 (Cpu.pins_out cpu)

let wait_passes_when_pin_already_matches () =
  let cpu =
    cpu_with
      [|
        Wait { high = false; pin = 1 };
        Ldi { reg = 1; imm = 9 };
        Out { reg = 1 };
      |]
  in
  steps cpu 6;
  check_int "pins without stalling" ~expected:9 (Cpu.pins_out cpu)

let delay_zero_takes_one_cycle () =
  let cpu = cpu_with [| Dly { cycles = 0 }; Ldi { reg = 1; imm = 7 }; Out { reg = 1 } |] in
  steps cpu 5;
  check_int "pins before OUT reaches MEM" ~expected:0 (Cpu.pins_out cpu);
  steps cpu 1;
  check_int "pins after OUT reaches MEM" ~expected:7 (Cpu.pins_out cpu)

let in_masks_pins_to_datapath_width () =
  List.iter
    (fun (slices, expected) ->
      let cpu = Cpu.create slices in
      Cpu.load cpu [| encode (In { reg = 2 }) |];
      Cpu.set_pins_in cpu 0xA5;
      steps cpu 6;
      check_int (Printf.sprintf "IN with %d slice(s)" slices) ~expected (Cpu.reg cpu 2))
    [ (1, 0x5); (2, 0xA5) ]

let shifts_move_f_and_q_through_the_slices () =
  let cpu =
    cpu_with
      [|
        Ldi { reg = 1; imm = 0x81 };
        Alu { op = Add; src = Za; dst = DstQ; a = 1; b = 0 };
        Alu { op = Add; src = Za; dst = DstRamShr; a = 1; b = 2 };
        Alu { op = Add; src = Za; dst = DstRamShl; a = 1; b = 3 };
      |]
  in
  steps cpu 10;
  check_int "shr into R2" ~expected:0x40 (Cpu.reg cpu 2);
  check_int "shl into R3" ~expected:0x02 (Cpu.reg cpu 3);
  check_int "q" ~expected:0x80 (Cpu.q cpu)

let alu_sources_select_operands () =
  let cpu =
    cpu_with
      [|
        Ldi { reg = 1; imm = 0x21 };
        Alu { op = Add; src = Za; dst = DstQ; a = 1; b = 0 };
        Ldi { reg = 2; imm = 0x0F };
        Alu { op = Add; src = Aq; dst = DstRam; a = 2; b = 3 };
        Alu { op = Or; src = Zq; dst = DstRam; a = 0; b = 4 };
        Alu { op = Or; src = Zb; dst = DstQ; a = 0; b = 3 };
      |]
  in
  steps cpu 12;
  check_int "Aq: R2 + Q" ~expected:0x30 (Cpu.reg cpu 3);
  check_int "Zq: Q" ~expected:0x21 (Cpu.reg cpu 4);
  check_int "Zb: B into Q" ~expected:0x30 (Cpu.q cpu)

let carry_operations () =
  let adc =
    cpu_with
      [|
        Ldi { reg = 1; imm = 0xFF };
        Alu { op = Add; src = Ab; dst = DstNone; a = 1; b = 1 };
        Ldi { reg = 2; imm = 0 };
        Alu { op = Adc; src = Zb; dst = DstRam; a = 0; b = 2 };
      |]
  in
  steps adc 10;
  check_int "ADC: 0 + 0 + carry" ~expected:1 (Cpu.reg adc 2);
  check "ADC: no carry out" (Cpu.flags adc = (false, false));
  let sbc =
    cpu_with
      [|
        Ldi { reg = 1; imm = 5 };
        Ldi { reg = 2; imm = 2 };
        Alu { op = Sbc; src = Ab; dst = DstRam; a = 1; b = 2 };
      |]
  in
  steps sbc 8;
  check_int "SBC: 5 - 2 - 1 with carry clear" ~expected:2 (Cpu.reg sbc 2);
  check "SBC: no borrow" (snd (Cpu.flags sbc));
  let sub =
    cpu_with
      [|
        Ldi { reg = 1; imm = 7 };
        Ldi { reg = 2; imm = 3 };
        Alu { op = Sub; src = Ab; dst = DstRam; a = 1; b = 2 };
      |]
  in
  steps sub 8;
  check_int "SUB: 7 - 3" ~expected:4 (Cpu.reg sub 2);
  check "SUB: no borrow" (Cpu.flags sub = (false, true))

let logic_operations () =
  let cpu =
    cpu_with
      [|
        Ldi { reg = 1; imm = 0xFF };
        Alu { op = Add; src = Ab; dst = DstNone; a = 1; b = 1 };
        Ldi { reg = 1; imm = 0xCA };
        Ldi { reg = 2; imm = 0x0F };
        Ldi { reg = 3; imm = 0x30 };
        Ldi { reg = 4; imm = 0x0F };
        Alu { op = And; src = Ab; dst = DstQ; a = 1; b = 2 };
        Alu { op = Xor; src = Ab; dst = DstRam; a = 1; b = 3 };
        Alu { op = Andn; src = Ab; dst = DstRam; a = 1; b = 4 };
      |]
  in
  steps cpu 14;
  check_int "AND into Q" ~expected:0x0A (Cpu.q cpu);
  check_int "XOR into R3" ~expected:0xFA (Cpu.reg cpu 3);
  check_int "ANDN into R4" ~expected:0xC0 (Cpu.reg cpu 4);
  check "logic ops leave C alone" (Cpu.flags cpu = (false, true))

let taken_jump_skips_instructions_on_zero_flag () =
  let cpu =
    cpu_with
      [|
        Ldi { reg = 1; imm = 3 };
        Alu { op = Sub; src = Ab; dst = DstRam; a = 1; b = 1 };
        Jmp { cond = Zero; pin = 0; addr = 5 };
        Ldi { reg = 2; imm = 0xEE };
        Nop;
        Ldi { reg = 4; imm = 0x55 };
        Out { reg = 4 };
      |]
  in
  steps cpu 12;
  check_int "pins" ~expected:0x55 (Cpu.pins_out cpu);
  check_int "skipped load" ~expected:0 (Cpu.reg cpu 2);
  check_int "counter" ~expected:0 (Cpu.reg cpu 1)

(* Runs [setup] and then a conditional jump, and returns the final pins_out. The fall-through
   path writes 0x22 and the taken path writes 0x11, so the output shows which way the jump went. *)
let jump_result ~setup ~cond ~pin ~pins_in =
  let s = Array.length setup in
  let jmp_end = s + 6 in
  let program =
    Array.concat
      [
        setup;
        [|
          Jmp { cond; pin; addr = s + 4 };
          Ldi { reg = 1; imm = 0x22 };
          Out { reg = 1 };
          Jmp { cond = Always; pin = 0; addr = jmp_end };
          Ldi { reg = 1; imm = 0x11 };
          Out { reg = 1 };
          Jmp { cond = Always; pin = 0; addr = jmp_end };
        |];
      ]
  in
  let cpu = cpu_with program in
  Cpu.set_pins_in cpu pins_in;
  steps cpu 40;
  Cpu.pins_out cpu

let conditional_jumps () =
  let cases =
    [
      ("always", [||], Always, 0, 0, true);
      ("zero taken", set_flags_by_adding 0, Zero, 0, 0, true);
      ("zero not taken", set_flags_by_adding 1, Zero, 0, 0, false);
      ("not zero taken", set_flags_by_adding 1, Not_zero, 0, 0, true);
      ("not zero not taken", set_flags_by_adding 0, Not_zero, 0, 0, false);
      ("carry taken", set_flags_by_adding 0xFF, Carry, 0, 0, true);
      ("carry not taken", set_flags_by_adding 1, Carry, 0, 0, false);
      ("not carry taken", set_flags_by_adding 1, Not_carry, 0, 0, true);
      ("not carry not taken", set_flags_by_adding 0xFF, Not_carry, 0, 0, false);
      ("pin high taken", [||], Pin_high, 3, 0x08, true);
      ("pin high not taken", [||], Pin_high, 3, 0x00, false);
      ("pin low taken", [||], Pin_low, 3, 0x00, true);
      ("pin low not taken", [||], Pin_low, 3, 0x08, false);
    ]
  in
  List.iter
    (fun (name, setup, cond, pin, pins_in, taken) ->
      check_int name
        ~expected:(if taken then 0x11 else 0x22)
        (jump_result ~setup ~cond ~pin ~pins_in))
    cases

let flags_follow_the_last_alu_operation () =
  let cpu = cpu_with (set_flags_by_adding 0xFF) in
  steps cpu 6;
  check "carry set" (Cpu.flags cpu = (false, true));
  let cpu = cpu_with (set_flags_by_adding 0) in
  steps cpu 6;
  check "zero set" (Cpu.flags cpu = (true, false))

let illegal_instruction_traps_at_fetch_address () =
  let cpu = Cpu.create 2 in
  Cpu.load cpu [| 0x8E00 |];
  (match first_trap cpu 5 with
  | Some (Cpu.{ trap_pc = 0; trap_word = 0x8E00 }) -> ()
  | Some _ | None -> fail "trap" "expected trap at pc 0 with word 0x8E00");
  check "machine stays halted"
    (match Cpu.step cpu with
    | Error Cpu.{ trap_pc = 0; trap_word = 0x8E00 } -> true
    | Ok () | Error _ -> false)

let older_instructions_retire_before_trap () =
  let cpu = Cpu.create 2 in
  Cpu.load cpu
    [|
      encode (Ldi { reg = 1; imm = 6 });
      encode (Out { reg = 1 });
      encode (Ldi { reg = 3; imm = 9 });
      0x8E00;
    |];
  (match first_trap cpu 10 with
  | Some (Cpu.{ trap_pc = 3; _ }) -> ()
  | Some _ | None -> fail "precise trap" "expected trap at pc 3");
  check_int "pins" ~expected:6 (Cpu.pins_out cpu);
  check_int "R1" ~expected:6 (Cpu.reg cpu 1);
  check_int "R3" ~expected:9 (Cpu.reg cpu 3)

let run_stops_at_first_trap () =
  let cpu = cpu_with toggle in
  check "run completes" (Cpu.run cpu 5 = Ok ());
  check_int "cycles" ~expected:5 (Cpu.cycles cpu);
  check_int "pc stalls in DLY" ~expected:4 (Cpu.pc cpu);
  let cpu = Cpu.create 2 in
  Cpu.load cpu [| encode (Ldi { reg = 1; imm = 1 }); 0x8E00 |];
  check "run stops at trap"
    (match Cpu.run cpu 10 with
    | Error Cpu.{ trap_pc = 1; trap_word = 0x8E00 } -> true
    | Ok () | Error _ -> false)

let load_rejects_oversized_program () =
  rejects "65 words" (fun () -> Cpu.load (Cpu.create 2) (Array.make 65 0));
  let cpu = Cpu.create 2 in
  Cpu.load cpu (Array.make 64 0);
  check_int "64 words load" ~expected:0 (Cpu.pc cpu)

(* Read at startup, so a run outside dune fails at once instead of on its first CLI case. The
   tests run the executable as a subprocess, so they exercise the command line as users do. *)
let cli = Sys.getenv "PROTOCOL_EMULATOR_CLI"

(* Partially applied to [cli], so each test names only its arguments and expected output. *)
let run_cli = Testkit.run_cli cli
let expect_cli = Testkit.expect_cli cli

(* The toggle program as a .hex file, so the CLI tests can feed it to the executable. *)
let toggle_words = trace (Array.to_list (Array.map (Printf.sprintf "%04X") toggle_word_values))

(* Expected output for 20 cycles, written out in full, so a change to any cycle fails the test
   and not only a change to the rising edges. *)
let toggle_trace_20 =
  trace
    [
      "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 04 01";
      "6 04 01"; "7 04 01"; "8 05 01"; "9 06 01"; "10 07 01";
      "11 07 00"; "12 07 00"; "13 07 00"; "14 08 00"; "15 00 00";
      "16 01 00"; "17 02 00"; "18 03 00"; "19 04 00"; "20 04 01";
    ]

(* The pins reach pins_out only through IN and then OUT, so this trace checks that IN sampled
   them. *)
let pins_trace = trace [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 05 A5"; "6 06 A5" ]

(* Compared byte for byte, so any change to the message fails the CLI tests. *)
let usage = "protocol_emulator: usage: protocol_emulator <program.hex> <cycles> [pins-in hex]\n"

let cli_traces () =
  with_temp_file ".hex" toggle_words (fun path ->
      expect_cli "toggle" ~status:0 ~stdout:toggle_trace_20 ~stderr:"" [ path; "20" ];
      expect_cli "toggle with pins" ~status:0 ~stdout:toggle_trace_20 ~stderr:""
        [ path; "20"; "00" ]);
  with_temp_file ".hex"
    "# header\n\n0xC201  # LDI R1,1\n9200\n   D003\n0xC200\n0x9200\nD003\n8000\n"
    (fun path ->
      expect_cli "comments and prefixes" ~status:0 ~stdout:toggle_trace_20 ~stderr:""
        [ path; "20"; "00" ]);
  with_temp_file ".hex" "A200\n9200\n" (fun path ->
      expect_cli "input pins with prefix" ~status:0 ~stdout:pins_trace ~stderr:""
        [ path; "6"; "0xA5" ];
      expect_cli "input pins without prefix" ~status:0 ~stdout:pins_trace ~stderr:""
        [ path; "6"; "A5" ]);
  with_temp_file ".hex" "a200\n9200\n" (fun path ->
      expect_cli "lowercase hex" ~status:0
        ~stdout:pins_trace
        ~stderr:"" [ path; "6"; "a5" ]);
  with_temp_file ".hex" "C605\n9600\nE000\nE000\n8E00\n" (fun path ->
      expect_cli "trap" ~status:1
        ~stdout:(trace [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 05 05"; "6 06 05" ])
        ~stderr:"protocol_emulator: illegal instruction 0x8E00 at pc 0x04\n"
        [ path; "10" ]);
  with_temp_file ".hex" "C605\nF105\n" (fun path ->
      let got = run_cli [ path; "10" ] in
      check_int "load refused: status" ~expected:1 got.status;
      check_string "load refused: stdout" ~expected:"" got.stdout;
      check_string "load refused: stderr"
        ~expected:
          (Printf.sprintf
             "protocol_emulator: %s: load or store 0xF105 at pc 0x01 is not modelled here, use the \
              Rust emulator\n"
             path)
        got.stderr);
  with_temp_file ".hex" toggle_words (fun path ->
      expect_cli "zero cycles" ~status:0 ~stdout:"" ~stderr:"" [ path; "0" ])

let cli_usage_and_io_errors () =
  expect_cli "no arguments" ~status:1 ~stdout:"" ~stderr:usage [];
  expect_cli "five arguments" ~status:1 ~stdout:"" ~stderr:usage [ "a"; "b"; "c"; "d"; "e" ];
  let got = run_cli [ "/nonexistent/protocol_emulator/missing.hex"; "3" ] in
  check_int "missing file: status" ~expected:1 got.status;
  check_string "missing file: stdout" ~expected:"" got.stdout;
  check "missing file: message"
    (String.starts_with
       ~prefix:"protocol_emulator: cannot read /nonexistent/protocol_emulator/missing.hex:"
       got.stderr)

let cli_argument_errors () =
  with_temp_file ".hex" toggle_words (fun path ->
      List.iter
        (fun (text, message) ->
          expect_cli ("cycles " ^ text) ~status:1 ~stdout:""
            ~stderr:(Printf.sprintf "protocol_emulator: bad cycle count %s\n" message)
            [ path; text ])
        [ ("x", "\"x\""); ("-1", "\"-1\""); ("1_0", "\"1_0\""); ("", "\"\"") ];
      List.iter
        (fun text ->
          expect_cli ("pins " ^ text) ~status:1 ~stdout:""
            ~stderr:(Printf.sprintf "protocol_emulator: bad pins-in value %S\n" text)
            [ path; "3"; text ])
        [ "100"; "zz"; "0x"; "FFFFFFFFFFFFFFFFFFFF" ]);
  with_temp_file ".hex" "C201\nxyz\n" (fun path ->
      expect_cli "bad word" ~status:1 ~stdout:""
        ~stderr:(Printf.sprintf "protocol_emulator: %s:2: bad word \"xyz\"\n" path)
        [ path; "3" ]);
  with_temp_file ".hex" "0x\n" (fun path ->
      expect_cli "bare prefix word" ~status:1 ~stdout:""
        ~stderr:(Printf.sprintf "protocol_emulator: %s:1: bad word \"0x\"\n" path)
        [ path; "3" ]);
  with_temp_file ".hex" (String.concat "" (List.init 65 (fun _ -> "0000\n"))) (fun path ->
      expect_cli "oversized program" ~status:1 ~stdout:""
        ~stderr:
          (Printf.sprintf "protocol_emulator: %s: 65 words, instruction memory holds 64\n" path)
        [ path; "3" ])

(* Lists the test groups in the order they run. Names are for readers, because a failing check
   reports its own name. *)
let tests =
  [
    ("known encodings", known_encodings);
    ("every instruction round trips", every_instruction_round_trips);
    ("decodable words are canonical", decodable_words_are_canonical);
    ("reserved fields are illegal", reserved_fields_are_illegal);
    ("load and store words are not modelled", memory_words_are_not_modelled);
    ("out-of-range fields are rejected", out_of_range_fields_are_rejected);
    ("8-bit ALU matches integer reference", eight_bit_alu_matches_integer_reference);
    ("carry ripples across 16 bits", carry_ripples_across_sixteen_bits);
    ("logic ops leave carry alone", logic_ops_leave_carry_alone);
    ("register is split into nibbles", register_is_split_into_nibbles);
    ("shifts are masked to width", shifts_are_masked_to_width);
    ("slice count is checked", slice_count_is_checked);
    ("toggle words match example", toggle_words_match_example);
    ("ALU result is forwarded from MEM", alu_result_is_forwarded_from_mem_stage);
    ("toggle example has period 15", toggle_example_has_period_15);
    ("WAIT stalls until pin is high", wait_stalls_until_pin_is_high);
    ("WAIT passes when pin already matches", wait_passes_when_pin_already_matches);
    ("DLY 0 takes one cycle", delay_zero_takes_one_cycle);
    ("IN masks pins to datapath width", in_masks_pins_to_datapath_width);
    ("shifts move F and Q through the slices", shifts_move_f_and_q_through_the_slices);
    ("ALU sources select operands", alu_sources_select_operands);
    ("carry operations", carry_operations);
    ("logic operations", logic_operations);
    ("taken jump skips on zero flag", taken_jump_skips_instructions_on_zero_flag);
    ("conditional jumps", conditional_jumps);
    ("flags follow the last ALU operation", flags_follow_the_last_alu_operation);
    ("illegal instruction traps at fetch address", illegal_instruction_traps_at_fetch_address);
    ("older instructions retire before trap", older_instructions_retire_before_trap);
    ("run stops at first trap", run_stops_at_first_trap);
    ("load rejects oversized program", load_rejects_oversized_program);
    ("CLI traces", cli_traces);
    ("CLI usage and I/O errors", cli_usage_and_io_errors);
    ("CLI argument errors", cli_argument_errors);
  ]

let () = run tests
