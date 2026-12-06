(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

type target = Veryl | Spade

type error = {
  error_line : int option;
  error_column : int option;
  error_message : string;
}

let transpile target source =
  try
    let module_ = Parser.parse_module source in
    let output =
      match target with
      | Veryl -> Emit_veryl.emit module_
      | Spade -> Emit_spade.emit module_
    in
    Ok output
  with
  | Lexer.Error error | Parser.Error error ->
      Error
        {
          error_line = Some error.Lexer.error_line;
          error_column = Some error.Lexer.error_column;
          error_message = error.Lexer.error_message;
        }
  | Emit_veryl.Unsupported message | Emit_spade.Unsupported message ->
      Error { error_line = None; error_column = None; error_message = message }

let format_error error =
  match (error.error_line, error.error_column) with
  | Some line, Some column ->
      Printf.sprintf "%d:%d: %s" line column error.error_message
  | None, None -> error.error_message
  | Some _, None | None, Some _ -> error.error_message
