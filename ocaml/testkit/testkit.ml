(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Provides the harness shared by the OCaml test executables. It holds named checks that count their
   failures, and runs of the built command-line executable. *)

(* Counts failed checks across the whole run, so [run] can report all of them before it exits. *)
let failures = ref 0

(* Records a failure and prints its name and detail. Checks keep going after a failure, so one run
   reports every mismatch rather than only the first. *)
let fail name detail =
  incr failures;
  Printf.printf "FAIL: %s: %s\n" name detail

(* Records a failure named [name] when [condition] is false. The name locates the check in a long
   run, since the condition alone does not say which check failed. *)
let check name condition = if not condition then fail name "condition is false"

(* Records a failure when [actual] differs from [expected], printing both in hex. Hex is the form
   docs/isa.md uses for words and pins, so the values can be compared against the specification. *)
let check_int name ~expected actual =
  if expected <> actual then fail name (Printf.sprintf "expected 0x%X, got 0x%X" expected actual)

(* Records a failure when [actual] differs from [expected], printing both quoted. Quoting shows
   trailing spaces and newlines, which a plain print would hide. *)
let check_string name ~expected actual =
  if expected <> actual then fail name (Printf.sprintf "expected %S, got %S" expected actual)

(* Records a failure when [actual] differs from [expected]. The carry is an option because logic
   operations do not set it, so None is a valid value to check. *)
let check_opt_bool name ~expected actual =
  let show = function None -> "None" | Some b -> Printf.sprintf "Some %b" b in
  if expected <> actual then
    fail name (Printf.sprintf "expected %s, got %s" (show expected) (show actual))

(* Checks that calling [f] raises Invalid_argument. Other exceptions escape the match, so they stop
   the run instead of passing. *)
let rejects name f =
  match f () with
  | _ -> fail name "no Invalid_argument"
  | exception Invalid_argument _ -> ()

(* Runs every test group, then exits with status 1 if any check failed. The exit status is what
   dune reads to fail the test rule. *)
let run tests =
  List.iter (fun (_, test) -> test ()) tests;
  if !failures > 0 then begin
    Printf.printf "%d check(s) failed\n" !failures;
    exit 1
  end
  else Printf.printf "all %d test groups passed\n" (List.length tests)

(* The command-line helpers take the path of the built executable from the caller, because dune
   passes it to each test through an environment variable. *)

(* Captures all three results of a command-line run, because the specification fixes the exit
   status and both output streams. *)
type outcome = { status : int; stdout : string; stderr : string }

(* Reads the whole file at [path]. Captured output is small, so one read is enough. *)
let read_all path = In_channel.with_open_bin path In_channel.input_all

(* Writes [contents] to a temporary file and passes its path to [f]. The removal runs even when
   [f] raises, so a failing test does not leave files in the temporary directory. *)
let with_temp_file suffix contents f =
  let path = Filename.temp_file "protocol_emulator" suffix in
  Fun.protect
    ~finally:(fun () -> Sys.remove path)
    (fun () ->
      Out_channel.with_open_bin path (fun oc -> output_string oc contents);
      f path)

(* Runs [exe] with [args] and returns its status and output. Output goes through temporary files,
   because Sys.command has no pipe without the Unix library. Both files are removed afterwards. *)
let run_cli exe args =
  let stdout_path = Filename.temp_file "protocol_emulator" ".out" in
  let stderr_path = Filename.temp_file "protocol_emulator" ".err" in
  Fun.protect
    ~finally:(fun () ->
      Sys.remove stdout_path;
      Sys.remove stderr_path)
    (fun () ->
      let command = Filename.quote_command exe ~stdout:stdout_path ~stderr:stderr_path args in
      let status = Sys.command command in
      { status; stdout = read_all stdout_path; stderr = read_all stderr_path })

(* Runs [exe] with [args] and checks its status, stdout and stderr against the expected values.
   Each check is prefixed with [name], so the failing test is identified in the output. *)
let expect_cli exe name ~status ~stdout ~stderr args =
  let got = run_cli exe args in
  check_int (name ^ ": status") ~expected:status got.status;
  check_string (name ^ ": stdout") ~expected:stdout got.stdout;
  check_string (name ^ ": stderr") ~expected:stderr got.stderr

(* Joins [lines] with newlines, the form the trace is printed in. Every line ends with a newline,
   the last one included, as the executable prints it. *)
let trace lines = String.concat "" (List.map (fun line -> line ^ "\n") lines)
