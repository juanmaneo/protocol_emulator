(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Ast

exception Error of Lexer.error

type state = { tokens : Lexer.token array; mutable index : int }

let current parser =
  if parser.index < Array.length parser.tokens then parser.tokens.(parser.index)
  else
    let token_count = Array.length parser.tokens in
    if token_count = 0 then { Lexer.text = "<end>"; line = 1; column = 1 }
    else
      let last = parser.tokens.(token_count - 1) in
      { last with Lexer.text = "<end>" }

let fail parser message =
  let token = current parser in
  raise
    (Error
       {
         Lexer.error_line = token.Lexer.line;
         error_column = token.Lexer.column;
         error_message = message;
       })

let accept parser text =
  let token = current parser in
  if token.Lexer.text = text then (
    parser.index <- parser.index + 1;
    Some token)
  else None

let expect parser text =
  match accept parser text with
  | Some token -> token
  | None -> fail parser (Printf.sprintf "expected %S, found %S" text (current parser).Lexer.text)

let expect_identifier parser =
  let token = current parser in
  match token.Lexer.text with
  | "<end>" -> fail parser "expected an identifier, found end of file"
  | text when
      let first = text.[0] in
      (first >= 'a' && first <= 'z') || (first >= 'A' && first <= 'Z')
      || first = '_' || first = '$' ->
      parser.index <- parser.index + 1;
      text
  | text -> fail parser (Printf.sprintf "expected an identifier, found %S" text)

let parse_integer parser token =
  try int_of_string token with
  | Failure _ -> fail parser (Printf.sprintf "expected a constant integer, found %S" token)

let parse_width parser =
  if Option.is_some (accept parser "[") then (
    let high_token = (current parser).Lexer.text in
    parser.index <- parser.index + 1;
    ignore (expect parser ":");
    let low_token = (current parser).Lexer.text in
    parser.index <- parser.index + 1;
    ignore (expect parser "]");
    let high = parse_integer parser high_token in
    let low = parse_integer parser low_token in
    if high < low then fail parser "packed range must have its high bound first";
    high - low + 1)
  else 1

let parse_port parser =
  let direction =
    match (current parser).Lexer.text with
    | "input" ->
        parser.index <- parser.index + 1;
        Input
    | "output" ->
        parser.index <- parser.index + 1;
        Output
    | "inout" ->
        parser.index <- parser.index + 1;
        Inout
    | _ -> fail parser "expected input, output, or inout port direction"
  in
  if List.mem (current parser).Lexer.text [ "logic"; "wire"; "reg" ] then
    parser.index <- parser.index + 1;
  let signed = Option.is_some (accept parser "signed") in
  let width = parse_width parser in
  let name = expect_identifier parser in
  { port_direction = direction; port_name = name; port_width = width; port_signed = signed }

let parse_signal parser =
  ignore (expect parser "logic");
  let signed = Option.is_some (accept parser "signed") in
  let width = parse_width parser in
  let name = expect_identifier parser in
  ignore (expect parser ";");
  { signal_name = name; signal_width = width; signal_signed = signed }

let binary_precedence = function
  | "||" -> 1
  | "&&" -> 2
  | "|" -> 3
  | "^" -> 4
  | "&" -> 5
  | "==" | "!=" | "===" | "!==" -> 6
  | "<" | ">" | "<=" | ">=" -> 7
  | "<<" | ">>" | "<<<" | ">>>" -> 8
  | "+" | "-" -> 9
  | "*" | "/" | "%" -> 10
  | _ -> 0

let rec parse_expression parser minimum_precedence =
  let initial = parse_prefix parser in
  parse_binary_tail parser minimum_precedence initial

and parse_binary_tail parser minimum_precedence left =
  let token = (current parser).Lexer.text in
  let precedence = binary_precedence token in
  if precedence >= minimum_precedence && precedence > 0 then (
    parser.index <- parser.index + 1;
    let right = parse_expression parser (precedence + 1) in
    parse_binary_tail parser minimum_precedence (Binary (token, left, right)))
  else if minimum_precedence = 1 && Option.is_some (accept parser "?") then (
    let consequent = parse_expression parser 1 in
    ignore (expect parser ":");
    let alternative = parse_expression parser 1 in
    Conditional (left, consequent, alternative))
  else left

and parse_prefix parser =
  let token = (current parser).Lexer.text in
  match token with
  | "~" | "!" | "-" | "+" ->
      parser.index <- parser.index + 1;
      Unary (token, parse_prefix parser)
  | "(" ->
      parser.index <- parser.index + 1;
      let expression = parse_expression parser 1 in
      ignore (expect parser ")");
      expression
  | "{" -> parse_concatenation parser
  | "<end>" -> fail parser "expected an expression, found end of file"
  | text when text.[0] >= '0' && text.[0] <= '9' || text = "'0" || text = "'1" ->
      parser.index <- parser.index + 1;
      Literal text
  | text when
      let first = text.[0] in
      (first >= 'a' && first <= 'z') || (first >= 'A' && first <= 'Z')
      || first = '_' || first = '$' ->
      parser.index <- parser.index + 1;
      parse_name_tail parser text
  | text -> fail parser (Printf.sprintf "expected an expression, found %S" text)

and parse_name_tail parser name =
  match accept parser "::" with
  | Some _ ->
      let qualifier = expect_identifier parser in
      parse_name_tail parser (name ^ "::" ^ qualifier)
  | None ->
      (match accept parser "[" with
      | None -> Name name
      | Some _ ->
          let start = parse_expression parser 1 in
          (match accept parser "+:" with
          | Some _ ->
              let width = parse_expression parser 1 in
              ignore (expect parser "]");
              Part_select (Name name, start, "+:", width)
          | None ->
              (match accept parser ":" with
              | Some _ ->
                  let finish = parse_expression parser 1 in
                  ignore (expect parser "]");
                  Part_select (Name name, start, ":", finish)
              | None ->
                  ignore (expect parser "]");
                  Select (Name name, start))))

and parse_concatenation parser =
  ignore (expect parser "{");
  let rec parse_elements expressions =
    let expression = parse_expression parser 1 in
    let expressions = expression :: expressions in
    match accept parser "," with
    | Some _ -> parse_elements expressions
    | None ->
        ignore (expect parser "}");
        Concatenation (List.rev expressions)
  in
  parse_elements []

let parse_assignment parser =
  ignore (expect parser "assign");
  let destination = expect_identifier parser in
  ignore (expect parser "=");
  let value = parse_expression parser 1 in
  ignore (expect parser ";");
  { destination; value }

let parse_module source =
  let tokens = Array.of_list (Lexer.tokenize source) in
  let parser = { tokens; index = 0 } in
  ignore (expect parser "module");
  let name = expect_identifier parser in
  if Option.is_some (accept parser "#") then
    fail parser "parameterized module headers are not supported yet";
  ignore (expect parser "(");
  let rec parse_ports ports =
    if Option.is_some (accept parser ")") then List.rev ports
    else
      let port = parse_port parser in
      match accept parser "," with
      | Some _ -> parse_ports (port :: ports)
      | None ->
          ignore (expect parser ")");
          List.rev (port :: ports)
  in
  let ports = parse_ports [] in
  ignore (expect parser ";");
  let rec parse_items signals assignments =
    match (current parser).Lexer.text with
    | "endmodule" ->
        parser.index <- parser.index + 1;
        if parser.index <> Array.length parser.tokens then
          fail parser "only one module per source file is supported";
        {
          module_name = name;
          ports;
          signals = List.rev signals;
          assignments = List.rev assignments;
        }
    | "logic" ->
        let signal = parse_signal parser in
        parse_items (signal :: signals) assignments
    | "assign" ->
        let assignment = parse_assignment parser in
        parse_items signals (assignment :: assignments)
    | token ->
        fail parser (Printf.sprintf "unsupported module item %S" token)
  in
  parse_items [] []
