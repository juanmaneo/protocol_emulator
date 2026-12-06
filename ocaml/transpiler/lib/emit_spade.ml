(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Ast

exception Unsupported of string

let rec expression = function
  | Literal "'0" | Literal "1'b0" -> "false"
  | Literal "'1" | Literal "1'b1" -> "true"
  | Literal text ->
      raise (Unsupported (Printf.sprintf "sized literal %S is not supported yet" text))
  | Name name when String.contains name ':' ->
      raise (Unsupported (Printf.sprintf "qualified reference %S is not supported yet" name))
  | Name name -> name
  | Unary ("!", operand) | Unary ("~", operand) -> "!" ^ expression operand
  | Unary (operator, _) ->
      raise (Unsupported (Printf.sprintf "unary operator %S is not supported yet" operator))
  | Binary (operator, left, right) ->
      let spade_operator =
        match operator with
        | "&" -> "&&"
        | "|" -> "||"
        | "^" -> "!="
        | "===" -> "=="
        | "!==" -> "!="
        | "&&" | "||" | "==" | "!=" -> operator
        | _ ->
            raise
              (Unsupported
                 (Printf.sprintf "binary operator %S is not supported for boolean expressions" operator))
      in
      "(" ^ expression left ^ " " ^ spade_operator ^ " " ^ expression right ^ ")"
  | Conditional (condition, consequent, alternative) ->
      "if " ^ expression condition ^ " { " ^ expression consequent ^ " } else { "
      ^ expression alternative ^ " }"
  | Concatenation _ -> raise (Unsupported "concatenation is not supported yet")
  | Select _ -> raise (Unsupported "bit selects are not supported for boolean expressions")
  | Part_select _ -> raise (Unsupported "part-selects are not supported yet")

let data_type (signal : Ast.signal) =
  if signal.signal_width = 1 then "bool"
  else raise (Unsupported "Spade lowering currently supports only one-bit signals")

let port_type (port : Ast.port) =
  if port.port_width = 1 then "bool"
  else raise (Unsupported "Spade lowering currently supports only one-bit ports")

let type_of_destination (module_ : Ast.module_) destination =
  match List.find_opt (fun (item : Ast.signal) -> item.signal_name = destination) module_.signals with
  | Some signal -> data_type signal
  | None ->
      (match List.find_opt (fun (item : Ast.port) -> item.port_name = destination) module_.ports with
      | Some port -> port_type port
      | None -> raise (Unsupported (Printf.sprintf "unknown assignment target %S" destination)))

let emit (module_ : Ast.module_) =
  List.iter
    (fun (port : Ast.port) ->
      if port.port_direction = Inout then
        raise (Unsupported "inout ports have no native Spade equivalent");
      if port.port_signed then
        raise
          (Unsupported
             (Printf.sprintf "signed port %S requires explicit arithmetic lowering" port.port_name)))
    module_.ports;
  List.iter
    (fun (signal : Ast.signal) ->
      if signal.signal_signed then
        raise
          (Unsupported
             (Printf.sprintf "signed signal %S requires explicit arithmetic lowering" signal.signal_name)))
    module_.signals;
  let inputs =
    List.filter (fun (port : Ast.port) -> port.port_direction = Input) module_.ports
  in
  let outputs =
    List.filter (fun (port : Ast.port) -> port.port_direction = Output) module_.ports
  in
  if outputs = [] then raise (Unsupported "an entity must have at least one output");
  let output_type =
    match outputs with
    | [ output ] -> port_type output
    | items -> "(" ^ String.concat ", " (List.map port_type items) ^ ")"
  in
  let output = Buffer.create 512 in
  Buffer.add_string output (Printf.sprintf "entity %s(\n" module_.module_name);
  List.iteri
    (fun index (item : Ast.port) ->
      let comma = if index + 1 = List.length inputs then "" else "," in
      Buffer.add_string output
        (Printf.sprintf "    %s: %s%s\n" item.port_name (port_type item) comma))
    inputs;
  Buffer.add_string output (Printf.sprintf ") -> %s {\n" output_type);
  List.iter
    (fun (assignment : Ast.assignment) ->
      let destination_type = type_of_destination module_ assignment.destination in
      Buffer.add_string output
        (Printf.sprintf "    let %s: %s = %s;\n" assignment.destination destination_type
           (expression assignment.value)))
    module_.assignments;
  let return_value =
    match outputs with
    | [ item ] -> item.port_name
    | items ->
        "(" ^ String.concat ", " (List.map (fun (item : Ast.port) -> item.port_name) items) ^ ")"
  in
  Buffer.add_string output (Printf.sprintf "    %s\n}\n" return_value);
  Buffer.contents output
