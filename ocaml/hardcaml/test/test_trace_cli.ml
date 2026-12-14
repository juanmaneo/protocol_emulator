(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Malformed/changed traces must fail through the same CLI used by the runner. *)
open Testkit

let cli = Sys.getenv "HARDCAML_TRACE_CLI"
let reset =
  "1 0 00000000 0 000000 0000000000000000 00000000000000000000000000000000 \
   0000 0000 0000 00000000 000000 0 000000 0000000000000000 xxxxxxxx \
   00000000000000000000000000000000 0000 0000\n"

let refused name text message =
  with_temp_file ".trace" text (fun path ->
      expect_cli cli name ~status:1 ~stdout:"" ~stderr:("brick_trace: " ^ message ^ "\n")
        [ "replay"; path ])

let change index value =
  let fields = String.split_on_char ' ' (String.trim reset) |> Array.of_list in
  fields.(index) <- value;
  String.concat " " (Array.to_list fields) ^ "\nEND\n"

let () =
  run [
    ("known reset with unknown unmodelled links", (fun () ->
       with_temp_file ".trace" (reset ^ "END\n") (fun path ->
           expect_cli cli "reset" ~status:0
             ~stdout:(Printf.sprintf "PASS replay %s: 1 cycles, 8 public fields per cycle\n" path)
             ~stderr:"" [ "replay"; path ])));
    ("known output divergence", (fun () ->
       refused "pins" (change 10 "00000001")
         "cycle 1 field pins_out: RTL=00000001 Hardcaml=00000000"));
    ("unknown output is not a wildcard", (fun () ->
       refused "unknown" (change 10 "0000000x")
         "cycle 1 field pins_out: RTL unknown 0000000x (two-state replay refused)"));
    ("unknown input refused", (fun () ->
       refused "input" (change 2 "0000000z")
         "cycle 1 field pins_in: RTL unknown 0000000z (two-state replay refused)"));
    ("inactive input lane refused", (fun () ->
       refused "lane" (change 7 "0010") "cycle 1 field cfg_shift: inactive RTL lanes are nonzero"));
    ("inactive output lane differs", (fun () ->
       refused "output lane" (change 17 "0010")
         "cycle 1 field etpu_busy: RTL=0010 Hardcaml=0000"));
    ("truncated trace", (fun () -> refused "truncated" reset "cycle 2: missing END marker"));
    ("empty trace", (fun () -> refused "empty" "END\n" "empty trace"));
    ("extra trace data", (fun () ->
       refused "extra" (reset ^ "END\nEND\n") "data after END marker"));
    ("missing fields", (fun () ->
       refused "fields" "1 0\nEND\n" "cycle 1: expected 19 fields, got 2"));
    ("noncontiguous cycle", (fun () ->
       refused "cycle" (change 0 "2") "cycle 1: noncontiguous cycle \"2\""));
    ("malformed width", (fun () ->
       refused "width" (change 10 "0") "cycle 1 field pins_out: expected width 8"));
    ("malformed bits", (fun () ->
       refused "bits" (change 10 "0000000q") "cycle 1 field pins_out: invalid bits \"0000000q\""));
    ("missing trace", (fun () ->
       expect_cli cli "missing" ~status:1 ~stdout:""
         ~stderr:"brick_trace: /no-such-hardcaml-trace: No such file or directory\n"
         [ "replay"; "/no-such-hardcaml-trace" ]));
    ("inactive stress trace", (fun () ->
       with_temp_file ".trace" (reset ^ "END\n") (fun path ->
           expect_cli cli "inactive stress" ~status:1 ~stdout:""
             ~stderr:"brick_trace: insufficient stress activity: done=0 busy=0 serial=0 trap=false outputs=0\n"
             [ "stress"; path ])));
    ("invalid command", (fun () ->
       expect_cli cli "usage" ~status:1 ~stdout:""
         ~stderr:"brick_trace: usage: brick_trace (replay TRACE | stress TRACE | stimulus SEED OUTPUT)\n" []));
  ]
