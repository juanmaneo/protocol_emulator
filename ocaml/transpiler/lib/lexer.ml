(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

type token = { text : string; line : int; column : int }

type error = {
  error_line : int;
  error_column : int;
  error_message : string;
}

exception Error of error

let tokenize source =
  let length = String.length source in
  let position = ref 0 in
  let line = ref 1 in
  let column = ref 1 in
  let tokens = ref [] in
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
  let starts_with text =
    let text_length = String.length text in
    !position + text_length <= length
    && String.sub source !position text_length = text
  in
  let consume_text text =
    for _index = 1 to String.length text do
      ignore (advance ())
    done
  in
  let is_identifier_start = function
    | 'a' .. 'z' | 'A' .. 'Z' | '_' | '$' -> true
    | _ -> false
  in
  let is_identifier_character = function
    | 'a' .. 'z' | 'A' .. 'Z' | '0' .. '9' | '_' | '$' -> true
    | _ -> false
  in
  let is_number_character = function
    | 'a' .. 'z' | 'A' .. 'Z' | '0' .. '9' | '_' | '\'' | '?' -> true
    | _ -> false
  in
  let add_token start line_number column_number =
    let text = String.sub source start (!position - start) in
    tokens := { text; line = line_number; column = column_number } :: !tokens
  in
  let rec skip_line_comment () =
    match peek 0 with
    | None | Some '\n' -> ()
    | Some _ ->
        ignore (advance ());
        skip_line_comment ()
  in
  let rec skip_block_comment start_line start_column =
    if starts_with "*/" then consume_text "*/"
    else
      match peek 0 with
      | None ->
          raise
            (Error
               {
                 error_line = start_line;
                 error_column = start_column;
                 error_message = "unterminated block comment";
               })
      | Some _ ->
          ignore (advance ());
          skip_block_comment start_line start_column
  in
  let skip_directive () =
    skip_line_comment ()
  in
  let operators =
    [ "<<<"; ">>>"; "==="; "!=="; "<<="; ">>="; "::"; "=="; "!="; "<="; ">=";
      "&&"; "||"; "<<"; ">>"; "+:"; "-:"; "++"; "**" ]
  in
  let rec scan () =
    match peek 0 with
    | None -> List.rev !tokens
    | Some (' ' | '\t' | '\r' | '\n') ->
        ignore (advance ());
        scan ()
    | Some '/' when starts_with "//" ->
        consume_text "//";
        skip_line_comment ();
        scan ()
    | Some '/' when starts_with "/*" ->
        let start_line = !line in
        let start_column = !column in
        consume_text "/*";
        skip_block_comment start_line start_column;
        scan ()
    | Some '`' ->
        ignore (advance ());
        skip_directive ();
        scan ()
    | Some character when is_identifier_start character ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        ignore (advance ());
        while
          match peek 0 with
          | Some next when is_identifier_character next ->
              ignore (advance ());
              true
          | _ -> false
        do
          ()
        done;
        add_token start start_line start_column;
        scan ()
    | Some ('0' .. '9') ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        ignore (advance ());
        while
          match peek 0 with
          | Some next when is_number_character next ->
              ignore (advance ());
              true
          | _ -> false
        do
          ()
        done;
        add_token start start_line start_column;
        scan ()
    | Some '\'' when peek 1 = Some '0' || peek 1 = Some '1' ->
        let start = !position in
        let start_line = !line in
        let start_column = !column in
        ignore (advance ());
        ignore (advance ());
        add_token start start_line start_column;
        scan ()
    | Some _ ->
        let start_line = !line in
        let start_column = !column in
        let matched_operator = List.find_opt starts_with operators in
        (match matched_operator with
        | Some operator ->
            let start = !position in
            consume_text operator;
            add_token start start_line start_column
        | None ->
            let start = !position in
            let character = advance () in
            if String.contains "()[]{};,:.?+-*/%&|^~!<>=@" character then
              add_token start start_line start_column
            else
              raise
                (Error
                   {
                     error_line = start_line;
                     error_column = start_column;
                     error_message = Printf.sprintf "unexpected character %C" character;
                   }));
        scan ()
  in
  scan ()
