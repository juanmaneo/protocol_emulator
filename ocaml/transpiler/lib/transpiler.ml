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

(* Each module and package becomes one "<name>.veryl" file. The project is checked over all the
   files: a clock can pass through a module defined in another file, and no two units may share a
   name. *)
let to_veryl (sources : (string * string) list) : ((string * string) list, string) result =
  match parse_files sources with
  | Error message -> Error message
  | Ok files -> (
      let units = List.concat_map snd files in
      try
        let project = Emit_veryl.project units in
        Ok
          (List.map
             (fun definition ->
               (Emit_veryl.unit_name definition ^ ".veryl", Emit_veryl.unit_text project definition))
             units)
      with Emit_veryl.Error message -> Error message)

(* Each source file that defines modules becomes one "<file>.spade" file, with its modules in
   source order. Packages hold constants only, so they produce no Spade of their own. *)
let to_spade ?(ihp_sram = false) (sources : (string * string) list) : ((string * string) list, string) result =
  let rec binding_name index =
    let name = "ihp_sram_binding" ^ (if index = 0 then "" else "_" ^ string_of_int index) in
    if List.mem_assoc name sources then binding_name (index + 1) else name in
  let sources = if ihp_sram then sources @ [binding_name 0, Spade_sram.source] else sources in
  match parse_files sources with
  | Error message -> Error message
  | Ok files -> (
      try
        let units = List.concat_map snd files in
        List.iter (fun (definition : Ast.module_def) ->
          if Ast.module_has_cdc definition then
            raise (Elab.Error ("module " ^ definition.Ast.mname ^ ": explicit CDC intent is not supported by Spade")))
          (modules_of units);
        let context = Elab.context ~constant_inputs:(if ihp_sram then Spade_sram.requirements else []) units in
        let outputs = List.filter_map
          (fun (file, units) -> match modules_of units with
            | [] -> None
            | modules -> Some (file ^ ".spade", String.concat "\n"
                (List.map (fun m -> Emit_spade.module_text (Elab.module_ir context m)) modules))) files in
        let rec specialized accumulated =
          match !(context.Elab.pending_modules) with
          | [] -> List.rev accumulated
          | definitions ->
              context.Elab.pending_modules := [];
              let texts = List.map (fun m -> Emit_spade.module_text (Elab.module_ir context m))
                (List.rev definitions) in
              specialized (List.rev_append texts accumulated) in
        let extra = specialized [] in
        Ok (match outputs with
          | [] -> []
          | (file, text) :: rest ->
              (file, String.concat "\n" (text :: extra)) :: rest)
      with Elab.Error message -> Error message)
