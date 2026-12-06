(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Ast

exception Unsupported of string

let rec expression = function
  | Literal text | Name text -> text
  | Unary (operator, operand) -> operator ^ expression operand
  | Binary (operator, left, right) ->
      "(" ^ expression left ^ " " ^ operator ^ " " ^ expression right ^ ")"
  | Conditional (condition, consequent, alternative) ->
      "if (" ^ expression condition ^ ") ? " ^ expression consequent ^ " : "
      ^ expression alternative
  | Concatenation elements ->
      "{" ^ String.concat ", " (List.map expression elements) ^ "}"
  | Select (value, index) -> expression value ^ "[" ^ expression index ^ "]"
  | Part_select (value, start, operator, width) ->
      expression value ^ "[" ^ expression start ^ " " ^ operator ^ " "
      ^ expression width ^ "]"

let logic_type width = if width = 1 then "logic" else Printf.sprintf "logic<%d>" width

let port (port : Ast.port) =
  if port.port_signed then
    raise
      (Unsupported
         (Printf.sprintf "signed port %s is not supported by the Veryl emitter" port.port_name));
  let direction =
    match port.port_direction with
    | Input -> "input"
    | Output -> "output"
    | Inout -> "inout"
  in
  Printf.sprintf "    %s: %s %s," port.port_name direction (logic_type port.port_width)

let signal (signal : Ast.signal) =
  if signal.signal_signed then
    raise
      (Unsupported
         (Printf.sprintf "signed signal %s is not supported by the Veryl emitter" signal.signal_name));
  Printf.sprintf "    var %s: %s;" signal.signal_name
    (logic_type signal.signal_width)

let assignment (assignment : Ast.assignment) =
  Printf.sprintf "    assign %s = %s;" assignment.destination
    (expression assignment.value)

let emit (module_ : Ast.module_) =
  let output = Buffer.create 512 in
  Buffer.add_string output (Printf.sprintf "module %s (\n" module_.module_name);
  List.iter (fun item -> Buffer.add_string output (port item ^ "\n")) module_.ports;
  Buffer.add_string output ") {\n";
  List.iter (fun item -> Buffer.add_string output (signal item ^ "\n")) module_.signals;
  if module_.signals <> [] && module_.assignments <> [] then Buffer.add_char output '\n';
  List.iter
    (fun item -> Buffer.add_string output (assignment item ^ "\n"))
    module_.assignments;
  Buffer.add_string output "}\n";
  Buffer.contents output
