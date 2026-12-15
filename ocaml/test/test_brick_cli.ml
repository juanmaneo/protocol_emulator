(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Testkit

let cli = Sys.getenv "PROTOCOL_EMULATOR_CLI"
let expect name ~status ~stdout ~stderr args =
  expect_cli cli name ~status ~stdout ~stderr ("--brick" :: args)

let usage () =
  let stderr =
    "protocol_emulator: usage: protocol_emulator --brick [--events] <program.hex> <cycles> [pins-in hex]\n"
  in
  List.iter
    (fun args -> expect "brick argument count" ~status:1 ~stdout:"" ~stderr args)
    [ []; [ "file" ]; [ "file"; "1"; "00"; "extra" ] ]

let pins_and_zero_cycles () =
  with_temp_file ".hex" "A400\n9400\n" (fun path ->
      expect "brick IN/OUT with supplied pins" ~status:0 ~stderr:""
        ~stdout:(trace [ "1 01 00"; "2 02 00"; "3 03 00"; "4 04 00"; "5 05 A5"; "6 06 A5" ])
        [ path; "6"; "a5" ];
      expect "brick events with supplied pins" ~status:0 ~stderr:"" ~stdout:"out A5\n"
        [ "--events"; path; "6"; "0xA5" ];
      expect "zero brick cycles have no trace" ~status:0 ~stderr:"" ~stdout:"" [ path; "0" ];
      expect "zero brick cycles have no events" ~status:0 ~stderr:"" ~stdout:""
        [ "--events"; path; "0" ])

let argument_errors () =
  with_temp_file ".hex" "E000\n" (fun path ->
      List.iter
        (fun cycles -> expect "brick invalid cycle count" ~status:1 ~stdout:""
            ~stderr:(Printf.sprintf "protocol_emulator: bad cycle count %S\n" cycles)
            [ path; cycles ])
        [ "bad"; "-1"; "1_0"; "" ];
      List.iter
        (fun pins -> expect "brick invalid pin value" ~status:1 ~stdout:""
            ~stderr:(Printf.sprintf "protocol_emulator: bad pins-in value %S\n" pins)
            [ path; "1"; pins ])
        [ "100"; "zz"; "0x" ];
      expect "cycle error precedes pin error" ~status:1 ~stdout:""
        ~stderr:"protocol_emulator: bad cycle count \"bad\"\n" [ path; "bad"; "zz" ]);
  with_temp_file ".hex" "E000\nxyz\n" (fun path ->
      expect "listing error precedes invalid arguments" ~status:1 ~stdout:""
        ~stderr:(Printf.sprintf "protocol_emulator: %s:2: bad word \"xyz\"\n" path)
        [ path; "bad"; "zz" ]);
  let missing = "/nonexistent/protocol_emulator/brick.hex" in
  let outcome = run_cli cli [ "--brick"; missing; "1" ] in
  check_int "missing brick file exits unsuccessfully" ~expected:1 outcome.status;
  check_string "missing brick file prints no trace" ~expected:"" outcome.stdout;
  check "missing brick file retains its I/O diagnostic"
    (String.starts_with ~prefix:("protocol_emulator: cannot read " ^ missing ^ ":") outcome.stderr)

let memory_and_trap_events () =
  with_temp_file ".hex" "C25A\nF900\nF200\n9400\n8E00\n" (fun path ->
      expect "brick events retain store, load, output and precise trap order" ~status:1
        ~stdout:(trace [ "st 00 0000005A"; "ld 00 0000005A"; "out 5A"; "trap 04 8E00" ])
        ~stderr:"protocol_emulator: illegal instruction 0x8E00 at pc 0x04\n"
        [ "--events"; path; "40" ]);
  with_temp_file ".hex" "C25A\n9200\nF220\n8E00\n" (fun path ->
      expect "same-cycle output precedes an invalid-address load event" ~status:1
        ~stdout:(trace [ "out 5A"; "ld 20 00000000"; "trap 03 8E00" ])
        ~stderr:"protocol_emulator: illegal instruction 0x8E00 at pc 0x03\n"
        [ "--events"; path; "12" ])

let trap_trace () =
  List.iter
    (fun illegal ->
      with_temp_file ".hex" (Printf.sprintf "%04X\n" illegal) (fun path ->
          expect "brick trace stops before the trapping clock" ~status:1
            ~stdout:(trace [ "1 01 00"; "2 02 00" ])
            ~stderr:(Printf.sprintf "protocol_emulator: illegal instruction 0x%04X at pc 0x00\n" illegal)
            [ path; "10" ]))
    [ 0x8E00; 0xF080 ]

let () = run
    [ ("brick CLI usage", usage);
      ("brick CLI pins and zero cycles", pins_and_zero_cycles);
      ("brick CLI errors and precedence", argument_errors);
      ("brick CLI memory/trap events", memory_and_trap_events);
      ("brick CLI precise trap trace", trap_trace) ]
