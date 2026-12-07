(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Ast

exception Unsupported of string

let unsupported message = raise (Unsupported message)

let spade_name name = if String.equal name "fn" then "alu_fn" else name

let alu_constant = function
  | "pe_pkg::ALU_ADD" -> Some 0
  | "pe_pkg::ALU_ADC" -> Some 1
  | "pe_pkg::ALU_SUB" -> Some 2
  | "pe_pkg::ALU_SBC" -> Some 3
  | "pe_pkg::ALU_AND" -> Some 4
  | "pe_pkg::ALU_OR" -> Some 5
  | "pe_pkg::ALU_XOR" -> Some 6
  | "pe_pkg::ALU_ANDN" -> Some 7
  | _ -> None

let split_sized_literal text =
  match String.index_opt text '\'' with
  | None -> None
  | Some quote_index when quote_index + 2 < String.length text ->
      let width_text = String.sub text 0 quote_index in
      let width =
        try int_of_string width_text
        with Failure _ -> unsupported (Printf.sprintf "unsupported sized literal %S" text)
      in
      let radix = Char.lowercase_ascii text.[quote_index + 1] in
      let digits =
        String.sub text (quote_index + 2) (String.length text - quote_index - 2)
      in
      let prefix =
        match radix with
        | 'b' -> "0b"
        | 'd' -> ""
        | 'h' -> "0x"
        | 'o' -> "0o"
        | _ -> unsupported (Printf.sprintf "unsupported sized literal %S" text)
      in
      if width < 1 || width > 30 then
        unsupported (Printf.sprintf "sized literal width must be between 1 and 30 bits: %S" text);
      let value =
        try int_of_string (prefix ^ digits)
        with Failure _ -> unsupported (Printf.sprintf "unsupported sized literal %S" text)
      in
      if value < 0 || value >= 1 lsl width then
        unsupported (Printf.sprintf "sized literal value does not fit its width: %S" text);
      Some (width, value)
  | Some _ -> unsupported (Printf.sprintf "unsupported sized literal %S" text)

let literal_width text =
  match text with
  | "'0" | "'1" -> 1
  | _ ->
      (match split_sized_literal text with
      | Some (width, _) -> width
      | None ->
          unsupported
            (Printf.sprintf "unsized integer literal %S is not supported; use a sized literal" text))

let width_of_name (module_ : Ast.module_) name =
  match alu_constant name with
  | Some _ -> 3
  | None ->
      (match List.find_opt (fun (signal : Ast.signal) -> signal.signal_name = name) module_.signals with
      | Some signal -> signal.signal_width
      | None ->
          (match List.find_opt (fun (port : Ast.port) -> port.port_name = name) module_.ports with
          | Some port -> port.port_width
          | None -> unsupported (Printf.sprintf "unknown signal %S" name)))

let constant_integer = function
  | Literal text ->
      (match split_sized_literal text with
      | Some (_, value) -> value
      | None ->
          (try int_of_string text
           with Failure _ -> unsupported "bit index must be a constant integer"))
  | Name _ | Unary _ | Binary _ | Conditional _ | Concatenation _ | Select _ | Part_select _ ->
      unsupported "bit index must be a constant integer"

let rec width_of_expression (module_ : Ast.module_) = function
  | Literal text -> literal_width text
  | Name name -> width_of_name module_ name
  | Unary (_, operand) -> width_of_expression module_ operand
  | Binary (operator, left, right) ->
      if List.mem operator [ "=="; "!="; "<"; ">"; "<="; ">="; "&&"; "||" ] then 1
      else max (width_of_expression module_ left) (width_of_expression module_ right)
  | Conditional (_, consequent, alternative) ->
      max (width_of_expression module_ consequent) (width_of_expression module_ alternative)
  | Concatenation elements ->
      List.fold_left (fun total item -> total + width_of_expression module_ item) 0 elements
  | Select _ -> 1
  | Part_select (_, high, ":", low) ->
      let high_value = constant_integer high in
      let low_value = constant_integer low in
      if high_value < low_value then unsupported "part-select high bound is below its low bound";
      high_value - low_value + 1
  | Part_select (_, _, "+:", width) ->
      let selected_width = constant_integer width in
      if selected_width < 1 then unsupported "part-select width must be positive";
      selected_width
  | Part_select _ -> unsupported "part-select bounds must be constant integers"

let literal_value text =
  match split_sized_literal text with
  | Some (_, value) -> value
  | None -> unsupported (Printf.sprintf "expected a sized literal, found %S" text)

let uint_literal value width = Printf.sprintf "%du%d" value width

let data_type width = if width = 1 then "bool" else Printf.sprintf "uint<%d>" width

let port_type (port : Ast.port) =
  if port.port_signed then
    unsupported (Printf.sprintf "signed port %S requires explicit arithmetic lowering" port.port_name);
  data_type port.port_width


let effective_arithmetic_width (module_ : Ast.module_) = function
  | Concatenation [ Literal prefix; value ] when literal_value prefix = 0 ->
      let value_width = width_of_expression module_ value in
      if value_width = 1 then width_of_expression module_ (Concatenation [ Literal prefix; value ])
      else value_width
  | (Literal _ | Name _ | Unary _ | Binary _ | Conditional _ | Concatenation _ | Select _ | Part_select _) as value ->
      width_of_expression module_ value

let is_arithmetic operator = operator = "+" || operator = "-"

(* Spade's + and - return one bit more than their operands. *)
let natural_arithmetic_width (module_ : Ast.module_) left right =
  max (effective_arithmetic_width module_ left) (effective_arithmetic_width module_ right) + 1

(* The Spade width of a name. SV truncates a sum to its destination, and so would a Spade trunc,
   but then the dropped carry bit is never read in the SV that Spade generates, which Verilator
   -Wall reports as UNUSEDSIGNAL. Spade's wrapping +. truncates the same way internally. So an
   internal signal assigned a sum keeps the sum's full width, and each read narrows it to the
   bits SV would see: bit and part-selects index the wide value, and a whole read truncates. *)
let spade_signal_width (module_ : Ast.module_) name =
  let declared_width = width_of_name module_ name in
  if not (List.exists (fun (signal : Ast.signal) -> signal.signal_name = name) module_.signals)
  then declared_width
  else
    match
      List.find_opt
        (fun (assignment : Ast.assignment) -> assignment.destination = name)
        module_.assignments
    with
    | Some { value = Binary (operator, left, right); _ } when is_arithmetic operator ->
        max declared_width (natural_arithmetic_width module_ left right)
    | Some
        { value =
            Literal _ | Name _ | Unary _ | Binary _ | Conditional _ | Concatenation _ | Select _
            | Part_select _;
          _ }
    | None ->
        declared_width

let rec expression (module_ : Ast.module_) ~expected_width ~arithmetic_operand = function
  | Literal ("'0" | "'1" as text) ->
      if expected_width = 1 then if text = "'0" then "false" else "true"
      else if text = "'0" then uint_literal 0 expected_width
      else if expected_width > 30 then unsupported "unbased all-ones literal width exceeds 30 bits"
      else uint_literal ((1 lsl expected_width) - 1) expected_width
  | Literal text ->
      (match split_sized_literal text with
      | None ->
          unsupported
            (Printf.sprintf "unsized integer literal %S is not supported; use a sized literal" text)
      | Some (width, _) when width <> expected_width ->
          unsupported
            (Printf.sprintf "sized literal %S of width %d is narrower than its context (%d bits)"
               text width expected_width)
      | Some (1, value) -> if value = 0 then "false" else "true"
      | Some (width, value) -> uint_literal value width)
  | Name name ->
      (match alu_constant name with
      | Some value -> uint_literal value 3
      | None ->
          if spade_signal_width module_ name > width_of_name module_ name then
            "trunc(" ^ spade_name name ^ ")"
          else spade_name name)
  | Unary (operator, operand) ->
      let operand_width = width_of_expression module_ operand in
      let lowered_operand =
        expression module_ ~expected_width:operand_width ~arithmetic_operand:false operand
      in
      (match operator with
      | "!" -> "!" ^ lowered_operand
      | "~" -> (if operand_width = 1 then "!" else "~") ^ lowered_operand
      | _ -> unsupported (Printf.sprintf "unary operator %S is not supported" operator))
  | Binary (operator, left, right) ->
      let operand_width = max (width_of_expression module_ left) (width_of_expression module_ right) in
      if List.mem operator [ "&&"; "||" ] && operand_width <> 1 then
        unsupported (Printf.sprintf "logical operator %S requires one-bit operands" operator);
      let lowered_left =
        expression module_ ~expected_width:operand_width ~arithmetic_operand:(is_arithmetic operator) left
      in
      let lowered_right =
        expression module_ ~expected_width:operand_width ~arithmetic_operand:(is_arithmetic operator) right
      in
      let spade_operator =
        match operator, operand_width with
        | "&", 1 -> "&&"
        | "|", 1 -> "||"
        | "^", 1 -> "!="
        | ("&" | "|" | "^" | "&&" | "||" | "==" | "!=" | "<" | ">" | "<=" | ">=" | "+" | "-"), _ -> operator
        | _ ->
            unsupported
              (Printf.sprintf "binary operator %S is not supported by the Spade emitter" operator)
      in
      let operation = "(" ^ lowered_left ^ " " ^ spade_operator ^ " " ^ lowered_right ^ ")" in
      if is_arithmetic operator then
        let output_width = max 1 expected_width in
        let natural_width = natural_arithmetic_width module_ left right in
        if natural_width > output_width then "trunc(" ^ operation ^ ")" else operation
      else operation
  | Conditional (condition, consequent, alternative) ->
      let lowered_condition =
        expression module_ ~expected_width:1 ~arithmetic_operand:false condition
      in
      let lowered_consequent =
        expression module_ ~expected_width ~arithmetic_operand:false consequent
      in
      let lowered_alternative =
        expression module_ ~expected_width ~arithmetic_operand:false alternative
      in
      "if " ^ lowered_condition ^ " { " ^ lowered_consequent ^ " } else { "
      ^ lowered_alternative ^ " }"
  | Concatenation [ Literal prefix; value ] when literal_value prefix = 0 ->
      let value_width = width_of_expression module_ value in
      if value_width = 1 then
        let lowered_value = expression module_ ~expected_width:1 ~arithmetic_operand:false value in
        "if " ^ lowered_value ^ " { 1 } else { 0 }"
      else if arithmetic_operand then
        expression module_ ~expected_width:value_width ~arithmetic_operand:false value
      else
        "zext(" ^ expression module_ ~expected_width:value_width ~arithmetic_operand:false value ^ ")"
  | Concatenation _ -> unsupported "only zero-prefixed two-element concatenations are supported"
  | Select (value, index) ->
      let bit_index = constant_integer index in
      if bit_index < 0 || bit_index >= width_of_expression module_ value then
        unsupported "bit select index is outside the packed signal width";
      let lowered_value, value_width = selected_value module_ value in
      let threshold = 1 lsl bit_index in
      if bit_index = value_width - 1 then
        "(" ^ lowered_value ^ " >= " ^ uint_literal threshold value_width ^ ")"
      else
        let threshold_literal = uint_literal threshold value_width in
        let two_literal = uint_literal 2 value_width in
        let zero_literal = uint_literal 0 value_width in
        "((" ^ lowered_value ^ " / " ^ threshold_literal ^ ") % " ^ two_literal
        ^ " != " ^ zero_literal ^ ")"
  | Part_select (value, high, ":", low) ->
      let high_value = constant_integer high in
      let low_value = constant_integer low in
      if low_value <> 0 then
        unsupported "Spade lowering currently supports only low-zero part-selects";
      let selected_width = high_value - low_value + 1 in
      if selected_width <> expected_width then
        unsupported
          (Printf.sprintf "Spade part-select width %d does not match expected width %d"
             selected_width expected_width);
      if high_value >= width_of_expression module_ value then
        unsupported "part-select range is outside the packed signal width";
      let lowered_value, value_width = selected_value module_ value in
      if selected_width = 1 then
        expression module_ ~expected_width:1 ~arithmetic_operand:false
          (Select (value, Literal "0"))
      else if selected_width = value_width then lowered_value
      else "trunc(" ^ lowered_value ^ ")"
  | Part_select (value, start, "+:", width) ->
      let start_value = constant_integer start in
      if start_value <> 0 then
        unsupported "Spade lowering currently supports only part-selects starting at bit zero";
      let selected_width = constant_integer width in
      if selected_width <> expected_width then
        unsupported
          (Printf.sprintf "Spade part-select width %d does not match expected width %d"
             selected_width expected_width);
      if selected_width > width_of_expression module_ value then
        unsupported "part-select range is outside the packed signal width";
      let lowered_value, value_width = selected_value module_ value in
      if selected_width = 1 then
        expression module_ ~expected_width:1 ~arithmetic_operand:false
          (Select (value, Literal "0"))
      else if selected_width = value_width then lowered_value
      else "trunc(" ^ lowered_value ^ ")"
  | Part_select _ -> unsupported "part-select bounds must be constant integers"

(* The lowered value a select reads from, with its Spade width, which for a signal holding a
   sum is wider than its SV width. *)
and selected_value (module_ : Ast.module_) value =
  match value with
  | Name name when alu_constant name = None ->
      (spade_name name, spade_signal_width module_ name)
  | Literal _ | Name _ | Unary _ | Binary _ | Conditional _ | Concatenation _ | Select _
  | Part_select _ ->
      let value_width = width_of_expression module_ value in
      (expression module_ ~expected_width:value_width ~arithmetic_operand:false value, value_width)

let type_of_destination (module_ : Ast.module_) destination =
  match List.find_opt (fun (signal : Ast.signal) -> signal.signal_name = destination) module_.signals with
  | Some _ -> data_type (spade_signal_width module_ destination)
  | None ->
      (match List.find_opt (fun (port : Ast.port) -> port.port_name = destination) module_.ports with
      | Some port -> port_type port
      | None -> unsupported (Printf.sprintf "unknown assignment target %S" destination))

let emit (module_ : Ast.module_) =
  List.iter
    (fun (port : Ast.port) ->
      if port.port_direction = Inout then unsupported "inout ports have no native Spade equivalent";
      if port.port_signed then
        unsupported
          (Printf.sprintf "signed port %S requires explicit arithmetic lowering" port.port_name))
    module_.ports;
  List.iter
    (fun (signal : Ast.signal) ->
      if signal.signal_signed then
        unsupported
          (Printf.sprintf "signed signal %S requires explicit arithmetic lowering" signal.signal_name))
    module_.signals;
  let inputs = List.filter (fun (port : Ast.port) -> port.port_direction = Input) module_.ports in
  let outputs = List.filter (fun (port : Ast.port) -> port.port_direction = Output) module_.ports in
  if outputs = [] then unsupported "an entity must have at least one output";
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
        (Printf.sprintf "    %s: %s%s\n" (spade_name item.port_name) (port_type item) comma))
    inputs;
  Buffer.add_string output (Printf.sprintf ") -> %s {\n" output_type);
  List.iter
    (fun (assignment : Ast.assignment) ->
      let destination_width =
        match List.find_opt (fun (signal : Ast.signal) -> signal.signal_name = assignment.destination) module_.signals with
        | Some _ -> spade_signal_width module_ assignment.destination
        | None ->
            (match List.find_opt (fun (port : Ast.port) -> port.port_name = assignment.destination) module_.ports with
            | Some port -> port.port_width
            | None -> unsupported (Printf.sprintf "unknown assignment target %S" assignment.destination))
      in
      Buffer.add_string output
        (Printf.sprintf "    let %s: %s = %s;\n" (spade_name assignment.destination)
           (type_of_destination module_ assignment.destination)
           (expression module_ ~expected_width:destination_width ~arithmetic_operand:false assignment.value)))
    module_.assignments;
  let return_value =
    match outputs with
    | [ item ] -> spade_name item.port_name
    | items -> "(" ^ String.concat ", " (List.map (fun (item : Ast.port) -> spade_name item.port_name) items) ^ ")"
  in
  Buffer.add_string output (Printf.sprintf "    %s\n}\n" return_value);
  Buffer.contents output
