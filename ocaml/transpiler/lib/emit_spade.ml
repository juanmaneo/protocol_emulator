(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Spade text for one elaborated module. Every expression is parenthesised, so the text does not
   depend on Spade's operator precedence, and every let states the type that Elab checked. Source
   comments become // lines, so the text needs no Spade block-comment syntax. *)

let indent = "    "

let ty_text (ty : Ir.ty) : string =
  match ty with
  | Ir.Bool -> "bool"
  | Ir.Uint width -> Printf.sprintf "uint<%d>" width

let binop_text (operator : Ir.binop) : string =
  match operator with
  | Ir.Bit_and -> "&"
  | Ir.Bit_or -> "|"
  | Ir.Bit_xor -> "^"
  | Ir.Logic_and -> "&&"
  | Ir.Logic_or -> "||"
  | Ir.Shift_right -> ">>"
  | Ir.Equal -> "=="
  | Ir.Not_equal -> "!="

let rec expr_text (e : Ir.expr) : string =
  match e with
  | Ir.Lit (Ir.Bool, 0) -> "false"
  | Ir.Lit (Ir.Bool, 1) -> "true"
  | Ir.Lit (Ir.Bool, value) -> invalid_arg (Printf.sprintf "a bool literal cannot be %d" value)
  | Ir.Lit (Ir.Uint width, value) -> Printf.sprintf "%du%d" value width
  | Ir.Ref name -> name
  | Ir.Unop (Ir.Bit_not, operand) -> Printf.sprintf "(~%s)" (expr_text operand)
  | Ir.Unop (Ir.Logic_not, operand) -> Printf.sprintf "(!%s)" (expr_text operand)
  | Ir.Binop (operator, left, right) ->
      Printf.sprintf "(%s %s %s)" (expr_text left) (binop_text operator) (expr_text right)
  | Ir.Mux (condition, when_true, when_false) ->
      Printf.sprintf "(if %s { %s } else { %s })" (expr_text condition) (expr_text when_true)
        (expr_text when_false)
  | Ir.Concat (high, low) -> Printf.sprintf "concat(%s, %s)" (expr_text high) (expr_text low)

(* One source comment as // lines. A block comment keeps its line breaks. *)
let comment_lines (comment : string) : string list =
  let text =
    if String.starts_with ~prefix:"//" comment then String.sub comment 2 (String.length comment - 2)
    else if String.starts_with ~prefix:"/*" comment then begin
      let inner = String.sub comment 2 (String.length comment - 2) in
      if String.ends_with ~suffix:"*/" inner then String.sub inner 0 (String.length inner - 2)
      else inner
    end
    else comment
  in
  List.map
    (fun line -> match String.trim line with "" -> "//" | trimmed -> "// " ^ trimmed)
    (String.split_on_char '\n' text)

let comment_block (margin : string) (comments : string list) : string list =
  List.concat_map
    (fun comment -> List.map (fun line -> margin ^ line) (comment_lines comment))
    comments

(* The left side of the let that binds an instance's results. [None] is a result that is dropped.
   Spade accepts a single result as [name: ty], several as a tuple pattern, and no types at all
   when every result is dropped. *)
let binding_text (results : (string option * Ir.ty) list) : string =
  let name_text name = match name with None -> "_" | Some name -> name in
  match results with
  | [] -> invalid_arg "an instance has no outputs"
  | [ (name, ty) ] -> Printf.sprintf "%s: %s" (name_text name) (ty_text ty)
  | _ :: _ :: _ ->
      if List.for_all (fun (name, _) -> name = None) results then "_"
      else
        Printf.sprintf "(%s): (%s)"
          (String.concat ", " (List.map (fun (name, _) -> name_text name) results))
          (String.concat ", " (List.map (fun (_, ty) -> ty_text ty) results))

let arguments_text (arguments : (string * Ir.expr) list) : string =
  String.concat ", "
    (List.map (fun (name, value) -> Printf.sprintf "%s: %s" name (expr_text value)) arguments)

let stmt_comments (stmt : Ir.stmt) : string list =
  match stmt with
  | Ir.Let def -> def.Ir.let_comments
  | Ir.Let_inst def -> def.Ir.inst_comments

let stmt_lines (stmt : Ir.stmt) : string list =
  let code =
    match stmt with
    | Ir.Let def ->
        Printf.sprintf "%slet %s: %s = %s;" indent def.Ir.let_name (ty_text def.Ir.let_ty)
          (expr_text def.Ir.let_value)
    | Ir.Let_inst def ->
        Printf.sprintf "%slet %s = inst %s(%s);" indent (binding_text def.Ir.inst_results)
          def.Ir.inst_entity (arguments_text def.Ir.inst_args)
  in
  comment_block indent (stmt_comments stmt) @ [ code ]

(* A blank line goes before each statement that has comments, except the first one. *)
let body_lines (stmts : Ir.stmt list) : string list =
  List.concat
    (List.mapi
       (fun index stmt ->
         let lines = stmt_lines stmt in
         if index > 0 && stmt_comments stmt <> [] then "" :: lines else lines)
       stmts)

let argument_lines (arg : Ir.arg) : string list =
  comment_block indent arg.Ir.arg_comments
  @ [ Printf.sprintf "%s%s: %s," indent arg.Ir.arg_name (ty_text arg.Ir.arg_ty) ]

let return_text (outputs : Ir.arg list) : string =
  match outputs with
  | [] -> invalid_arg "a module needs an output"
  | [ output ] -> ty_text output.Ir.arg_ty
  | _ :: _ :: _ ->
      "("
      ^ String.concat ", " (List.map (fun (output : Ir.arg) -> ty_text output.Ir.arg_ty) outputs)
      ^ ")"

let result_text (outputs : Ir.arg list) : string =
  match outputs with
  | [] -> invalid_arg "a module needs an output"
  | [ output ] -> output.Ir.arg_name
  | _ :: _ :: _ ->
      "(" ^ String.concat ", " (List.map (fun (output : Ir.arg) -> output.Ir.arg_name) outputs) ^ ")"

let module_text (m : Ir.modul) : string =
  let lines =
    comment_block "" m.Ir.mod_comments
    @ [ Printf.sprintf "entity %s(" m.Ir.mod_name ]
    @ List.concat_map argument_lines m.Ir.mod_inputs
    @ [ Printf.sprintf ") -> %s {" (return_text m.Ir.mod_outputs) ]
    @ body_lines m.Ir.mod_body
    @ [ indent ^ result_text m.Ir.mod_outputs; "}" ]
  in
  String.concat "\n" lines ^ "\n"
