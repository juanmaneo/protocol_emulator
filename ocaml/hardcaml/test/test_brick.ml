(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Tests one brick. The command-line cases run the built executable with --brick and compare its
   output with the Rust command line's. The netlist cases drive the brick through its own ports and
   check its bridges, eTPUs and eFPGA against the values that crates/protocol_emulator/tests/
   brick.rs expects. Each test states the wiring it relies on, as those tests do. *)

open Testkit

module Cli = Protocol_emulator.Cli
module Isa = Protocol_emulator.Isa
module Brick = Pe_hardcaml.Brick
module Efpga = Pe_hardcaml.Efpga
module Machine = Pe_hardcaml.Brick_machine
module Plain = Pe_hardcaml.Machine

(* dune passes the built executable in HARDCAML_EMULATOR_CLI, as test_hw.ml reads it. *)
let expect_cli = Testkit.expect_cli (Sys.getenv "HARDCAML_EMULATOR_CLI")

(* Holds the usage line, which the command line prints after an argument error. *)
let usage =
  "usage: protocol_emulator [--slices N] [--events] [--brick] <program.hex> <cycles> [pins-in hex]"

(* Checks that the command line refuses [args] with [message] on stderr, and prints nothing. *)
let refused name ~message args =
  expect_cli name ~status:1 ~stdout:"" ~stderr:("protocol_emulator: " ^ message ^ "\n") args

(* Holds the test programs as listings, one word per line. The mem_rw listing has the words of
   examples/mem_rw.hex, without its comments. *)
let toggle_source = "C201\n9200\nD003\nC200\n9200\nD003\n8000\n"
let prefix_source = "# in, out, loop\n\n0xA200  # in r1\n9200    # out r1\n0x8002  # jmp 2\n"
let trap_source = "C605\n9600\nE000\nE000\n8E00\n"
let mem_rw_source = "C25A\nF903\nC4C3\nFA45\nC611\nF303\n9600\nF445\n9800\n8009\n"

let all_bridges_source =
  "C401\n2682\nFA03\nFA23\nC25A\nF945\nF962\nF303\n9600\nF423\n9800\nF562\n9A00\nF645\n9C00\n800F\n"

let trap_text = "illegal instruction 0x8E00 at pc 0x04"
let toggle_trace =
  [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 04 01"; "6 04 01"; "7 04 01"; "8 05 01";
    "9 06 01"; "10 07 01" ]

(* Returns the trace of the prefix program with pins [pins] from clock 5 on. *)
let prefix_trace pins =
  [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 02 " ^ pins; "6 03 " ^ pins; "7 04 " ^ pins;
    "8 02 " ^ pins ]

(* Holds the ext_in bits that the tests drive, as the Rust tests name them. *)
let start_in = 0b01
let sel_b_in = 0b10
let shift_in = 0b010
let go_in = 0b100

(* Holds the operands of crates/etpu/tests/vectors/matmul.ops: two weight rows and two activation
   pairs, which a job reads from SRAM in that order. The job writes row 0 as 4 and row 1 as 6. *)
let operands = [| 0xFE03; 0x0401; 0xFF05; 0x02FD |]
let matmul_results = [| 4; 0; 6; 0 |]

(* Encodes the instructions of the test programs. LD and ST are not in [Isa], so their words follow
   docs/isa.md section 3.3: the register is in bits 10:8, the store flag is bit 11 and the word
   address is in bits 6:0. *)
let ld reg addr = 0xF000 lor (reg lsl 8) lor addr
let st reg addr = 0xF800 lor (reg lsl 8) lor addr
let ldi reg imm = Isa.encode (Isa.Ldi { reg; imm })
let out reg = Isa.encode (Isa.Out { reg })
let wait_high pin = Isa.encode (Isa.Wait { high = true; pin })
let dly cycles = Isa.encode (Isa.Dly { cycles })
let jmp addr = Isa.encode (Isa.Jmp { cond = Isa.Always; pin = 0; addr })

(* Returns a brick at reset with [words] in its instruction memory. *)
let brick_with ?job words =
  let brick = Machine.create ?job () in
  Machine.load brick words;
  brick

(* Clocks the brick [n] times. *)
let clocks brick n =
  for _i = 1 to n do
    Machine.step brick
  done

(* Returns the bridge and first SRAM word of CPU address [addr]: the bridge is the top two bits of
   the address, and the 32-bit word takes two 16-bit words, the low half first. *)
let locate addr = (addr lsr 5, 2 * (addr land 31))

(* Writes the 32-bit word at CPU address [addr] into the SRAM. *)
let set_cpu_word brick addr value =
  let bridge, word = locate addr in
  Machine.set_sram brick ~bridge ~word (value land 0xFFFF);
  Machine.set_sram brick ~bridge ~word:(word + 1) (value lsr 16)

(* Returns the 32-bit word at CPU address [addr], read from the SRAM. *)
let cpu_word brick addr =
  let bridge, word = locate addr in
  (Machine.sram brick ~bridge ~word:(word + 1) lsl 16) lor Machine.sram brick ~bridge ~word

(* Writes [values] into the SRAM of bridge [bridge] from word 0. *)
let preload brick ~bridge values =
  Array.iteri (fun word value -> Machine.set_sram brick ~bridge ~word value) values

(* Returns the events of the clock that just ran, in the order that the command line prints them. *)
let clock_events brick =
  let out_line =
    match Machine.out_event brick with
    | Some pins -> [ Printf.sprintf "out %02X" pins ]
    | None -> []
  in
  let access_line =
    match Machine.access_event brick with
    | Some { Machine.store; addr; value } ->
        [ Printf.sprintf "%s %02X %08X" (if store then "st" else "ld") addr value ]
    | None -> []
  in
  out_line @ access_line

(* Clocks the brick [n] times and returns the events of each clock, in order. *)
let events brick n =
  let lines = ref [] in
  for _i = 1 to n do
    Machine.step brick;
    lines := !lines @ clock_events brick
  done;
  !lines

(* Records a failure named [name] when [actual] does not give the [expected] lines. *)
let check_lines name ~expected actual = check_string name ~expected:(trace expected) (trace actual)

(* Checks every SRAM word of the brick. [expected] lists (bridge, word, value), and a word that it
   does not name must be zero. *)
let check_sram name brick expected =
  for bridge = 0 to Brick.bridges - 1 do
    for word = 0 to Pe_hardcaml.Bridge.sram_words - 1 do
      let want =
        List.fold_left
          (fun acc (b, w, value) -> if b = bridge && w = word then value else acc)
          0 expected
      in
      check_int
        (Printf.sprintf "%s: bridge %d word %d" name bridge word)
        ~expected:want
        (Machine.sram brick ~bridge ~word)
    done
  done

(* Returns the SRAM words of bridge 0 after a matmul job that wrote [results]: the operands, then
   the four result words. *)
let matmul_sram results =
  List.init 4 (fun word -> (0, word, operands.(word)))
  @ List.init 4 (fun offset -> (0, 4 + offset, results.(offset)))

(* Checks that [f] refuses its arguments with Invalid_argument [message]. *)
let check_refused name ~message f =
  match f () with
  | () -> fail name "no Invalid_argument"
  | exception Invalid_argument text -> check_string name ~expected:message text

(* Returns the configuration that routes ext_in bit 0 to the start of eTPU 0 and bit 1 to its sel,
   as the Rust tests' start_config does. *)
let start_config () =
  let config = Efpga.empty_config () in
  Efpga.route_ext config ~output:0 ~line:1;
  Efpga.route_ext config ~output:1 ~line:2;
  config

(* Returns the configuration that wires one eFPGA as a serial link: bit_in, shift and go come from
   ext_in bits 0 to 2, and busy and rsp_bit go to ext_out bits 0 and 1. *)
let serial_config () =
  let config = Efpga.empty_config () in
  Efpga.route_int config ~output:0 ~line:1;
  Efpga.route_int config ~output:1 ~line:2;
  Efpga.route_int config ~output:2 ~line:3;
  Efpga.route_ext config ~output:0 ~line:13;
  Efpga.route_ext config ~output:1 ~line:14;
  config

(* Returns the 23-bit serial command {write, addr[5:0], data[15:0]}. *)
let command ~write ~addr ~data = (Bool.to_int write lsl 22) lor (addr lsl 16) lor data

(* Shifts [cmd] into the serial client of bridge [bridge], write bit first, then raises go for one
   clock, as the rest of the test drives it. *)
let send_command brick ~bridge cmd =
  for bit = 22 downto 0 do
    Machine.set_ext_in brick ~bridge (shift_in lor ((cmd lsr bit) land 1));
    Machine.step brick
  done;
  Machine.set_ext_in brick ~bridge go_in;
  Machine.step brick;
  Machine.set_ext_in brick ~bridge 0

(* Clocks the serial client of bridge [bridge] until it is idle, and returns the clocks it was busy
   for. *)
let wait_idle brick ~bridge =
  let rec go busy =
    if Machine.ext_out brick ~bridge land 1 = 0 then busy
    else if busy = 100 then begin
      fail "serial client stays busy" "100 clocks";
      busy
    end
    else begin
      Machine.step brick;
      go (busy + 1)
    end
  in
  go 0

(* Shifts the 16-bit response of the serial client of bridge [bridge] out, most significant bit
   first, and returns it. *)
let read_response brick ~bridge =
  let value = ref 0 in
  for _i = 1 to 16 do
    value := (!value lsl 1) lor ((Machine.ext_out brick ~bridge lsr 1) land 1);
    Machine.set_ext_in brick ~bridge shift_in;
    Machine.step brick
  done;
  Machine.set_ext_in brick ~bridge 0;
  !value

(* Clocks the brick until eTPU [k] is done, and returns the clocks that it was busy for. The busy
   clocks are counted before each step, as the Rust tests count them. *)
let run_job brick k =
  let rec go busy clock =
    if clock = 1000 then begin
      fail (Printf.sprintf "eTPU %d finishes" k) "still busy after 1000 clocks";
      busy
    end
    else begin
      let busy = if Machine.etpu_busy brick k then busy + 1 else busy in
      Machine.step brick;
      if Machine.etpu_done brick k then busy else go busy (clock + 1)
    end
  in
  go 0 0

(* Renders one bit field of [config], least significant bit first, as a string of 0 and 1. *)
let bits_text (config : Efpga.config) at width =
  String.init width (fun k -> if config.(at + k) then '1' else '0')

(* Renders the event of the clock that just ran, for the checks that expect one event. *)
let show_out brick =
  match Machine.out_event brick with
  | Some pins -> Printf.sprintf "out %02X" pins
  | None -> "none"

(* Renders a step result as the command line would, so a trap in either model shows as a string. *)
let show_step = function Ok () -> "ok" | Error message -> "error: " ^ message

(* Holds the command-line cases. Every case gives --brick, because without it the 8-bit command
   line runs. *)

let cli_trace () =
  with_temp_file ".hex" toggle_source (fun path ->
      expect_cli "brick trace" ~status:0 ~stdout:(trace toggle_trace) ~stderr:""
        [ "--brick"; path; "10" ];
      expect_cli "brick trace, plus sign and flag last" ~status:0
        ~stdout:(trace [ "1 01 00"; "2 02 00"; "3 03 00" ])
        ~stderr:"" [ path; "+3"; "--brick" ];
      expect_cli "brick trace with --slices 8" ~status:0
        ~stdout:(trace [ "1 01 00"; "2 02 00" ])
        ~stderr:"" [ "--brick"; "--slices"; "8"; path; "2" ];
      expect_cli "brick trace with --slices=+8" ~status:0
        ~stdout:(trace [ "1 01 00"; "2 02 00" ])
        ~stderr:"" [ path; "2"; "--brick"; "--slices=+8" ];
      expect_cli "brick zero cycles" ~status:0 ~stdout:"" ~stderr:"" [ "--brick"; path; "0" ])

let cli_events () =
  with_temp_file ".hex" toggle_source (fun path ->
      expect_cli "brick toggle events" ~status:0 ~stdout:"out 01\n" ~stderr:""
        [ "--brick"; "--events"; path; "10" ]);
  with_temp_file ".hex" mem_rw_source (fun path ->
      let mem_rw_events =
        "st 03 0000005A\nst 45 000000C3\nld 03 0000005A\nout 5A\nld 45 000000C3\nout C3\n"
      in
      expect_cli "mem_rw events" ~status:0 ~stdout:mem_rw_events ~stderr:""
        [ "--brick"; "--events"; path; "100" ];
      expect_cli "mem_rw events, flags in the other order" ~status:0 ~stdout:mem_rw_events
        ~stderr:"" [ "--events"; path; "100"; "--brick" ]);
  with_temp_file ".hex" all_bridges_source (fun path ->
      expect_cli "all four bridges, events" ~status:0
        ~stdout:
          "st 03 FFFFFFFF\n\
           st 23 FFFFFFFF\n\
           st 45 0000005A\n\
           st 62 0000005A\n\
           ld 03 FFFFFFFF\n\
           out FF\n\
           ld 23 FFFFFFFF\n\
           out FF\n\
           ld 62 0000005A\n\
           out 5A\n\
           ld 45 0000005A\n\
           out 5A\n"
        ~stderr:"" [ "--brick"; "--events"; path; "100" ]);
  with_temp_file ".hex" trap_source (fun path ->
      expect_cli "trap events" ~status:1 ~stdout:"out 05\ntrap 04 8E00\n"
        ~stderr:("protocol_emulator: " ^ trap_text ^ "\n")
        [ "--brick"; "--events"; path; "10" ])

let cli_trap () =
  with_temp_file ".hex" trap_source (fun path ->
      expect_cli "brick trap trace" ~status:1
        ~stdout:(trace [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 05 05"; "6 06 05" ])
        ~stderr:("protocol_emulator: " ^ trap_text ^ "\n")
        [ "--brick"; path; "10" ])

let cli_pins () =
  with_temp_file ".hex" prefix_source (fun path ->
      expect_cli "pins 0xA5" ~status:0 ~stdout:(trace (prefix_trace "A5")) ~stderr:""
        [ "--brick"; path; "8"; "0xA5" ];
      expect_cli "pins A5" ~status:0 ~stdout:(trace (prefix_trace "A5")) ~stderr:""
        [ "--brick"; path; "8"; "A5" ];
      expect_cli "pins +A5" ~status:0 ~stdout:(trace (prefix_trace "A5")) ~stderr:""
        [ "--brick"; path; "8"; "+A5" ];
      expect_cli "pins 0xFF" ~status:0 ~stdout:(trace (prefix_trace "FF")) ~stderr:""
        [ "--brick"; path; "8"; "0xFF" ])

let cli_option_refusals () =
  let brick_slices =
    "--brick is the 32-bit brick, so --slices must be 8 or omitted\n" ^ usage
  in
  with_temp_file ".hex" toggle_source (fun path ->
      refused "--slices 4 with --brick" ~message:brick_slices
        [ "--brick"; "--slices"; "4"; path; "1" ];
      refused "--slices 4 before --brick" ~message:brick_slices
        [ "--slices"; "4"; "--brick"; path; "1" ];
      List.iter
        (fun value ->
          refused
            ("--slices " ^ value)
            ~message:(Printf.sprintf "bad slice count \"%s\", expected 1 to 8" value)
            [ "--brick"; "--slices"; value; path; "1" ])
        [ "9"; "x"; "0"; "8.0"; "--events" ];
      refused "--slices= with no value" ~message:"bad slice count \"\", expected 1 to 8"
        [ "--brick"; "--slices="; path; "1" ];
      refused "--slices with no value" ~message:("--slices needs a value\n" ^ usage)
        [ "--brick"; path; "1"; "--slices" ];
      refused "one positional" ~message:usage [ "--brick"; path ];
      refused "four positionals" ~message:usage [ "--brick"; path; "1"; "2"; "3" ])

let cli_number_refusals () =
  with_temp_file ".hex" toggle_source (fun path ->
      refused "cycles that are not a number"
        ~message:"bad cycle count \"ten\": invalid digit found in string"
        [ "--brick"; path; "ten" ];
      refused "empty cycles"
        ~message:"bad cycle count \"\": cannot parse integer from empty string"
        [ "--brick"; path; "" ];
      refused "cycles of a lone plus sign"
        ~message:"bad cycle count \"+\": invalid digit found in string"
        [ "--brick"; path; "+" ];
      refused "negative cycles"
        ~message:"bad cycle count \"-1\": invalid digit found in string"
        [ "--brick"; path; "-1" ];
      refused "cycles too large"
        ~message:
          "bad cycle count \"99999999999999999999999\": number too large to fit in target type"
        [ "--brick"; path; "99999999999999999999999" ];
      refused "pins too large"
        ~message:"bad pins-in value \"1FF\": number too large to fit in target type"
        [ "--brick"; path; "1"; "1FF" ];
      refused "pins not hex"
        ~message:"bad pins-in value \"xyz\": invalid digit found in string"
        [ "--brick"; path; "1"; "xyz" ];
      refused "empty pins"
        ~message:"bad pins-in value \"\": cannot parse integer from empty string"
        [ "--brick"; path; "1"; "" ];
      refused "doubled 0x prefix"
        ~message:"bad pins-in value \"0x0xA5\": invalid digit found in string"
        [ "--brick"; path; "1"; "0x0xA5" ];
      refused "upper-case 0X prefix"
        ~message:"bad pins-in value \"0XA5\": invalid digit found in string"
        [ "--brick"; path; "1"; "0XA5" ])

(* Checks a listing line that does not parse. [line] is 1-based, as the message counts lines. *)
let refused_listing name source ~line ~text ~reason =
  with_temp_file ".hex" source (fun path ->
      refused name
        ~message:(Printf.sprintf "%s:%d: bad word \"%s\": %s" path line text reason)
        [ "--brick"; path; "1" ])

let cli_listing_refusals () =
  refused_listing "word that is not hex" "C201\nzz\n" ~line:2 ~text:"zz"
    ~reason:"invalid digit found in string";
  refused_listing "word too large" "12345\n" ~line:1 ~text:"12345"
    ~reason:"number too large to fit in target type";
  refused_listing "0x with no digits" "0x\n" ~line:1 ~text:"0x"
    ~reason:"cannot parse integer from empty string";
  refused_listing "lone plus sign" "+\n" ~line:1 ~text:"+" ~reason:"invalid digit found in string";
  with_temp_file ".hex" (String.concat "" (List.init 65 (fun _i -> "0000\n"))) (fun path ->
      refused "65 words" ~message:(Printf.sprintf "%s: 65 words, instruction memory holds 64" path)
        [ "--brick"; path; "1" ]);
  (* Rust adds the errno to this message, as "(os error 2)"; OCaml's Sys_error does not carry it. *)
  refused "missing file"
    ~message:"cannot read no_such_dir/program.hex: No such file or directory"
    [ "--brick"; "no_such_dir/program.hex"; "1" ]

(* Holds the netlist cases. The brick is built and loaded through its own ports, as the command
   line and the Rust tests use it. *)

let loads_read_the_word_of_each_bridge () =
  let brick = brick_with [| ld 1 0; ld 2 32; ld 3 64; ld 4 96; jmp 4 |] in
  set_cpu_word brick 0 0x0001_0002;
  set_cpu_word brick 32 0x0003_0004;
  set_cpu_word brick 64 0x0005_0006;
  set_cpu_word brick 96 0x0007_0008;
  check_lines "loads of bridges 0 to 3" ~expected:[ "ld 00 00010002"; "ld 20 00030004";
    "ld 40 00050006"; "ld 60 00070008" ] (events brick 40)

let stores_land_in_the_bridge_words () =
  let brick =
    brick_with
      [| ld 1 1; st 1 98; ldi 2 90; st 2 35; ldi 3 195; st 3 69; ld 4 69; ld 5 98; jmp 8 |]
  in
  set_cpu_word brick 1 0xCAFE_F00D;
  check_lines "stores and loads, in order"
    ~expected:
      [ "ld 01 CAFEF00D"; "st 62 CAFEF00D"; "st 23 0000005A"; "st 45 000000C3";
        "ld 45 000000C3"; "ld 62 CAFEF00D" ]
    (events brick 120);
  check_sram "stores" brick
    [ (0, 2, 0xF00D); (0, 3, 0xCAFE); (3, 4, 0xF00D); (3, 5, 0xCAFE); (1, 6, 0x005A);
      (2, 10, 0x00C3) ]

let an_access_holds_ex_for_five_clocks () =
  let brick = brick_with [| st 1 0; ld 2 0; st 1 1; jmp 3 |] in
  let completions = ref [] in
  for clock = 0 to 29 do
    Machine.step brick;
    if Option.is_some (Machine.access_event brick) then completions := clock :: !completions
  done;
  match List.rev !completions with
  | [ first; second; third ] ->
      check_int "the load after the store" ~expected:5 (second - first);
      check_int "the store after the load" ~expected:5 (third - second)
  | found ->
      fail "three accesses complete" (Printf.sprintf "%d accesses" (List.length found))

let trap_halts_the_brick_on_the_third_clock () =
  let brick = brick_with [| 0x8E00 |] in
  clocks brick 2;
  check "not halted after two clocks" (not (Machine.halted brick));
  clocks brick 1;
  check "halted after three clocks" (Machine.halted brick);
  check_int "trap pc" ~expected:0 (fst (Machine.trap brick));
  check_int "trap word" ~expected:0x8E00 (snd (Machine.trap brick));
  clocks brick 5;
  check "still halted" (Machine.halted brick);
  check_int "the trap repeats" ~expected:0x8E00 (snd (Machine.trap brick))

let configuration_loads_after_a_trap () =
  let brick = brick_with [| 0x8E00 |] in
  let config = Efpga.empty_config () in
  Efpga.route_ext config ~output:0 ~line:1;
  Machine.load_config brick ~bridge:0 config;
  check "halted by the trap" (Machine.halted brick);
  Machine.set_ext_in brick ~bridge:0 1;
  check_int "the configuration still drives its output" ~expected:1
    (Machine.ext_out brick ~bridge:0)

let brick_without_a_configuration_drives_nothing () =
  let brick = brick_with [||] in
  Machine.set_ext_in brick ~bridge:0 0xFF;
  Machine.set_ext_in brick ~bridge:3 0xFF;
  clocks brick 3;
  for bridge = 0 to 3 do
    check_int
      (Printf.sprintf "ext_out of bridge %d" bridge)
      ~expected:0
      (Machine.ext_out brick ~bridge)
  done

let settling_keeps_the_events_of_the_clock () =
  let brick = brick_with [| ldi 1 5; out 1; jmp 2 |] in
  let rec until_out left =
    if Option.is_some (Machine.out_event brick) then true
    else if left = 0 then false
    else begin
      Machine.step brick;
      until_out (left - 1)
    end
  in
  check "an OUT event is seen" (until_out 20);
  Machine.set_ext_in brick ~bridge:0 0xFF;
  check_string "the event survives a settle" ~expected:"out 05" (show_out brick)

(* Draws one random instruction. LD and ST are left out, because the plain netlist has no data
   memory and traps on them. *)
let random_instr st =
  let reg () = Random.State.int st Isa.num_regs in
  let pin () = Random.State.int st 8 in
  let pick table = table.(Random.State.int st (Array.length table)) in
  match Random.State.int st 10 with
  | 0 | 1 | 2 | 3 ->
      Isa.Alu
        { op = pick Isa.alu_ops; src = pick Isa.srcs; dst = pick Isa.dsts; a = reg (); b = reg () }
  | 4 -> Isa.Jmp { cond = pick Isa.conds; pin = pin (); addr = Random.State.int st Isa.imem_words }
  | 5 -> Isa.Out { reg = reg () }
  | 6 -> Isa.In { reg = reg () }
  | 7 -> Isa.Wait { high = Random.State.bool st; pin = pin () }
  | 8 -> Isa.Ldi { reg = reg (); imm = Random.State.int st 256 }
  | _ -> Isa.Dly { cycles = Random.State.int st 8 }

(* Runs 20 seeded programs on the brick's CPU and on the plain 8-slice netlist, which is the same
   CPU without the data memory. Each cycle must agree on the step result, the pc and the pins. The
   software model stops at four slices, so no software model checks the 32-bit datapath here. The
   CLI cases compare against the output of the Rust command line instead. *)
let cpu_matches_the_plain_netlist () =
  for seed = 1 to 20 do
    let st = Random.State.make [| seed |] in
    let program =
      Array.init (1 + Random.State.int st Isa.imem_words) (fun _i -> Isa.encode (random_instr st))
    in
    let brick = brick_with program in
    let plain = Plain.create ~slices:8 () in
    plain.Cli.load program;
    let before = !failures in
    let rec go cycle =
      if cycle <= 300 && !failures = before then begin
        let pins = Random.State.int st 256 in
        plain.Cli.set_pins_in pins;
        Machine.set_pins_in brick pins;
        let expected = plain.Cli.step () in
        Machine.step brick;
        let actual =
          if Machine.halted brick then begin
            let pc, word = Machine.trap brick in
            Error (Isa.trap_message ~pc ~word)
          end
          else Ok ()
        in
        let where = Printf.sprintf "seed %d cycle %d" seed cycle in
        check_string (where ^ " step") ~expected:(show_step expected) (show_step actual);
        match (expected, actual) with
        | Ok (), Ok () ->
            check_int (where ^ " pc") ~expected:(plain.Cli.pc ()) (Machine.pc brick);
            check_int (where ^ " pins_out") ~expected:(plain.Cli.pins_out ())
              (Machine.pins_out brick);
            go (cycle + 1)
        | Error _, _ | Ok (), Error _ -> ()
      end
    in
    go 1
  done

let etpu_default_job () =
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:0 (start_config ());
  preload brick ~bridge:0 operands;
  Machine.set_ext_in brick ~bridge:0 start_in;
  check_int "busy clocks of the default job" ~expected:34 (run_job brick 0);
  check_sram "default job" brick (matmul_sram matmul_results);
  check_int "CPU word 2 reads row 0" ~expected:4 (cpu_word brick 2)

let etpu_stream_counts () =
  List.iter
    (fun (stream_count, busy, results) ->
      let job = { Brick.default_job with Brick.stream_count = stream_count } in
      let brick = brick_with ~job [||] in
      Machine.load_config brick ~bridge:0 (start_config ());
      preload brick ~bridge:0 operands;
      Machine.set_ext_in brick ~bridge:0 start_in;
      let name = Printf.sprintf "stream count %d" stream_count in
      check_int (name ^ " busy clocks") ~expected:busy (run_job brick 0);
      check_sram name brick (matmul_sram results))
    [
      (0, 26, [| 0; 0; 0; 0 |]);
      (1, 30, [| 17; 0; 1; 0 |]);
      (2, 34, [| 4; 0; 6; 0 |]);
      (3, 38, [| 4; 0; 6; 0 |]);
    ]

let etpu_ports_run_on_the_bridges_the_grid_wires () =
  (* Per eTPU: its control bridge with the start and sel bits, and the bridges of ports a and b. *)
  let control = [| (0, 0, 1); (0, 2, 3); (3, 0, 1); (3, 2, 3) |] in
  let ports = [| [| 0; 1 |]; [| 0; 2 |]; [| 3; 1 |]; [| 3; 2 |] |] in
  Array.iteri
    (fun k (bridge, start_bit, sel_bit) ->
      for port = 0 to 1 do
        let job_bridge = ports.(k).(port) and other_bridge = ports.(k).(1 - port) in
        let config = Efpga.empty_config () in
        Efpga.route_ext config ~output:start_bit ~line:1;
        Efpga.route_ext config ~output:sel_bit ~line:2;
        let brick = brick_with [||] in
        Machine.load_config brick ~bridge config;
        preload brick ~bridge:job_bridge operands;
        Machine.set_ext_in brick ~bridge (start_in lor (port lsl 1));
        let name = Printf.sprintf "eTPU %d port %d" k port in
        check_int (name ^ " busy clocks") ~expected:34 (run_job brick k);
        Array.iteri
          (fun offset value ->
            let word = 4 + offset in
            check_int
              (Printf.sprintf "%s result %d" name offset)
              ~expected:value
              (Machine.sram brick ~bridge:job_bridge ~word);
            check_int
              (Printf.sprintf "%s other bridge, result %d" name offset)
              ~expected:0
              (Machine.sram brick ~bridge:other_bridge ~word))
          matmul_results
      done)
    control

let etpu_job_addresses_wrap_modulo_64 () =
  let job = { Brick.base = 63; stream_addr = 2; stream_count = 2; result_addr = 62 } in
  let brick = brick_with ~job [||] in
  Machine.load_config brick ~bridge:0 (start_config ());
  Machine.set_sram brick ~bridge:0 ~word:63 operands.(0);
  Machine.set_sram brick ~bridge:0 ~word:0 operands.(1);
  Machine.set_sram brick ~bridge:0 ~word:2 operands.(2);
  Machine.set_sram brick ~bridge:0 ~word:3 operands.(3);
  Machine.set_ext_in brick ~bridge:0 start_in;
  check_int "busy clocks" ~expected:34 (run_job brick 0);
  check_sram "wrapped job" brick
    [ (0, 62, 4); (0, 63, 0); (0, 0, 6); (0, 1, 0); (0, 2, operands.(2)); (0, 3, operands.(3)) ]

let etpu_start_is_edge_triggered () =
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:0 (start_config ());
  preload brick ~bridge:0 operands;
  (* Start rises at clock 0 and falls at clock 10. It rises again at clock 11, while the job is
     still busy, and that rising edge must not start a second job. *)
  let busy = ref 0 in
  for clock = 0 to 119 do
    let start = clock = 0 || clock >= 11 in
    Machine.set_ext_in brick ~bridge:0 (if start then start_in else 0);
    if Machine.etpu_busy brick 0 then incr busy;
    Machine.step brick
  done;
  check_int "one job in 120 clocks" ~expected:34 !busy;
  Machine.set_ext_in brick ~bridge:0 0;
  Machine.step brick;
  Machine.set_ext_in brick ~bridge:0 start_in;
  check_int "a new rising edge starts a job" ~expected:34 (run_job brick 0)

let a_fabric_lut_output_starts_an_etpu_job () =
  let config = Efpga.empty_config () in
  Efpga.set_lut config ~lut:0 ~truth:0x0002 ~inputs:[| 1; 0; 0; 0 |] ~registered:false;
  Efpga.route_ext config ~output:0 ~line:9;
  Efpga.route_ext config ~output:1 ~line:2;
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:0 config;
  preload brick ~bridge:0 operands;
  check "eTPU 0 is idle before the start" (not (Machine.etpu_busy brick 0));
  Machine.set_ext_in brick ~bridge:0 start_in;
  check_int "the LUT copies ext_in bit 0 to ext_out bit 0" ~expected:1
    (Machine.ext_out brick ~bridge:0 land 1);
  check_int "busy clocks" ~expected:34 (run_job brick 0);
  check_int "result of row 0" ~expected:4 (Machine.sram brick ~bridge:0 ~word:4)

let etpu_jobs_need_their_control_bits () =
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:0 (start_config ());
  Machine.set_ext_in brick ~bridge:0 sel_b_in;
  clocks brick 5;
  for k = 0 to 3 do
    check
      (Printf.sprintf "eTPU %d started without a start edge" k)
      (not (Machine.etpu_busy brick k))
  done

let cpu_and_job_share_bridge_zero () =
  let brick = brick_with [| ld 1 0; ld 2 0; jmp 2 |] in
  Machine.load_config brick ~bridge:0 (start_config ());
  preload brick ~bridge:0 operands;
  Machine.set_ext_in brick ~bridge:0 start_in;
  check_int "busy clocks with the CPU loading" ~expected:34 (run_job brick 0);
  check_sram "shared bridge" brick (matmul_sram matmul_results)

let cpu_runs_the_job_testbench () =
  let brick =
    brick_with
      [| ldi 1 2; st 1 0; ldi 2 3; st 2 1; ldi 6 77; out 6; wait_high 0; ld 7 2; out 7; jmp 9 |]
  in
  Machine.load_config brick ~bridge:0 (start_config ());
  Machine.set_ext_in brick ~bridge:0 start_in;
  check_int "busy clocks" ~expected:34 (run_job brick 0);
  check_int "result of row 0" ~expected:6 (Machine.sram brick ~bridge:0 ~word:4);
  check_int "result of row 0, high half" ~expected:0 (Machine.sram brick ~bridge:0 ~word:5);
  Machine.set_pins_in brick 1;
  clocks brick 40;
  check_int "the CPU reads back 6 and writes it to the pins" ~expected:6 (Machine.pins_out brick)

let lut_truth_table_index_is_in0_plus_two_in1 () =
  let config = Efpga.empty_config () in
  Efpga.set_lut config ~lut:0 ~truth:0x0008 ~inputs:[| 1; 2; 0; 0 |] ~registered:false;
  Efpga.route_ext config ~output:0 ~line:9;
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:0 config;
  List.iter
    (fun (input, want) ->
      Machine.set_ext_in brick ~bridge:0 input;
      check_int
        (Printf.sprintf "ext_in %d" input)
        ~expected:want
        (Machine.ext_out brick ~bridge:0 land 1))
    [ (0, 0); (1, 0); (2, 0); (3, 1) ]

let lut_and_of_two_external_inputs () =
  let config = Efpga.empty_config () in
  Efpga.set_lut config ~lut:0 ~truth:0x8888 ~inputs:[| 1; 2; 0; 0 |] ~registered:false;
  Efpga.route_ext config ~output:0 ~line:9;
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:2 config;
  for inputs = 0 to 3 do
    Machine.set_ext_in brick ~bridge:2 inputs;
    check_int
      (Printf.sprintf "inputs %d" inputs)
      ~expected:(if inputs = 3 then 1 else 0)
      (Machine.ext_out brick ~bridge:2)
  done

let registered_lut_output_follows_its_input_one_clock_later () =
  let config = Efpga.empty_config () in
  Efpga.set_lut config ~lut:0 ~truth:0x0002 ~inputs:[| 1; 0; 0; 0 |] ~registered:true;
  Efpga.route_ext config ~output:0 ~line:9;
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:1 config;
  Machine.set_ext_in brick ~bridge:1 1;
  check_int "the register still holds the old value" ~expected:0
    (Machine.ext_out brick ~bridge:1);
  Machine.step brick;
  check_int "the register takes the input on the clock" ~expected:1
    (Machine.ext_out brick ~bridge:1);
  Machine.set_ext_in brick ~bridge:1 0;
  check_int "the output holds until the next clock" ~expected:1 (Machine.ext_out brick ~bridge:1);
  Machine.step brick;
  check_int "the next clock takes the new input" ~expected:0 (Machine.ext_out brick ~bridge:1)

let lut_inputs_read_the_registered_value_of_other_luts () =
  let config = Efpga.empty_config () in
  Efpga.set_lut config ~lut:0 ~truth:0x0001 ~inputs:[| 1; 0; 0; 0 |] ~registered:false;
  Efpga.set_lut config ~lut:1 ~truth:0x0002 ~inputs:[| 9; 0; 0; 0 |] ~registered:false;
  Efpga.route_ext config ~output:0 ~line:10;
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:3 config;
  Machine.set_ext_in brick ~bridge:3 0;
  clocks brick 2;
  check_int "NOT of 0 is 1" ~expected:1 (Machine.ext_out brick ~bridge:3);
  Machine.set_ext_in brick ~bridge:3 1;
  check_int "LUT 1 still sees the register of LUT 0" ~expected:1 (Machine.ext_out brick ~bridge:3);
  Machine.step brick;
  check_int "one clock after the input changes" ~expected:0 (Machine.ext_out brick ~bridge:3)

let configuration_bits_follow_the_documented_layout () =
  let config = Efpga.empty_config () in
  Efpga.set_lut config ~lut:1 ~truth:0x8888 ~inputs:[| 1; 2; 3; 4 |] ~registered:true;
  Efpga.route_ext config ~output:0 ~line:9;
  Efpga.route_int config ~output:2 ~line:14;
  check_int "configuration length" ~expected:176 Efpga.cfg_bits;
  check "truth bit 3 of LUT 1" config.(36);
  check "truth bit 2 of LUT 1 is clear" (not config.(35));
  check_string "input 0 selects line 1" ~expected:"1000" (bits_text config 49 4);
  check_string "input 1 selects line 2" ~expected:"0100" (bits_text config 53 4);
  check "LUT 1 is registered" config.(65);
  check_string "external output 0 selects line 9" ~expected:"1001" (bits_text config 132 4);
  check_string "internal output 2 selects line 14" ~expected:"0111" (bits_text config 172 4)

let configuration_refuses_bad_indices () =
  let config = Efpga.empty_config () in
  check_refused "LUT 4" ~message:"LUT 4 is not one of 4" (fun () ->
      Efpga.set_lut config ~lut:4 ~truth:0 ~inputs:[| 0; 0; 0; 0 |] ~registered:false);
  check_refused "LUT -1" ~message:"LUT -1 is not one of 4" (fun () ->
      Efpga.set_lut config ~lut:(-1) ~truth:0 ~inputs:[| 0; 0; 0; 0 |] ~registered:false);
  check_refused "bus line 16 as a LUT input" ~message:"bus line 16 does not exist" (fun () ->
      Efpga.set_lut config ~lut:0 ~truth:0 ~inputs:[| 16; 0; 0; 0 |] ~registered:false);
  check_refused "bus line -1 as a LUT input" ~message:"bus line -1 does not exist" (fun () ->
      Efpga.set_lut config ~lut:0 ~truth:0 ~inputs:[| -1; 0; 0; 0 |] ~registered:false);
  check_refused "truth table 65536" ~message:"truth table 65536 does not fit in 16 bits" (fun () ->
      Efpga.set_lut config ~lut:0 ~truth:0x10000 ~inputs:[| 0; 0; 0; 0 |] ~registered:false);
  check_refused "truth table -1" ~message:"truth table -1 does not fit in 16 bits" (fun () ->
      Efpga.set_lut config ~lut:0 ~truth:(-1) ~inputs:[| 0; 0; 0; 0 |] ~registered:false);
  check_refused "external output 8" ~message:"external output 8 is not one of 8" (fun () ->
      Efpga.route_ext config ~output:8 ~line:0);
  check_refused "external output -1" ~message:"external output -1 is not one of 8" (fun () ->
      Efpga.route_ext config ~output:(-1) ~line:0);
  check_refused "bus line 16 in an external route" ~message:"bus line 16 does not exist" (fun () ->
      Efpga.route_ext config ~output:0 ~line:16);
  check_refused "bus line -1 in an external route" ~message:"bus line -1 does not exist" (fun () ->
      Efpga.route_ext config ~output:0 ~line:(-1));
  check_refused "internal output 3" ~message:"internal output 3 is not one of 3" (fun () ->
      Efpga.route_int config ~output:3 ~line:0);
  check_refused "internal output -1" ~message:"internal output -1 is not one of 3" (fun () ->
      Efpga.route_int config ~output:(-1) ~line:0);
  check_refused "bus line 16 in an internal route" ~message:"bus line 16 does not exist" (fun () ->
      Efpga.route_int config ~output:0 ~line:16)

let serial_client_writes_and_reads_in_three_clocks () =
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:1 (serial_config ());
  send_command brick ~bridge:1 (command ~write:true ~addr:5 ~data:0xBEEF);
  check_int "busy for the grant, the wait and the response" ~expected:3
    (wait_idle brick ~bridge:1);
  check_int "the write reaches the SRAM" ~expected:0xBEEF (Machine.sram brick ~bridge:1 ~word:5);
  send_command brick ~bridge:1 (command ~write:false ~addr:5 ~data:0);
  check_int "the read takes three clocks" ~expected:3 (wait_idle brick ~bridge:1);
  check_int "the read response is the word" ~expected:0xBEEF (read_response brick ~bridge:1)

let serial_go_held_high_starts_one_command () =
  let brick = brick_with [||] in
  Machine.load_config brick ~bridge:1 (serial_config ());
  send_command brick ~bridge:1 (command ~write:true ~addr:6 ~data:0x1234);
  Machine.set_ext_in brick ~bridge:1 go_in;
  let busy = ref 0 in
  for _i = 1 to 15 do
    if Machine.ext_out brick ~bridge:1 land 1 = 1 then incr busy;
    Machine.step brick
  done;
  check_int "go held high starts one command" ~expected:3 !busy;
  check_int "the write landed" ~expected:0x1234 (Machine.sram brick ~bridge:1 ~word:6)

let serial_client_waits_for_the_grant_when_the_cpu_wins () =
  (* After reset the round robin starts at client 0, so a CPU request beats the eFPGA when both ask
     in one clock. The serial command is issued at about clock 202, after 177 clocks of
     configuration and 24 clocks of shifting. Each delay puts the CPU's first load at a different
     clock, and the load is then stored, so the value it read is checked as well. *)
  let contended = ref false in
  for delay = 190 to 209 do
    let brick = brick_with [| dly delay; ld 1 32; st 1 40; jmp 3 |] in
    Machine.set_sram brick ~bridge:1 ~word:0 0x5678;
    Machine.set_sram brick ~bridge:1 ~word:1 0x1234;
    Machine.load_config brick ~bridge:1 (serial_config ());
    send_command brick ~bridge:1 (command ~write:true ~addr:5 ~data:0xBEEF);
    let busy = wait_idle brick ~bridge:1 in
    clocks brick 20;
    let name = Printf.sprintf "delay %d" delay in
    check_int (name ^ ": serial word") ~expected:0xBEEF (Machine.sram brick ~bridge:1 ~word:5);
    check_int (name ^ ": loaded low half") ~expected:0x5678 (Machine.sram brick ~bridge:1 ~word:16);
    check_int (name ^ ": loaded high half") ~expected:0x1234
      (Machine.sram brick ~bridge:1 ~word:17);
    if busy > 3 then contended := true
  done;
  check "some delay made the serial client wait for the grant" !contended

let configuration_after_a_trap_still_loads () =
  let brick = brick_with [| 0x8E00 |] in
  let config = Efpga.empty_config () in
  Efpga.route_ext config ~output:0 ~line:1;
  Machine.load_config brick ~bridge:0 config;
  check "halted by the trap" (Machine.halted brick);
  Machine.set_ext_in brick ~bridge:0 1;
  check_int "ext_out follows the configuration" ~expected:1 (Machine.ext_out brick ~bridge:0)

let tests =
  [
    ("brick CLI trace", cli_trace);
    ("brick CLI events", cli_events);
    ("brick CLI trap", cli_trap);
    ("brick CLI pins-in", cli_pins);
    ("brick CLI option refusals", cli_option_refusals);
    ("brick CLI number refusals", cli_number_refusals);
    ("brick CLI listing refusals", cli_listing_refusals);
    ("brick loads read each bridge", loads_read_the_word_of_each_bridge);
    ("brick stores land in the bridge words", stores_land_in_the_bridge_words);
    ("brick access holds EX for five clocks", an_access_holds_ex_for_five_clocks);
    ("brick trap halts on the third clock", trap_halts_the_brick_on_the_third_clock);
    ("brick configuration loads after a trap", configuration_loads_after_a_trap);
    ("brick without a configuration drives nothing", brick_without_a_configuration_drives_nothing);
    ("brick settling keeps the events", settling_keeps_the_events_of_the_clock);
    ("brick CPU matches the plain netlist", cpu_matches_the_plain_netlist);
    ("eTPU default job", etpu_default_job);
    ("eTPU stream counts", etpu_stream_counts);
    ("eTPU ports run on their bridges", etpu_ports_run_on_the_bridges_the_grid_wires);
    ("eTPU job addresses wrap", etpu_job_addresses_wrap_modulo_64);
    ("eTPU start is edge triggered", etpu_start_is_edge_triggered);
    ("LUT output starts an eTPU job", a_fabric_lut_output_starts_an_etpu_job);
    ("eTPU jobs need their control bits", etpu_jobs_need_their_control_bits);
    ("CPU and job share bridge 0", cpu_and_job_share_bridge_zero);
    ("CPU runs the job testbench", cpu_runs_the_job_testbench);
    ("LUT truth table index", lut_truth_table_index_is_in0_plus_two_in1);
    ("LUT AND of two inputs", lut_and_of_two_external_inputs);
    ("registered LUT follows its input", registered_lut_output_follows_its_input_one_clock_later);
    ("LUT inputs read other LUTs", lut_inputs_read_the_registered_value_of_other_luts);
    ("configuration bits follow the layout", configuration_bits_follow_the_documented_layout);
    ("configuration refuses bad indices", configuration_refuses_bad_indices);
    ("serial client writes and reads", serial_client_writes_and_reads_in_three_clocks);
    ("serial go held starts one command", serial_go_held_high_starts_one_command);
    ("serial client waits for the grant", serial_client_waits_for_the_grant_when_the_cpu_wins);
    ("configuration after a trap still loads", configuration_after_a_trap_still_loads);
  ]
