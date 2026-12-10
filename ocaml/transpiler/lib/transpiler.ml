(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

let parse ~file source =
  try Ok (Parser.parse_source ~file source) with
  | Lexer.Error error | Parser.Error error ->
      Error
        (Printf.sprintf "%s:%d:%d: %s" file error.Lexer.error_line error.Lexer.error_column
           error.Lexer.error_message)

let parse_files (sources : (string * string) list) :
    ((string * Ast.unit_def list) list, string) result =
  let rec parse_all parsed = function
    | [] -> Ok (List.rev parsed)
    | (file, source) :: rest -> (
        match parse ~file source with
        | Ok units -> parse_all ((file, units) :: parsed) rest
        | Error message -> Error message)
  in
  parse_all [] sources

let modules_of (units : Ast.unit_def list) =
  List.filter_map
    (fun (definition : Ast.unit_def) ->
      match definition with Ast.Module m -> Some m | Ast.Package _ -> None)
    units

(* Each module and package becomes one "<name>.veryl" file. The clock inference spans all files,
   because a clock can pass through a module defined in another file. *)
let to_veryl (sources : (string * string) list) : ((string * string) list, string) result =
  match parse_files sources with
  | Error message -> Error message
  | Ok files -> (
      let modules = List.concat_map (fun (_, units) -> modules_of units) files in
      let seen = Hashtbl.create 32 in
      let duplicate =
        List.find_map
          (fun (m : Ast.module_def) ->
            if Hashtbl.mem seen m.Ast.mname then Some m.Ast.mname
            else begin
              Hashtbl.replace seen m.Ast.mname ();
              None
            end)
          modules
      in
      match duplicate with
      | Some name -> Error (Printf.sprintf "module %s is defined more than once" name)
      | None -> (
          try
            let clocks = Emit_veryl.infer_clocks modules in
            Ok
              (List.concat_map
                 (fun (_, units) ->
                   List.map
                     (fun definition ->
                       ( Emit_veryl.unit_name definition ^ ".veryl",
                         Emit_veryl.unit_text clocks definition ))
                     units)
                 files)
          with Emit_veryl.Error message -> Error message))

(* Each source file that defines modules becomes one "<file>.spade" file, with its modules in
   source order. Packages hold constants only, so they produce no Spade of their own. *)
let to_spade (sources : (string * string) list) : ((string * string) list, string) result =
  match parse_files sources with
  | Error message -> Error message
  | Ok files -> (
      try
        let context = Elab.context (List.concat_map snd files) in
        Ok
          (List.filter_map
             (fun (file, units) ->
               match modules_of units with
               | [] -> None
               | modules ->
                   Some
                     ( file ^ ".spade",
                       String.concat "\n"
                         (List.map
                            (fun m -> Emit_spade.module_text (Elab.module_ir context m))
                            modules) ))
             files)
      with Elab.Error message -> Error message)
