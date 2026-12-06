(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let fail behavior detail =
  Printf.eprintf "FAIL: %s: %s\n" behavior detail;
  exit 1

let check_output behavior target source expected_fragments =
  match Transpiler.transpile target source with
  | Error error -> fail behavior (Transpiler.format_error error)
  | Ok output ->
      List.iter
        (fun fragment ->

          let output_length = String.length output in
          let fragment_length = String.length fragment in
          let found = ref false in
          for start = 0 to output_length - fragment_length do
            if String.sub output start fragment_length = fragment then found := true
          done;
          if not !found then fail behavior (Printf.sprintf "missing fragment %S" fragment))
        expected_fragments

let check_error behavior target source expected_message =
  match Transpiler.transpile target source with
  | Ok _ -> fail behavior "unsupported RTL should return an error"
  | Error error ->
      if not (String.equal error.Transpiler.error_message expected_message) then
        fail behavior
          (Printf.sprintf "expected error %S but got %S" expected_message error.Transpiler.error_message)

let test_veryl_combinational_module () =
  let source =
    "module and_gate (input logic a, input logic b, output logic y);\n"
    ^ "assign y = a & b;\nendmodule\n"
  in
  check_output "Veryl combinational module" Transpiler.Veryl source
    [ "module and_gate"; "a: input logic"; "assign y = (a & b);" ]

let test_spade_boolean_operators () =
  let module_source name operation expected =
    "module " ^ name ^ " (input logic a, input logic b, output logic y);\n"
    ^ "assign y = " ^ operation ^ ";\nendmodule\n", expected
  in
  let cases =
    [ module_source "and_gate" "a & b" "(a && b)";
      module_source "or_gate" "a | b" "(a || b)";
      module_source "xor_gate" "a ^ b" "(a != b)";
      module_source "not_gate" "~a" "!a" ]
  in
  List.iter
    (fun (source, expected) ->
      check_output "Spade boolean operator lowering" Transpiler.Spade source
        [ "entity "; "a: bool"; expected; "    y" ])
    cases

let test_spade_rejects_vector_ports () =
  let source =
    "module vector_gate (input logic [1:0] a, output logic y);\n"
    ^ "assign y = a[0];\nendmodule\n"
  in
  check_error "Spade vector port rejection" Transpiler.Spade source
    "Spade lowering currently supports only one-bit ports"

let test_rejects_signed_ports () =
  let source =
    "module signed_input (input logic signed [3:0] a, output logic y);\n"
    ^ "assign y = a[0];\nendmodule\n"
  in
  check_error "Veryl signed port rejection" Transpiler.Veryl source
    "signed port a is not supported by the Veryl emitter";
  check_error "Spade signed port rejection" Transpiler.Spade source
    "signed port \"a\" requires explicit arithmetic lowering"

let test_unsupported_sequential_module () =
  let source =
    "module registered (input logic clk, input logic d, output logic q);\n"
    ^ "always_ff @(posedge clk) q <= d;\nendmodule\n"
  in
  check_error "unsupported sequential process" Transpiler.Veryl source
    "unsupported module item \"always_ff\""


let () =
  test_veryl_combinational_module ();
  test_spade_boolean_operators ();
  test_spade_rejects_vector_ports ();
  test_rejects_signed_ports ();
  test_unsupported_sequential_module ()
