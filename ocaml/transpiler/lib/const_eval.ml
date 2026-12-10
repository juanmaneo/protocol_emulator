(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Constant integers: literals, names of constants, and the operators + - *. A value keeps the
   width of the literal or declaration it came from, because that width fixes the width of any
   signal the value sets. *)

exception Error of string

let fail fmt = Printf.ksprintf (fun message -> raise (Error message)) fmt

type value = {
  number : int;
  width : int option;  (** [None] for an unsized integer such as [64]. *)
}

let digit_value text character =
  match character with
  | '0' .. '9' -> Char.code character - Char.code '0'
  | 'a' .. 'f' -> Char.code character - Char.code 'a' + 10
  | 'A' .. 'F' -> Char.code character - Char.code 'A' + 10
  | _ -> fail "%s has a digit that is not a number; x, z and ? are not supported" text

(* The digits of one literal, with underscores ignored. The value must fit in an OCaml int. *)
let parse_digits ~base text digits =
  let digits = String.concat "" (String.split_on_char '_' digits) in
  if digits = "" then fail "%s has no digits" text;
  let value = ref 0 in
  String.iter
    (fun character ->
      let digit = digit_value text character in
      if digit >= base then fail "%s has the digit %c, which base %d does not have" text character base;
      if !value > (max_int - digit) / base then fail "%s is too large" text;
      value := (!value * base) + digit)
    digits;
  !value

let base_of_letter = function
  | 'b' | 'B' -> Some 2
  | 'o' | 'O' -> Some 8
  | 'd' | 'D' -> Some 10
  | 'h' | 'H' -> Some 16
  | _ -> None

let parse_literal text =
  match String.index_opt text '\'' with
  | None -> { number = parse_digits ~base:10 text text; width = None }
  | Some quote -> (
      let size = String.sub text 0 quote in
      let rest = String.sub text (quote + 1) (String.length text - quote - 1) in
      if rest = "" then fail "literal %s has no base" text;
      if rest.[0] = 's' || rest.[0] = 'S' then fail "signed literal %s is not supported yet" text;
      match base_of_letter rest.[0] with
      | None -> fail "literal %s has no base (fill literals such as '0 are not supported yet)" text
      | Some base ->
          let number = parse_digits ~base text (String.sub rest 1 (String.length rest - 1)) in
          if size = "" then { number; width = None }
          else begin
            let width = parse_digits ~base:10 text size in
            if width < 1 || width > 60 then fail "literal %s has a width of %d bits, outside 1 to 60" text width;
            if number >= 1 lsl width then fail "literal %s does not fit in %d bits" text width;
            { number; width = Some width }
          end)

let rec eval (lookup : string -> value) (e : Ast.expr) : value =
  match e with
  | Ast.Number text -> parse_literal text
  | Ast.Name name -> lookup name
  | Ast.Binary (("+" | "-" | "*") as operator, left, right) ->
      let a = eval lookup left in
      let b = eval lookup right in
      let number =
        match operator with
        | "+" -> a.number + b.number
        | "-" -> a.number - b.number
        | _ -> a.number * b.number
      in
      let width =
        match (a.width, b.width) with
        | Some x, Some y -> Some (max x y)
        | Some _, None | None, _ -> None
      in
      { number; width }
  | Ast.String_lit _ -> fail "a string is not a constant integer"
  | Ast.Index _ | Ast.Part _ | Ast.Indexed _ | Ast.Unary _ | Ast.Binary _ | Ast.Conditional _
  | Ast.Concat _ | Ast.Replicate _ | Ast.Cast _ | Ast.Call _ ->
      fail "this expression is not a constant integer"
