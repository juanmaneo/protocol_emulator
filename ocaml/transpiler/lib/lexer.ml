(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

type token = {
  text : string;
  line : int;
  column : int;
  comments : string list;
      (* Comments between the previous token and this one, in source order. The parser attaches
         them to the item or statement that starts at this token. *)
}

type error = {
  error_line : int;
  error_column : int;
  error_message : string;
}

exception Error of error

let is_letter = function 'a' .. 'z' | 'A' .. 'Z' | '_' -> true | _ -> false
let is_digit = function '0' .. '9' -> true | _ -> false

let is_hex_digit = function
  | '0' .. '9' | 'a' .. 'f' | 'A' .. 'F' -> true
  | _ -> false

let is_identifier_start character = is_letter character || character = '$'

let is_identifier_character character =
  is_letter character || is_digit character || character = '$'

let is_base_letter = function
  | 'b' | 'B' | 'o' | 'O' | 'd' | 'D' | 'h' | 'H' -> true
  | _ -> false

let is_based_digit character =
  is_hex_digit character || character = '_' || character = '?' || character = 'x'
  || character = 'X' || character = 'z' || character = 'Z'

(* Longest first, so that a prefix never hides a longer operator. *)
let operators =
  [ "<<<="; ">>>="; "==="; "!=="; "<<<"; ">>>"; "<<="; ">>="; "::"; "=="; "!="; "<="; ">=";
    "&&"; "||"; "<<"; ">>"; "+:"; "-:"; "++"; "--"; "**"; "+="; "-="; "&="; "|="; "^=";
    "~&"; "~|"; "~^"; "^~" ]

let single_characters = "()[]{};,:.?+-*/%&|^~!<>=@#"

let tokenize source =
  let length = String.length source in
  let position = ref 0 in
  let line = ref 1 in
  let column = ref 1 in
  let tokens = ref [] in
  let pending_comments = ref [] in
  let peek offset =
    let index = !position + offset in
    if index < length then Some source.[index] else None
  in
  let advance () =
    let character = source.[!position] in
    incr position;
    if character = '\n' then (
      incr line;
      column := 1)
    else incr column;
    character
  in
  let consume count =
    for _ = 1 to count do
      ignore (advance ())
    done
  in
  let starts_with text =
    let text_length = String.length text in
    !position + text_length <= length && String.sub source !position text_length = text
  in
  let scan_while predicate =
    while (match peek 0 with Some character -> predicate character | None -> false) do
      ignore (advance ())
    done
  in
  let fail line_number column_number message =
    raise (Error { error_line = line_number; error_column = column_number; error_message = message })
  in
  let emit start line_number column_number =
    let text = String.sub source start (!position - start) in
    tokens :=
      { text; line = line_number; column = column_number; comments = List.rev !pending_comments }
      :: !tokens;
    pending_comments := []
  in
  let rec skip_to_line_end () =
    match peek 0 with
    | None | Some '\n' -> ()
    | Some _ ->
        ignore (advance ());
        skip_to_line_end ()
  in
  let rec skip_block_comment start_line start_column =
    if starts_with "*/" then consume 2
    else
      match peek 0 with
      | None -> fail start_line start_column "unterminated block comment"
      | Some _ ->
          ignore (advance ());
          skip_block_comment start_line start_column
  in
  (* Digits after the base letter of a based literal, with x, z and ? allowed. *)
  let scan_based_digits () = scan_while is_based_digit in
  let scan_number () =
    scan_while (fun character -> is_digit character || character = '_');
    if peek 0 = Some '\'' then
      match (peek 1, peek 2) with
      | Some ('s' | 'S'), Some base when is_base_letter base ->
          consume 3;
          scan_based_digits ()
      | Some base, _ when is_base_letter base ->
          consume 2;
          scan_based_digits ()
      | _ -> ()
  in
  let emit_number_token start line_number column_number =
    scan_number ();
    emit start line_number column_number
  in
  let rec scan () =
    match peek 0 with
    | None -> ()
    | Some (' ' | '\t' | '\r' | '\n') ->
        ignore (advance ());
        scan ()
    | Some '/' when starts_with "//" ->
        let start = !position in
        skip_to_line_end ();
        pending_comments := String.trim (String.sub source start (!position - start)) :: !pending_comments;
        scan ()
    | Some '/' when starts_with "/*" ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        consume 2;
        skip_block_comment start_line start_column;
        pending_comments := String.sub source start (!position - start) :: !pending_comments;
        scan ()
    | Some '`' ->
        (* Compiler directives such as `timescale carry no meaning for the emitted code. *)
        skip_to_line_end ();
        scan ()
    | Some '"' ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        ignore (advance ());
        let rec string_body () =
          match peek 0 with
          | None -> fail start_line start_column "unterminated string literal"
          | Some '"' -> ignore (advance ())
          | Some '\\' ->
              consume 2;
              string_body ()
          | Some _ ->
              ignore (advance ());
              string_body ()
        in
        string_body ();
        emit start start_line start_column;
        scan ()
    | Some character when is_identifier_start character ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        ignore (advance ());
        scan_while is_identifier_character;
        emit start start_line start_column;
        scan ()
    | Some character when is_digit character ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        emit_number_token start start_line start_column;
        scan ()
    | Some '\'' ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        (match peek 1 with
        | Some ('0' | '1' | 'x' | 'X' | 'z' | 'Z') ->
            consume 2;
            emit start start_line start_column
        | Some ('(' | '{') ->
            (* A cast or an assignment pattern: the quote is its own token. *)
            consume 1;
            emit start start_line start_column
        | Some ('s' | 'S') when (match peek 2 with Some base -> is_base_letter base | None -> false) ->
            consume 3;
            scan_based_digits ();
            emit start start_line start_column
        | Some base when is_base_letter base ->
            consume 2;
            scan_based_digits ();
            emit start start_line start_column
        | _ -> fail start_line start_column "unexpected character '");
        scan ()
    | Some _ ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        (match List.find_opt starts_with operators with
        | Some operator ->
            consume (String.length operator);
            emit start start_line start_column
        | None ->
            let character = advance () in
            if String.contains single_characters character then
              emit start start_line start_column
            else fail start_line start_column (Printf.sprintf "unexpected character %C" character));
        scan ()
  in
  scan ();
  let end_of_file =
    { text = ""; line = !line; column = !column; comments = List.rev !pending_comments }
  in
  Array.of_list (List.rev (end_of_file :: !tokens))
