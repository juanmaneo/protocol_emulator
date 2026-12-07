(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let fail behavior detail =
  Printf.eprintf "FAIL: %s: %s\n" behavior detail;
  exit 1

let contains output fragment =
  let output_length = String.length output in
  let fragment_length = String.length fragment in
  let found = ref false in
  for start = 0 to output_length - fragment_length do
    if String.sub output start fragment_length = fragment then found := true
  done;
  !found

let check_output ?(absent_fragments = []) behavior target source expected_fragments =
  match Transpiler.transpile target source with
  | Error error -> fail behavior (Transpiler.format_error error)
  | Ok output ->
      List.iter
        (fun fragment ->
          if not (contains output fragment) then
            fail behavior (Printf.sprintf "missing fragment %S in:\n%s" fragment output))
        expected_fragments;
      List.iter
        (fun fragment ->
          if contains output fragment then
            fail behavior (Printf.sprintf "unexpected fragment %S in:\n%s" fragment output))
        absent_fragments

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

let test_spade_vector_select () =
  let source =
    "module vector_gate (input logic [1:0] a, output logic y);\n"
    ^ "assign y = a[0];\nendmodule\n"
  in
  check_output "Spade vector select" Transpiler.Spade source
    [ "a: uint<2>"; "((a / 1u2) % 2u2 != 0u2)" ]

let test_spade_alu_lowering () =
  let source =
    "module alu_slice (input logic [2:0] fn, input logic [3:0] r, "
    ^ "input logic [3:0] s, input logic cin, output logic [3:0] f, "
    ^ "output logic cout);\n"
    ^ "logic [3:0] s_inv;\nlogic [4:0] sum;\n"
    ^ "assign s_inv = (fn == 3'd2) ? ~s : s;\n"
    ^ "assign sum = {1'b0, r} + {1'b0, s_inv} + {4'b0, cin};\n"
    ^ "assign f = sum[3:0];\nassign cout = sum[4];\nendmodule\n"
  in
  (* The three-operand sum is 6 bits wide in Spade. Truncating it to the declared 5 bits would
     leave bit 5 unread in the generated SV (a Verilator UNUSEDSIGNAL warning), so the signal
     keeps all 6 bits and the selects read the bits SV reads. *)
  check_output "Spade ALU vector lowering" Transpiler.Spade source
    ~absent_fragments:[ "let sum: uint<5>"; "trunc((" ]
    [ "alu_fn: uint<3>"; "r: uint<4>";
      "let sum: uint<6> = ((r + s_inv) + if cin { 1 } else { 0 });";
      "let f: uint<4> = trunc(sum);";
      "let cout: bool = ((sum / 16u6) % 2u6 != 0u6);" ]

let test_spade_wide_sum_reads () =
  let source =
    "module wide_sum (input logic [3:0] a, input logic [3:0] b, input logic c, "
    ^ "output logic [4:0] y, output logic top);\n"
    ^ "logic [4:0] sum;\n"
    ^ "assign sum = {1'b0, a} + {1'b0, b} + {4'b0, c};\n"
    ^ "assign y = sum;\nassign top = sum[4];\nendmodule\n"
  in
  check_output "Spade wide sum reads" Transpiler.Spade source
    [ "let sum: uint<6> = ((a + b) + if c { 1 } else { 0 });";
      "let y: uint<5> = trunc(sum);";
      "let top: bool = ((sum / 16u6) % 2u6 != 0u6);" ];
  let two_operand_source =
    "module carry_sum (input logic [3:0] a, input logic [3:0] b, output logic [4:0] y);\n"
    ^ "logic [4:0] sum;\nassign sum = {1'b0, a} + {1'b0, b};\nassign y = sum;\nendmodule\n"
  in
  check_output "Spade two-operand sum keeps its declared width" Transpiler.Spade
    two_operand_source ~absent_fragments:[ "trunc(" ]
    [ "let sum: uint<5> = (a + b);"; "let y: uint<5> = sum;" ]

let test_spade_part_select_bounds () =
  let mismatched_width =
    "module part_select (input logic [7:0] a, output logic [2:0] y);\n"
    ^ "assign y = a[3:0];\nendmodule\n"
  in
  check_error "Spade part-select width validation" Transpiler.Spade mismatched_width
    "Spade part-select width 4 does not match expected width 3";
  let unsupported_start =
    "module indexed_part_select (input logic [7:0] a, output logic [2:0] y);\n"
    ^ "assign y = a[1 +: 3];\nendmodule\n"
  in
  check_error "Spade indexed part-select rejection" Transpiler.Spade unsupported_start
    "Spade lowering currently supports only part-selects starting at bit zero"

let test_spade_rejects_unlowered_operators () =
  let source =
    "module multiply (input logic [3:0] a, input logic [3:0] b, "
    ^ "output logic [3:0] y);\nassign y = a * b;\nendmodule\n"
  in
  check_error "Spade unsupported multiplication" Transpiler.Spade source
    "binary operator \"*\" is not supported by the Spade emitter"

let test_spade_rejects_oversized_literals () =
  let source =
    "module oversized_literal (output logic [3:0] y);\n"
    ^ "assign y = 4'd16;\nendmodule\n"
  in
  check_error "Spade sized literal range check" Transpiler.Spade source
    "sized literal value does not fit its width: \"4'd16\""

let test_spade_rejects_unsized_literals () =
  let source =
    "module unsized (input logic [1:0] a, output logic y);\n"
    ^ "assign y = a == 2;\nendmodule\n"
  in
  check_error "Spade unsized literal rejection" Transpiler.Spade source
    "unsized integer literal \"2\" is not supported; use a sized literal"

let test_spade_rejects_narrow_literals () =
  let source =
    "module narrow (input logic [3:0] a, output logic [3:0] y);\n"
    ^ "assign y = a & 1'b1;\nendmodule\n"
  in
  check_error "Spade narrow literal rejection" Transpiler.Spade source
    "sized literal \"1'b1\" of width 1 is narrower than its context (4 bits)"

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
  test_spade_vector_select ();
  test_spade_alu_lowering ();
  test_spade_wide_sum_reads ();
  test_spade_part_select_bounds ();
  test_spade_rejects_unlowered_operators ();
  test_spade_rejects_oversized_literals ();
  test_spade_rejects_unsized_literals ();
  test_spade_rejects_narrow_literals ();
  test_rejects_signed_ports ();
  test_unsupported_sequential_module ()
