(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Elaboration of one parsed module into Ir. Constants are folded, every width is checked, each
   continuous assignment becomes one let, and the lets are put in dependency order. Clocked
   nonblocking assignments build next-state muxes over old-state register roots. Unsupported
   constructs fail explicitly; this path is separate from the Veryl AST emitter. *)

open Ast

exception Error of string

let fail fmt = Printf.ksprintf (fun message -> raise (Error message)) fmt

(* Words that Spade 0.21 rejects as names (checked with spade 0.21.0). concat and trunc are
   emitter built-ins, so a signal with either name would shadow it. *)
let reserved_words =
  [ "as"; "assert"; "concat"; "const"; "decl"; "else"; "entity"; "enum"; "false"; "fn"; "for"; "if";
    "impl"; "initial"; "inst"; "inv"; "let"; "match"; "mod"; "mut"; "pipeline"; "pub"; "reg";
    "reset"; "set"; "stage"; "struct"; "trait"; "true"; "trunc"; "type"; "unsafe"; "use"; "where" ]

(* fn is a Spade keyword. spade/test/tb_alu.sv names the port alu_fn, so the rename is fixed. *)
let renamed_words = [ ("fn", "alu_fn") ]

let spade_name name =
  let name = match List.assoc_opt name renamed_words with Some renamed -> renamed | None -> name in
  if List.mem name reserved_words then fail "%s is a Spade keyword and cannot be used as a name" name;
  name

let ty_of_width width = if width = 1 then Ir.Bool else Ir.Uint width

let width_of_ty = function
  | Ir.Bool -> 1
  | Ir.Uint width -> width

(* Tool directives such as /* verilator lint_off */ are for the RTL linters, not for Spade. *)
let source_comments comments =
  List.filter
    (fun comment ->
      not
        (String.starts_with ~prefix:"/* verilator" comment
        || String.starts_with ~prefix:"// verilator" comment))
    comments

(* Constants by name. Each one is evaluated when first used, so an unused constant that this
   elaborator cannot read does not stop the module. *)
type table = (string, Const_eval.value Lazy.t) Hashtbl.t

type context = {
  modules : (string, module_def) Hashtbl.t;
  packages : (string, package_def) Hashtbl.t;
  package_tables : (string, table) Hashtbl.t;
  generate_package_tables : (string, table) Hashtbl.t;
  specializations : (string, module_def) Hashtbl.t;
  pending_modules : module_def list ref;
  lowered_modules : (string, Ir.modul) Hashtbl.t;
  constant_inputs : (string * string * int) list;
}

let local_params (items : item list) : decl list =
  List.filter_map
    (fun (item : item) ->
      match item with
      | Decl_item decl -> (
          match decl.kind with
          | Local_param -> Some decl
          | Wire | Var | Param | Genvar | Typedef -> None)
      | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
      | Generate_if_item _ | Generate_block_item _ | System_item _ ->
          None)
    items

(* pkg::name becomes ("pkg", "name"); a plain name gives None. *)
let split_qualified name =
  let length = String.length name in
  let rec separator index =
    if index + 1 >= length then None
    else if name.[index] = ':' && name.[index + 1] = ':' then Some index
    else separator (index + 1)
  in
  match separator 0 with
  | None -> None
  | Some index -> Some (String.sub name 0 index, String.sub name (index + 2) (length - index - 2))

(* Resolve local enum names without changing the shared parser or Veryl path. Members
   remain checked local constants, so parameter specialization cannot silently wrap them. *)
let resolve_enum_types (m : module_def) =
  let rec items inherited body =
    let types = ref inherited in
    List.concat_map (function
      | Decl_item ({ kind = Typedef; dtype = Some { base = Enum (base, members); _ }; _ } as decl) ->
          if List.mem_assoc decl.name !types then fail "typedef %s is declared twice" decl.name;
          if base.dsigned then fail "signed enum types are not supported";
          (match base.base with
                    | Logic | Bit -> ()
                    | Integer | Named _ | Enum _ | Implicit -> fail "enum base must be an explicit logic or bit vector");
          types := (decl.name, base) :: !types;
          let previous = ref None in
          Decl_item decl :: List.map (fun member ->
            let init = match member.member_value, !previous with
              | Some value, _ -> value
              | None, None -> Number "0"
              | None, Some name -> Binary ("+", Name name, Number "1") in
            previous := Some member.member_name;
            Decl_item { decl with kind = Local_param; dtype = Some base;
              name = member.member_name; init = Some init }) members
      | Decl_item ({ dtype = Some ({ base = Named name; _ } as dtype); _ } as decl) ->
          (match List.assoc_opt name !types with
          | None -> [Decl_item decl]
          | Some base ->
              if dtype.dsigned || dtype.packed <> [] then fail "qualified enum type %s is not supported" name;
              [Decl_item { decl with dtype = Some base }])
      | Generate_for_item value -> [Generate_for_item { value with body = items !types value.body }]
      | Generate_block_item value -> [Generate_block_item { value with body = items !types value.body }]
      | Generate_if_item value ->
          let branch b = { b with branch_body = items !types b.branch_body } in
          [Generate_if_item { value with then_branch = branch value.then_branch;
            else_branch = Option.map branch value.else_branch }]
      | (Decl_item { kind = (Wire | Var | Param | Local_param | Genvar); _ }
        | Decl_item { dtype = None; _ }
        | Decl_item { dtype = Some { base = (Logic | Bit | Integer | Implicit); _ }; _ }
        | Assign_item _ | Always_ff_item _ | Always_comb_item _
        | Instance_item _ | System_item _) as item -> [item]) body
  in
  { m with mitems = items [] m.mitems }

(* Logic and bit types are the only ones that the emitter can print. *)
let check_plain (dtype : data_type) : unit =
  if dtype.dsigned then fail "signed types are not supported yet";
  match dtype.base with
  | Logic | Bit | Implicit -> ()
  | Integer -> fail "integer types are not supported in this position"
  | Named name -> fail "the type %s is not supported yet" name
  | Enum _ -> fail "enum types are not supported yet"

(* The shared constant evaluator deliberately has a smaller subset. Keep the additional
   elaboration-time operations here so the Veryl path is unchanged. *)
let rec eval_constant lookup (e : expr) : Const_eval.value =
  let eval = eval_constant lookup in
  match e with
  | Call ("$clog2", [ operand ]) ->
      let n = (eval operand).Const_eval.number in
      if n < 0 then fail "$clog2 of a negative value is not supported";
      let rec bits n = if n <= 0 then 0 else 1 + bits (n lsr 1) in
      { Const_eval.number = bits (n - 1); width = None }
  | Cast (Cast_size size, operand) ->
      let width = (eval size).Const_eval.number in
      if width < 1 || width > 60 then fail "constant cast width must be in 1 to 60";
      { Const_eval.number = (eval operand).Const_eval.number land ((1 lsl width) - 1);
        width = Some width }
  | Conditional (condition, yes, no) ->
      let a = eval yes and b = eval no in
      if a.Const_eval.width <> b.Const_eval.width then fail "constant conditional branches with different sizes are not supported";
      if (eval condition).Const_eval.number <> 0 then a else b
  | Binary (operator, left, right) ->
      let a = eval left and b = eval right in
      let overflow () = fail "constant arithmetic overflow in %s" operator in
      let x = a.Const_eval.number and y = b.Const_eval.number in
      (match operator with
      | "+" -> if (y > 0 && x > max_int - y) || (y < 0 && x < min_int - y) then overflow ()
      | "-" -> if (y < 0 && x > max_int + y) || (y > 0 && x < min_int + y) then overflow ()
      | "*" ->
          if (x > 0 && ((y > 0 && x > max_int / y) || (y < 0 && y < min_int / x)))
             || (x < 0 && ((y > 0 && x < min_int / y) || (y < 0 && x < max_int / y)))
          then overflow ()
      | _ -> ());
      let value =
        match operator with
        | "<<" | ">>" ->
            let bits = Option.value a.Const_eval.width ~default:31 in
            if y < 0 || y >= bits || x < 0 || (operator = "<<" && x > ((1 lsl bits) - 1) lsr y) then overflow ();
            { a with Const_eval.number = (if operator = "<<" then x lsl y else x lsr y) }
        | "<" | "<=" | ">" | ">=" | "==" | "!=" ->
            let yes = match operator with
              | "<" -> x < y | "<=" -> x <= y | ">" -> x > y | ">=" -> x >= y
              | "==" -> x = y | _ -> x <> y in
            { Const_eval.number = (if yes then 1 else 0); width = Some 1 }
        | "/" | "%" ->
            if x < 0 || y < 0 then fail "negative operands of constant %s are not supported" operator;
            if y = 0 then fail "division by zero in constant %s" operator;
            let width =
              match (a.Const_eval.width, b.Const_eval.width) with
              | Some left_width, Some right_width -> Some (max left_width right_width)
              | Some _, None | None, _ -> None
            in
            { Const_eval.number = (if operator = "/" then x / y else x mod y); width }
        | _ ->
            Const_eval.eval
              (function "left" -> a | "right" -> b | name -> lookup name)
              (Binary (operator, Name "left", Name "right"))
      in
      (* A sized result that does not fit its width would wrap in SystemVerilog. *)
      (match value.Const_eval.width with
      | Some width when value.Const_eval.number < 0
                              || (width < Sys.int_size - 1 && value.Const_eval.number >= 1 lsl width) ->
          overflow ()
      | Some _ | None -> ());
      value
  | Number _ | Name _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _
  | Concat _ | Replicate _ | Call _
  | Cast ((Cast_signed | Cast_unsigned), _) -> Const_eval.eval lookup e

let rec constant_table (ctx : context) (decls : decl list) : table =
  let table = Hashtbl.create 16 in
  List.iter
    (fun (decl : decl) ->
      if Hashtbl.mem table decl.name then fail "constant %s is declared twice" decl.name;
      Hashtbl.replace table decl.name (lazy (constant_value ctx table decl)))
    decls;
  table

and constant_value (ctx : context) (table : table) (decl : decl) : Const_eval.value =
  let init =
    match decl.init with
    | Some init -> init
    | None -> fail "constant %s has no value" decl.name
  in
  let raw = eval_constant (lookup_constant ctx table) init in
  let number = raw.Const_eval.number in
  let fitted width =
    if number < 0 || (width < Sys.int_size - 1 && number >= 1 lsl width) then
      fail "constant %s = %d does not fit in %d bits" decl.name number width;
    { Const_eval.number; width = Some width }
  in
  match decl.dtype with
  | None -> raw
  | Some dtype -> (
      match dtype.base with
      | Integer -> { Const_eval.number; width = None }
      | Logic | Bit | Implicit ->
                check_plain dtype;
                fitted (packed_width ctx table (Some dtype))
      | Named _ | Enum _ -> fail "constant %s has an unsupported type" decl.name)

and packed_width (ctx : context) (table : table) (dtype : data_type option) : int =
  List.fold_left
    (fun width dimension ->
      if dimension > 4096 / width then fail "a packed value wider than 4096 bits is not supported yet";
      width * dimension)
    1 (packed_dimensions ctx table dtype)

and packed_dimensions (ctx : context) (table : table) (dtype_option : data_type option) : int list =
  match dtype_option with
  | None -> []
  | Some dtype ->
      check_plain dtype;
      let dimension = function
        | Range (msb, lsb) -> range_width ctx table msb lsb
        | Count _ -> fail "an unpacked dimension cannot be part of a packed type"
      in
      List.map dimension dtype.packed

and range_width (ctx : context) (table : table) (msb : expr) (lsb : expr) : int =
  let bound e = (eval_constant (lookup_constant ctx table) e).Const_eval.number in
  let high = bound msb in
  let low = bound lsb in
  if low <> 0 then fail "packed ranges must end at bit 0, but this one ends at bit %d" low;
  if high < 0 then fail "the packed range [%d:%d] is empty" high low;
  if high > 4095 then fail "a packed dimension wider than 4096 bits is not supported yet";
  high + 1

and lookup_constant (ctx : context) (table : table) (name : string) : Const_eval.value =
  match constant_in ctx table name with
  | Some value -> value
  | None -> fail "%s is not a constant" name

and constant_in (ctx : context) (table : table) (name : string) : Const_eval.value option =
  match split_qualified name with
  | Some (package, member) -> Some (package_constant ctx package member)
  | None -> Option.map Lazy.force (Hashtbl.find_opt table name)

and package_constant (ctx : context) (package : string) (member : string) : Const_eval.value =
  match Hashtbl.find_opt (package_table ctx package) member with
  | Some value -> Lazy.force value
  | None -> fail "package %s has no constant %s" package member

and package_table (ctx : context) (package : string) : table =
  match Hashtbl.find_opt ctx.package_tables package with
  | Some table -> table
  | None -> (
      match Hashtbl.find_opt ctx.packages package with
      | None -> fail "package %s is not in the sources" package
      | Some definition ->
          let table = constant_table ctx (local_params definition.pitems) in
          Hashtbl.replace ctx.package_tables package table;
          table)

(* Generate conditions use a deliberately checked subset: nonnegative integers, no
   implicit wrapping, and no unknown bits. The ordinary constant tables remain separate
   so accepting a branch never relies on an unchecked intermediate integer overflow.
   Complement and signed size casts require SV's contextual sizing; reject them rather
   than choosing a branch using an incorrectly self-sized or unsigned value. *)
let rec generate_constant ctx constants expression =
  let evaluate = generate_constant ctx constants in
  let checked operator (value : Const_eval.value) =
    if value.Const_eval.number < 0 || (value.Const_eval.width = None && value.Const_eval.number > 0x7fff_ffff) then
      fail "constant arithmetic overflow in %s" operator;
    value
  in
  let boolean condition = { Const_eval.number = (if condition then 1 else 0); width = Some 1 } in
  match expression with
  | Number text -> checked text (Const_eval.parse_literal text)
  | Name name -> generate_lookup ctx constants name
  | Unary ("!", operand) -> boolean ((evaluate operand).Const_eval.number = 0)
  | Unary ("+", operand) -> evaluate operand
  | Binary (operator, left, right) ->
      let first = evaluate left and second = evaluate right in
      let x = first.Const_eval.number and y = second.Const_eval.number in
      (match operator with
      | "==" -> boolean (x = y)
      | "!=" -> boolean (x <> y)
      | "<" -> boolean (x < y)
      | "<=" -> boolean (x <= y)
      | ">" -> boolean (x > y)
      | ">=" -> boolean (x >= y)
      | "&&" -> boolean (x <> 0 && y <> 0)
      | "||" -> boolean (x <> 0 || y <> 0)
      | "+" | "-" | "*" | "/" | "%" ->
          checked operator
            (eval_constant
               (function "left" -> first | "right" -> second | name -> generate_lookup ctx constants name)
               (Binary (operator, Name "left", Name "right")))
      | "<<" | ">>" ->
          let bits = Option.value first.Const_eval.width ~default:31 in
          if y >= bits || (operator = "<<" && x > ((1 lsl bits) - 1) lsr y) then
            fail "constant arithmetic overflow in %s" operator;
          checked operator { first with Const_eval.number =
            (if operator = "<<" then x lsl y else x lsr y) }
      | "&" | "|" | "^" ->
          let width =
            match (first.Const_eval.width, second.Const_eval.width) with
            | Some a, Some b -> Some (max a b)
            | Some _, None | None, _ -> None
          in
          let number = match operator with "&" -> x land y | "|" -> x lor y | _ -> x lxor y in
          checked operator { Const_eval.number; width }
      | _ -> fail "constant operator %s is not supported in a generate condition" operator)
  | Conditional (condition, yes, no) ->
      let test = evaluate condition in
      let first = evaluate yes and second = evaluate no in
      if first.Const_eval.width <> second.Const_eval.width then
        fail "constant conditional branches with different sizes are not supported";
      if test.Const_eval.number <> 0 then first else second
  | Call ("$clog2", [ operand ]) ->
      let number = (evaluate operand).Const_eval.number in
      let rec bits remaining = if remaining <= 0 then 0 else 1 + bits (remaining lsr 1) in
      { Const_eval.number = bits (number - 1); width = None }
  | Cast (Cast_size size, operand) ->
      let width = (evaluate size).Const_eval.number in
      if width < 1 || width > 60 then fail "constant cast width must be in 1 to 60";
      let value = evaluate operand in
      if value.Const_eval.width = None then
        fail "signed size casts are not supported in a generate condition";
      { Const_eval.number = value.Const_eval.number land ((1 lsl width) - 1); width = Some width }
  | Unary (operator, _) -> fail "constant operator %s is not supported in a generate condition" operator
  | String_lit _ | Index _ | Part _ | Indexed _ | Concat _ | Replicate _ | Call _
  | Cast ((Cast_signed | Cast_unsigned), _) ->
      fail "this generate condition is not a supported constant integer"

and generate_lookup ctx constants name =
  let value =
    match split_qualified name with
    | None -> Hashtbl.find_opt constants name
    | Some (package, member) -> Hashtbl.find_opt (generate_package_table ctx package) member
  in
  match value with
  | Some constant -> Lazy.force constant
  | None -> fail "%s is not a constant" name

and generate_package_table ctx package =
  match Hashtbl.find_opt ctx.generate_package_tables package with
  | Some constants -> constants
  | None ->
      let definition =
        match Hashtbl.find_opt ctx.packages package with
        | Some value -> value
        | None -> fail "package %s is not in the sources" package
      in
      let declarations = local_params definition.pitems in
      let constants = generate_table ctx None (List.map (fun (decl : decl) -> decl.name) declarations) declarations in
      Hashtbl.add ctx.generate_package_tables package constants;
      constants

and generate_table ctx parent bindings declarations =
  let constants = match parent with None -> Hashtbl.create 16 | Some table -> Hashtbl.copy table in
  List.iter (Hashtbl.remove constants) bindings;
  List.iter
    (fun (decl : decl) -> Hashtbl.add constants decl.name (lazy (generate_value ctx constants decl)))
    declarations;
  constants

and generate_value ctx constants (decl : decl) =
  let expression =
    match decl.init with Some value -> value | None -> fail "constant %s has no value" decl.name
  in
  let raw = generate_constant ctx constants expression in
  match decl.dtype with
  | None -> raw
  | Some { base = Integer; packed = []; _ } ->
      if raw.Const_eval.number > 0x7fff_ffff then fail "constant %s does not fit in a nonnegative signed int" decl.name;
      { raw with Const_eval.width = None }
  | Some ({ base = Logic | Bit | Implicit; _ } as dtype) ->
      check_plain dtype;
      List.iter
        (function
          | Range (high, low) ->
              ignore (generate_constant ctx constants high);
              ignore (generate_constant ctx constants low)
          | Count _ -> fail "an unpacked dimension cannot be part of a packed type")
        dtype.packed;
      let width = packed_width ctx constants (Some dtype) in
      if width < Sys.int_size - 1 && raw.Const_eval.number >= 1 lsl width then
        fail "constant %s does not fit in %d bits" decl.name width;
      { raw with Const_eval.width = Some width }
  | Some { base = Integer; packed = _ :: _; _ }
  | Some { base = Named _ | Enum _; _ } ->
      fail "constant %s has an unsupported generate type" decl.name

let lexical_table ctx parent bindings declarations =
  let constants = match parent with None -> Hashtbl.create 16 | Some table -> Hashtbl.copy table in
  List.iter (Hashtbl.remove constants) bindings;
  List.iter
    (fun (decl : decl) -> Hashtbl.add constants decl.name (lazy (constant_value ctx constants decl)))
    declarations;
  constants

type selected_scope = {
  selected_constants : table;
  selected_checked_constants : table;
  selected_bindings : string list;
  selected_items : selected_item list;
}
and selected_item =
  | Direct_item of item
  | Nested_scope of selected_scope

let scope_bindings items =
  List.concat_map
    (function
      | Decl_item decl -> [ decl.name ]
      | Instance_item { instance_name; _ } -> [ instance_name ]
      | Generate_for_item { label; _ } | Generate_block_item { label; _ } -> Option.to_list label
      | Generate_if_item { then_branch; else_branch; _ } ->
          List.sort_uniq String.compare
            (Option.to_list then_branch.branch_label
             @ (match else_branch with None -> [] | Some branch -> Option.to_list branch.branch_label))
      | Assign_item _ | Always_ff_item _ | Always_comb_item _ | System_item _ -> [])
    items

(* A selected branch remains a lexical scope. Its constants capture that scope, not
   whichever child later forces them. Only the chosen branch is visited. *)
let rec select_scope ctx parent bindings declarations items =
  let seen = Hashtbl.create 16 in
  List.iter
    (fun name ->
      if Hashtbl.mem seen name then fail "%s is declared twice" name;
      Hashtbl.add seen name ())
    bindings;
  let ordinary_parent = Option.map fst parent and checked_parent = Option.map snd parent in
  let constants = lexical_table ctx ordinary_parent bindings declarations in
  let checked = generate_table ctx checked_parent bindings declarations in
  let nested body =
    select_scope ctx (Some (constants, checked)) (scope_bindings body) (local_params body) body
  in
  let selected_items =
    List.concat_map
      (function
        | Generate_if_item { condition; then_branch; else_branch; _ } ->
            let branch =
              if (generate_constant ctx checked condition).Const_eval.number <> 0 then Some then_branch
              else else_branch
            in
            (match branch with None -> [] | Some value -> [ Nested_scope (nested value.branch_body) ])
        | Generate_block_item { body; _ } -> [ Nested_scope (nested body) ]
        | Generate_for_item { genvar; start; condition; step; body; comments; _ } ->
            if List.mem genvar bindings || Hashtbl.mem constants genvar then
              fail "generate variable %s shadows an existing name" genvar;
            let bound value = (generate_constant ctx checked value).Const_eval.number in
            let stop = match condition with
              | Binary ("<", Name variable, limit)
                when variable = genvar && step = (Name genvar, Binary ("+", Name genvar, Number "1")) -> bound limit
              | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
              | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
                  fail "generate loops require constant bounds, <, and a unit increment" in
            let first = bound start in
            if first < 0 || stop < first || stop - first > 1024 then
              fail "generate loops require 0 to 1024 ascending iterations";
            List.init (stop - first) (fun offset ->
              let iteration = lazy { Const_eval.number = first + offset; width = None } in
              let ordinary = Hashtbl.copy constants and validated = Hashtbl.copy checked in
              Hashtbl.add ordinary genvar iteration;
              Hashtbl.add validated genvar iteration;
              let selection = select_scope ctx (Some (ordinary, validated))
                (scope_bindings body) (local_params body) body in
              let annotated = if offset <> 0 || comments = [] then selection else
                { selection with selected_items = List.map (function
                    | Direct_item (Always_ff_item process) ->
                        Direct_item (Always_ff_item { process with comments = comments @ process.comments })
                    | (Nested_scope _ | Direct_item (Decl_item _ | Assign_item _ | Always_comb_item _
                        | Instance_item _ | Generate_for_item _ | Generate_if_item _
                        | Generate_block_item _ | System_item _)) as item -> item) selection.selected_items } in
              Nested_scope annotated)
        | (Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _
          | Instance_item _ | System_item _) as item -> [ Direct_item item ])
      items
  in
  { selected_constants = constants; selected_checked_constants = checked;
    selected_bindings = bindings; selected_items }

let select_module ctx (m : module_def) =
  let m = resolve_enum_types m in
  let parameters = List.map (fun (decl : decl) -> decl.name) m.mparams in
  let ports = List.map (fun (port : port) -> port.pname) m.mports in
  select_scope ctx None (parameters @ ports @ scope_bindings m.mitems)
    (m.mparams @ local_params m.mitems) m.mitems

type role =
  | Input_signal
  | Output_signal
  | Net_signal

type signal = {
  sig_rtl : string;
  sig_spade : string;
  mutable sig_width : int;
  mutable sig_length : int option;  (** An internal word array, not a flattened vector. *)
  sig_packed : int list;  (** Empty for scalars; outer-to-inner sizes otherwise. *)
  sig_variable : bool;
  sig_signed : bool;
  mutable sig_bitwise : bool;  (** Flatten only nets with sub-word drivers. *)

  sig_role : role;
  sig_comments : string list;
}

type scope = {
  sc_ctx : context;
  sc_prefix : string;
  sc_constants : table;
  sc_checked_constants : table;
  sc_signals : (string, signal) Hashtbl.t;
  sc_order : signal list ref;  (** Declaration order, latest first. *)
  sc_spade_names : (string, unit) Hashtbl.t;
  sc_elements : (string, bool array) Hashtbl.t;  (** Driven bits, keyed by unique Spade name. *)
  sc_whole : (string, unit) Hashtbl.t;  (** Whole drivers, keyed by unique Spade name. *)
  sc_clocks : string list;
  sc_extra : pending list ref;
  sc_dependencies : (string, string list) Hashtbl.t;
}

(* One let or instance, with the names it defines and the names it reads. *)
and pending = {
  pending_produces : string list;
  pending_reads : string list;
  pending_stmt : Ir.stmt;
}

type child_port = {
  cp_rtl : string;
  cp_direction : direction;
  cp_width : int;
  cp_clock : bool;
  cp_default : Ir.expr option;
}

let element_name (signal : signal) (bit : int) : string =
  signal.sig_spade ^ "_" ^ string_of_int bit

let element_count (signal : signal) : int =
  if signal.sig_bitwise then signal.sig_width else match signal.sig_packed with
  | count :: _ -> count
  | [] -> fail "a packed select has no remaining dimension"

let element_ty (signal : signal) : Ir.ty =
  if signal.sig_bitwise then Ir.Bool else ty_of_width (match signal.sig_length with
    | Some _ -> signal.sig_width
    | None -> signal.sig_width / element_count signal)

let element_kind (signal : signal) : string =
  if List.length signal.sig_packed = 1 then "bit" else "word"

let find_signal (scope : scope) (name : string) : signal =
  match Hashtbl.find_opt scope.sc_signals name with
  | Some signal -> signal
  | None -> fail "%s is not declared" name

let declare (scope : scope) ?(length = None) ~packed ?(variable = true) ?(two_state = false) ?(signed = false)
    ~(rtl : string) ~(width : int) ~(role : role) ~(comments : string list) () : unit =
  if two_state && scope.sc_clocks <> [] then
    fail "bit signal %s in a sequential module requires unsupported two-state coercion and zero initialisation" rtl;
  if Hashtbl.mem scope.sc_signals rtl then fail "%s is declared twice" rtl;
  let base = scope.sc_prefix ^ spade_name rtl in
  let rec available suffix =
    let candidate = if suffix = 0 then base else base ^ "_" ^ string_of_int suffix in
    if Hashtbl.mem scope.sc_spade_names candidate then available (suffix + 1) else candidate
  in
  let spade = if scope.sc_prefix = "" then base else available 0 in
  if Hashtbl.mem scope.sc_spade_names spade then fail "%s is already a name in the Spade output" spade;
  let signal =
    { sig_rtl = rtl; sig_spade = spade; sig_width = width; sig_length = length;
      sig_packed = packed; sig_variable = variable; sig_signed = signed; sig_bitwise = false;
      sig_role = role; sig_comments = source_comments comments }
  in
  Hashtbl.replace scope.sc_signals rtl signal;
  Hashtbl.replace scope.sc_spade_names spade ();
  scope.sc_order := signal :: !(scope.sc_order)

let declare_port (scope : scope) (port : port) : unit =
  let role =
    match port.direction with
    | Input -> Input_signal
    | Output -> Output_signal
    | Inout -> fail "inout port %s is not supported yet" port.pname
  in
  let width = packed_width scope.sc_ctx scope.sc_constants (Some port.ptype) in
  let packed = packed_dimensions scope.sc_ctx scope.sc_constants (Some port.ptype) in
  declare scope ~packed ~two_state:(port.ptype.base = Bit) ~rtl:port.pname ~width ~role
    ~comments:port.port_comments ()

let array_length ?(unpacked = false) scope dimension =
  let integer e = (eval_constant (lookup_constant scope.sc_ctx scope.sc_constants) e).Const_eval.number in
  let length =
    match dimension with
    | Count n -> integer n
    | Range (high, low) ->
        let left = integer high and right = integer low in
        if right = 0 then left + 1
        else if unpacked && left = 0 then right + 1
        else fail "array ranges must end at index 0"
  in
  if length < 1 || length > 1024 then fail "array length must be in 1 to 1024";
  length

let declare_decl (scope : scope) (decl : decl) : unit =
  match decl.kind with
  | Wire | Var ->
      if decl.kind = Var && decl.init <> None then
        fail "%s is initialised in its declaration; use a continuous assign instead" decl.name;
      let signed = Option.fold ~none:false ~some:(fun dtype -> dtype.dsigned) decl.dtype in
      let unsigned_dtype = Option.map (fun dtype -> { dtype with dsigned = false }) decl.dtype in
      let dtype, length, packed =
        match (unsigned_dtype, decl.unpacked) with
        | Some dtype, [] -> (
            match dtype.packed with
            | [ outer; inner ] when decl.kind = Var ->
                (match outer with
                | Count _ -> fail "an unpacked dimension cannot be part of a packed type"
                | Range _ -> ());
                let count = array_length scope outer in
                let element_type = Some { dtype with packed = [ inner ] } in
                let element_width = packed_width scope.sc_ctx scope.sc_constants element_type in
                (element_type, Some count, [ count; element_width ])
            | _ ->
                (unsigned_dtype, None, packed_dimensions scope.sc_ctx scope.sc_constants unsigned_dtype))
        | Some { packed = _ :: _ :: _; _ }, [ _ ] ->
            fail "multi-dimensional packed elements of unpacked arrays are not supported yet"
        | _, [ dimension ] ->
            (unsigned_dtype, Some (array_length ~unpacked:true scope dimension),
             packed_dimensions scope.sc_ctx scope.sc_constants unsigned_dtype)
        | _, [] -> (unsigned_dtype, None, [])
        | _ -> fail "%s has more than one unpacked dimension" decl.name
      in
      if length <> None && (decl.kind <> Var || decl.init <> None) then
        fail "array %s must be an uninitialised variable" decl.name;
      let width = packed_width scope.sc_ctx scope.sc_constants dtype in
      let two_state = match dtype with Some dtype -> dtype.base = Bit | None -> false in
      declare scope ~length ~packed ~variable:(decl.kind = Var) ~two_state ~signed ~rtl:decl.name ~width ~role:Net_signal
        ~comments:decl.comments ()
  | Param -> fail "parameter %s in a module body is not supported yet" decl.name
  | Local_param -> ()
  | Genvar -> fail "genvar %s is not supported yet" decl.name
  | Typedef ->
      (match decl.dtype with
      | Some { base = Enum (_, members); _ } ->
          let values = Hashtbl.create 8 in
          List.iter (fun member ->
            let value = (generate_lookup scope.sc_ctx scope.sc_checked_constants member.member_name).Const_eval.number in
            if Hashtbl.mem values value then fail "enum %s has duplicate value %d" decl.name value;
            Hashtbl.add values value ()) members
      | Some { base = Logic | Bit | Integer | Named _ | Implicit; _ } | None ->
          fail "typedef %s is not supported yet" decl.name)

let declare_items (scope : scope) (items : item list) : unit =
  List.iter
    (fun (item : item) ->
      match item with
      | Decl_item decl -> declare_decl scope decl
      | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
      | Generate_if_item _ | Generate_block_item _ | System_item _ ->
          ())
    items

(* The identifier when an expression is a plain signal name. *)
let plain_name (e : expr) : string option =
  match e with
  | Name name -> Some name
  | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _
  | Concat _ | Replicate _ | Cast _ | Call _ ->
      None


(* Partial drivers get one let per outer packed element and one concatenated whole value.
   Recording their shape before lowering lets sibling elements depend on each other without
   introducing a false whole-vector combinational loop. Packed storage may have disjoint
      continuous word drivers, but cannot mix continuous and sequential ownership. *)
let rec target_name = function
  | Name name -> Some name
  | Index (base, _) | Part (base, _, _) | Indexed (base, _, _, _) -> target_name base
  | Number _ | String_lit _ | Unary _ | Binary _ | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> None

let mark_element_target (scope : scope) lhs : unit =
  match (match lhs with Name _ -> None
    | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
    | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> target_name lhs) with
  | None -> ()
  | Some name ->
      let signal = find_signal scope name in
      if signal.sig_length <> None && List.length signal.sig_packed <> 2 then
        fail "continuous unpacked array writes are not supported";
      let count = element_count signal in
      if (count > 1 || signal.sig_length <> None || signal.sig_bitwise)
         && not (Hashtbl.mem scope.sc_elements signal.sig_spade) then begin
        for index = 0 to count - 1 do
          let element = element_name signal index in
          if Hashtbl.mem scope.sc_spade_names element then
            fail "%s %d of %s would be named %s, which is already a name"
              (element_kind signal) index name element
        done;
        Hashtbl.replace scope.sc_elements signal.sig_spade (Array.make count false);
        for index = 0 to count - 1 do
          Hashtbl.replace scope.sc_spade_names (element_name signal index) ()
        done
      end

let mark_elements scope items =
  List.iter (function
    | Assign_item { lhs; _ } -> mark_element_target scope lhs
    | Decl_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
    | Generate_if_item _ | Generate_block_item _ | System_item _ -> ()) items

(* Every reference to a Spade name that a unit reads, and the names of a vector's bits. *)
let rec references (e : Ir.expr) : string list =
  match e with
  | Ir.Lit _ -> []
  | Ir.Ref name -> [ name ]
  | Ir.Index (name, index) -> name :: references index
  | Ir.Array values -> List.concat_map references values
  | Ir.Unop (_, operand) | Ir.Truncate (_, operand) -> references operand
  | Ir.Binop (_, left, right) | Ir.Concat (left, right) -> references left @ references right
  | Ir.Mux (condition, when_true, when_false) ->
      references condition @ references when_true @ references when_false

let fill_value ty one =
  if not one then Ir.Lit (ty, 0)
  else if width_of_ty ty <= 60 then Ir.Lit (ty, (1 lsl width_of_ty ty) - 1)
  else Ir.Unop (Ir.Bit_not, Ir.Lit (ty, 0))

let is_fill = function
  | Number "'0" | Number "'1" -> true
  | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
  | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> false

let literal width number : Ir.expr * Ir.ty =
  let ty = ty_of_width width in
  (Ir.Lit (ty, number), ty)

(* concat takes two vectors, so a list is nested to the right. A one-bit operand is converted with
   an if, since Spade does not concatenate bools. *)
let concatenate (items : (Ir.expr * Ir.ty) list) : Ir.expr * Ir.ty =
  match items with
  | [] -> fail "an empty concatenation"
  | [ single ] -> single
  | _ :: _ :: _ ->
      let bits =
        List.map
          (fun (value, ty) ->
            match ty with
            | Ir.Bool -> (Ir.Mux (value, Ir.Lit (Ir.Uint 1, 1), Ir.Lit (Ir.Uint 1, 0)), 1)
            | Ir.Uint width -> (value, width))
          items
      in
      let total = List.fold_left (fun sum (_, width) -> sum + width) 0 bits in
      if total > 4096 then fail "a concatenation of %d bits is not supported yet" total;
      let rec nest = function
        | [] -> fail "an empty concatenation"
        | [ (value, _) ] -> value
        | (value, _) :: rest -> Ir.Concat (value, nest rest)
      in
      (nest bits, Ir.Uint total)

let constant_index (scope : scope) (e : expr) : int =
  (generate_constant scope.sc_ctx scope.sc_checked_constants e).Const_eval.number

let rec is_constant scope = function
  | Name name -> not (Hashtbl.mem scope.sc_signals name)
  | Number _ -> true
  | Unary (_, e) | Cast (_, e) -> is_constant scope e
  | Binary (_, a, b) -> is_constant scope a && is_constant scope b
  | Call (_, args) -> List.for_all (is_constant scope) args
  | String_lit _ | Index _ | Part _ | Indexed _ | Conditional _ | Concat _ | Replicate _ -> false

let index_width length =
  let rec bits n = if n <= 0 then 0 else 1 + bits (n lsr 1) in
  bits (length - 1)

let data_signal scope name =
  let signal = find_signal scope name in
  if List.mem signal.sig_spade scope.sc_clocks then fail "clock %s cannot be used as data" name;
  signal

(* Packed arrays keep SV's least-significant word at index zero; unpacked arrays have no
   aggregate integer view. Storage still uses Spade arrays so existing memory lowering is unchanged. *)
let is_packed_array signal =
  signal.sig_length <> None && List.length signal.sig_packed = 2

let rec packed_shape scope = function
  | Name name ->
      let signal = data_signal scope name in
      if signal.sig_length <> None && not (is_packed_array signal) then
        fail "whole-array values are not supported: %s" name;
      signal.sig_packed
  | Index (Name name, _) when (data_signal scope name).sig_length <> None ->
      let signal = data_signal scope name in
      if is_packed_array signal then List.tl signal.sig_packed else signal.sig_packed
  | Index (base, _) -> (
      match packed_shape scope base with
      | [] -> fail "a packed select has no remaining dimension"
      | _ :: rest -> rest)
  | Part _ | Indexed _ -> fail "selects after a part select are not supported"
  | Number _ | String_lit _ | Unary _ | Binary _ | Conditional _
  | Concat _ | Replicate _ | Cast _ | Call _ ->
      fail "packed selects require a signal or another packed select"

and part_bounds scope base high low =
  let first = constant_index scope high in
  let last = constant_index scope low in
  match packed_shape scope base with
  | [] -> fail "a packed select has no remaining dimension"
  | count :: rest ->
      if last < 0 || first < last || first >= count then
        fail "part select [%d:%d] is outside a descending packed dimension of %d elements"
          first last count;
      (first, last, rest)

let packed_slice value ty offset width =
  let source_width = width_of_ty ty in
  if offset = 0 && width = source_width then (value, ty)
  else
    let shifted = Ir.Binop (Ir.Shift_right, value, Ir.Lit (Ir.Uint source_width, offset)) in
    if width = 1 then
      let masked = Ir.Binop (Ir.Bit_and, shifted, Ir.Lit (Ir.Uint source_width, 1)) in
      (Ir.Binop (Ir.Not_equal, masked, Ir.Lit (Ir.Uint source_width, 0)), Ir.Bool)
    else (Ir.Truncate (width, shifted), Ir.Uint width)

(* Signals are unsigned, but size casts inherit their operand's signedness, including
   through conditionals. Checked constants exclude inherited signed casts and invalid ints. *)
let rec has_signed_type scope = function
  | Number ("'0" | "'1") -> false
  | Number text -> (Const_eval.parse_literal text).Const_eval.width = None
  | Name name ->
      (match Hashtbl.find_opt scope.sc_signals name with
      | Some signal -> signal.sig_signed
      | None -> (generate_lookup scope.sc_ctx scope.sc_checked_constants name).Const_eval.width = None)
  | Cast (Cast_size _, operand) -> has_signed_type scope operand
  | Cast (Cast_signed, _) -> true
  | Cast (Cast_unsigned, _) -> false
  | Conditional (_, yes, no) -> has_signed_type scope yes && has_signed_type scope no
  | Unary (("!" | "&" | "|" | "^" | "~&" | "~|" | "~^" | "^~"), _) -> false
  | Unary (_, operand) -> has_signed_type scope operand
  | Binary (("==" | "!=" | "===" | "!==" | "<" | "<=" | ">" | ">=" | "&&" | "||"), _, _) -> false
  | Binary (("<<" | ">>" | "<<<" | ">>>"), left, _) -> has_signed_type scope left
  | Binary (_, left, right) -> has_signed_type scope left && has_signed_type scope right
  | Call _ -> true
  | String_lit _ | Index _ | Part _ | Indexed _ | Concat _ | Replicate _ -> false

(* Constant folding must also inspect inner casts: a later truncation need not remove
   every bit introduced by an incorrectly zero-extended signed intermediate. *)
let rec check_constant_widening scope = function
  | Cast (Cast_size size, operand) ->
      check_constant_widening scope operand;
      let lookup = generate_lookup scope.sc_ctx scope.sc_checked_constants in
      let width = (generate_constant scope.sc_ctx scope.sc_checked_constants size).Const_eval.number in
      let source_width = Option.value (eval_constant lookup operand).Const_eval.width ~default:32 in
      if width > source_width && has_signed_type scope operand then
        fail "widening a signed expression is not supported"
  | (Number _ | Name _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
    | Conditional _ | Concat _ | Replicate _ | Call _
    | Cast ((Cast_signed | Cast_unsigned), _)) as expression ->
      ignore (generate_constant scope.sc_ctx scope.sc_checked_constants expression)

let rec static_selection scope = function
  | Name _ -> true
  | Index (base, index) -> static_selection scope base && is_constant scope index
  | Part (base, high, low) -> static_selection scope base && is_constant scope high && is_constant scope low
  | Indexed (base, start, _, width) -> static_selection scope base && is_constant scope start && is_constant scope width
  | Number _ | String_lit _ | Unary _ | Binary _ | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> false

let rec selected_location scope = function
  | Name name -> (data_signal scope name, 0, (data_signal scope name).sig_width)
  | Index (base, index) ->
      let signal, offset, _ = selected_location scope base in
      let count, rest = match packed_shape scope base with
        | [] -> fail "a packed select has no remaining dimension" | count :: rest -> count, rest in
      let position = constant_index scope index in
      if position < 0 || position >= count then fail "packed select index is outside its dimension";
      let stride = List.fold_left ( * ) 1 rest in
      signal, offset + position * stride, stride
  | Part (base, high, low) ->
      let signal, offset, _ = selected_location scope base in
      let first, last, rest = part_bounds scope base high low in
      let stride = List.fold_left ( * ) 1 rest in
      signal, offset + last * stride, (first - last + 1) * stride
  | Indexed (base, start, up, width) ->
      let size = constant_index scope width in
      if size < 1 then fail "indexed part select width must be positive";
      let first = constant_index scope start in
      let low = if up then first else first - size + 1 in
      selected_location scope (Part (base, Number (string_of_int (low + size - 1)), Number (string_of_int low)))
  | Number _ | String_lit _ | Unary _ | Binary _ | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
      fail "packed selects require a signal"

let rec context_arithmetic = function
  | Binary (("+" | "-" | "*"), _, _) -> true
  | Binary (("&" | "|" | "^"), a, b) -> context_arithmetic a || context_arithmetic b
  | Unary ("~", value) -> context_arithmetic value
  | Conditional (_, a, b) -> context_arithmetic a || context_arithmetic b
  | Number _ | Name _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
  | Concat _ | Replicate _ | Cast _ | Call _ -> false

(* Only explicit runtime signed values have implemented sign-extension. Inherited
   signed size casts over constants/conditionals keep the established fail-closed guard. *)
let rec runtime_signed scope = function
  | Name name -> Option.fold ~none:false ~some:(fun signal -> signal.sig_signed) (Hashtbl.find_opt scope.sc_signals name)
  | Cast (Cast_signed, operand) -> not (is_constant scope operand)
  | Cast (Cast_size _, operand) -> runtime_signed scope operand
  | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
  | Conditional _ | Concat _ | Replicate _ | Cast (Cast_unsigned, _) | Call _ -> false

let rec lower ?expected (scope : scope) (e : expr) : Ir.expr * Ir.ty =
  match e with
  | Number (("'0" | "'1") as text) ->
      (match expected with
      | Some ty -> (fill_value ty (text = "'1"), ty)
      | None -> fail "fill literal %s needs a checked target or peer width" text)
  | Number text -> (
      let value = Const_eval.parse_literal text in
      match value.Const_eval.width with
      | Some width -> literal width value.Const_eval.number
      | None -> fail "the literal %s needs a size, such as 4'd%d" text value.Const_eval.number)
  | String_lit text -> fail "the string %s is not supported" text
  | Name name -> reference scope name
  | (Index _ | Part _ | Indexed _) when static_selection scope e
      && (match target_name e with Some name -> (data_signal scope name).sig_bitwise | None -> false) ->
      let signal, offset, width = selected_location scope e in
      concatenate (List.init width (fun bit ->
        Ir.Ref (element_name signal (offset + width - bit - 1)), Ir.Bool))
  | Index (Name name, index) -> bit_select scope name index
  | Index (base, index) -> packed_index scope base index
  | Part (base, high, low) ->
      let first, last, rest = part_bounds scope base high low in
      (match base with
      | Name name when Hashtbl.mem scope.sc_elements (find_signal scope name).sig_spade ->
          concatenate
            (List.init (first - last + 1) (fun position ->
                 bit_select scope name (Number (string_of_int (first - position)))))
      | Name _ | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
      | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
          let stride = List.fold_left ( * ) 1 rest in
          let value, ty = lower scope base in
          packed_slice value ty (last * stride) ((first - last + 1) * stride))
  | Indexed (base, start, ascending, width) ->
      let count = match packed_shape scope base with
        | [] -> fail "a packed select has no remaining dimension"
        | count :: _ -> count in
      let size = constant_index scope width in
      if size < 1 || size > count then
        fail "indexed part select width must be in 1 to %d" count;
      if not (is_constant scope start) then
        fail "dynamic indexed part selects are not supported yet";
      let position = constant_index scope start in
      let low = if ascending then position else position - size + 1 in
      if position < 0 || position >= count || low < 0 || low > count - size then
        fail "indexed part select is outside a descending packed dimension of %d elements" count;
      lower scope (Part (base, Number (string_of_int (low + size - 1)), Number (string_of_int low)))
  | Unary (operator, operand) -> unary scope operator operand
  | Binary _ when is_constant scope e ->
      let value = generate_constant scope.sc_ctx scope.sc_checked_constants e in
      (match value.Const_eval.width with
      | Some width -> literal width value.Const_eval.number
      | None -> fail "a constant runtime expression needs an explicit size")
  | Binary (operator, left, right) -> binary ?expected scope operator left right
  | Conditional (condition, when_true, when_false) -> conditional ?expected scope condition when_true when_false
  | Concat items -> concatenate (List.map (lower scope) items)
  | Replicate (count, items) -> replicate scope count items
  | Cast (Cast_size _, _) when is_constant scope e ->
      check_constant_widening scope e;
      let value = eval_constant (generate_lookup scope.sc_ctx scope.sc_checked_constants) e in
      literal (Option.get value.Const_eval.width) value.Const_eval.number
  | Cast (Cast_size size, operand) ->
      let width = constant_index scope size in
      if width < 1 || width > 4096 then fail "runtime cast width must be in 1 to 4096";
      let value, ty = lower scope operand in
      let source_width = width_of_ty ty in
      if width = source_width then (value, ty)
      else if width < source_width then packed_slice value ty 0 width
      else begin
        if has_signed_type scope operand && not (runtime_signed scope operand) then
          fail "widening a signed expression is not supported";
        if context_arithmetic operand then
          fail "widening an arithmetic expression requires unsupported context sizing";
        let extension_ty = Ir.Uint (width - source_width) in
        let extension = if runtime_signed scope operand then
          let sign = fst (packed_slice value ty (source_width - 1) 1) in
          Ir.Mux (sign, fill_value extension_ty true, Ir.Lit (extension_ty, 0))
          else Ir.Lit (extension_ty, 0) in
        concatenate [ (extension, extension_ty); (value, ty) ]
      end
  | Cast ((Cast_signed | Cast_unsigned), operand) -> lower ?expected scope operand
  | Call (name, _) -> fail "%s is not supported yet" name

and lower_pair ?expected scope left right =
  if is_fill left && not (is_fill right) then
    let b, tb = lower ?expected scope right in
    let a, ta = lower ~expected:tb scope left in
    ((a, ta), (b, tb))
  else
    let a, ta = lower ?expected scope left in
    let b, tb = lower ~expected:ta scope right in
    ((a, ta), (b, tb))

and reference (scope : scope) (name : string) : Ir.expr * Ir.ty =
  match Hashtbl.find_opt scope.sc_signals name with
  | Some _ ->
      let signal = data_signal scope name in
      (match signal.sig_length with
      | Some length when is_packed_array signal ->
          if length > 4096 / signal.sig_width then
            fail "a packed value wider than 4096 bits is not supported yet";
          concatenate
            (List.init length (fun position ->
                 (Ir.Index (signal.sig_spade,
                    Ir.Lit (Ir.Uint (index_width length), length - position - 1)),
                  ty_of_width signal.sig_width)))
      | Some _ -> fail "whole-array values are not supported: %s" name
      | None -> (Ir.Ref signal.sig_spade, ty_of_width signal.sig_width))
  | None -> (
      match constant_in scope.sc_ctx scope.sc_constants name with
      | None -> fail "%s is not declared" name
      | Some value -> (
          match value.Const_eval.width with
          | Some width -> literal width value.Const_eval.number
          | None -> fail "constant %s has no size; declare it with a type such as logic [3:0]" name))

(* A bit of a vector is a shift and a mask, since Spade does not index a uint. A bit of an
   element-driven vector is that bit's own let. *)
and bit_select (scope : scope) (name : string) (index : expr) : Ir.expr * Ir.ty =
  let signal = data_signal scope name in
  match signal.sig_length with
  | Some length ->
      let address, position = array_index scope name length index in
      (match position with
      | Some element when Hashtbl.mem scope.sc_elements signal.sig_spade ->
          (Ir.Ref (element_name signal element), ty_of_width signal.sig_width)
      | Some _ | None -> (Ir.Index (signal.sig_spade, address), ty_of_width signal.sig_width))
  | None when signal.sig_packed = [] -> fail "a packed select has no remaining dimension"
  | None when not (is_constant scope index) && List.length signal.sig_packed = 1 ->
      let width = signal.sig_width in
      if width land (width - 1) <> 0 || width = 1 then
        fail "dynamic bit indexing of %s requires a power-of-two width greater than one" name;
      let address, address_ty = lower scope index in
      if width_of_ty address_ty <> index_width width then
        fail "bit index of %s must be %d bits wide" name (index_width width);
      (* Equal width does not prove range: a signed index can be negative in SV. *)
      if has_signed_type scope index then fail "signed dynamic index of %s is not supported" name;
      let address = if address_ty = Ir.Bool then
        Ir.Mux (address, Ir.Lit (Ir.Uint 1, 1), Ir.Lit (Ir.Uint 1, 0)) else address in
      let address = Ir.Concat (Ir.Lit (Ir.Uint (width - index_width width), 0), address) in
      let shifted = Ir.Binop (Ir.Shift_right, Ir.Ref signal.sig_spade, address) in
      let masked = Ir.Binop (Ir.Bit_and, shifted, Ir.Lit (Ir.Uint width, 1)) in
      (Ir.Binop (Ir.Not_equal, masked, Ir.Lit (Ir.Uint width, 0)), Ir.Bool)
  | None when List.length signal.sig_packed > 1 && not (is_constant scope index) ->
      packed_index scope (Name name) index
  | None when Hashtbl.mem scope.sc_elements signal.sig_spade ->
      let position = constant_index scope index in
      let count = if signal.sig_bitwise then List.hd signal.sig_packed else element_count signal in
      if position < 0 || position >= count then
        fail "%s %d is outside %s, which has %d packed elements"
          (element_kind signal) position name count;
      if signal.sig_bitwise then
        let stride = signal.sig_width / count in
        concatenate (List.init stride (fun bit ->
          Ir.Ref (element_name signal (position * stride + stride - bit - 1)), Ir.Bool))
      else (Ir.Ref (element_name signal position), element_ty signal)
  | None when List.length signal.sig_packed > 1 -> packed_index scope (Name name) index
  | None ->
      let bit = constant_index scope index in
      if bit < 0 || bit >= signal.sig_width then
        fail "bit %d is outside %s, which is %d bits wide" bit name signal.sig_width;
      let width = signal.sig_width in
      if width = 1 then (Ir.Ref signal.sig_spade, Ir.Bool)
      else
        let shifted = Ir.Binop (Ir.Shift_right, Ir.Ref signal.sig_spade, Ir.Lit (Ir.Uint width, bit)) in
        let masked = Ir.Binop (Ir.Bit_and, shifted, Ir.Lit (Ir.Uint width, 1)) in
        (Ir.Binop (Ir.Not_equal, masked, Ir.Lit (Ir.Uint width, 0)), Ir.Bool)

and packed_index scope base index =
  match packed_shape scope base with
  | [] -> fail "a packed select has no remaining dimension"
  | count :: rest ->
      let stride = List.fold_left ( * ) 1 rest in
      let value, ty = lower scope base in
      if is_constant scope index then begin
        let position = constant_index scope index in
        if position < 0 || position >= count then
          fail "index %d is outside a packed dimension of %d elements" position count;
        packed_slice value ty (position * stride) stride
      end else begin
        let address, _ = array_index scope "packed value" count index in
        let choice position = fst (packed_slice value ty (position * stride) stride) in
        let result = List.fold_right (fun position fallback ->
          Ir.Mux (Ir.Binop (Ir.Equal, address, Ir.Lit (Ir.Uint (index_width count), position)),
            choice position, fallback)) (List.init (count - 1) Fun.id) (choice (count - 1)) in
        result, ty_of_width stride
      end

and array_index scope name length index =
  let width = index_width length in
  if is_constant scope index then begin
    let index = constant_index scope index in
    if index < 0 || index >= length then fail "index %d is outside array %s" index name;
    (Ir.Lit (Ir.Uint width, index), Some index)
  end else begin
    if length land (length - 1) <> 0 then
      fail "dynamic indexing of %s requires a power-of-two array length" name;
    if length = 1 then fail "dynamic indexing of a one-word array is not supported";
    let value, ty = lower scope index in
    if width_of_ty ty <> width then
      fail "index of %s must be %d bits wide" name width;
    if has_signed_type scope index then fail "signed dynamic index of %s is not supported" name;
    let value =
      if ty = Ir.Bool then Ir.Mux (value, Ir.Lit (Ir.Uint 1, 1), Ir.Lit (Ir.Uint 1, 0)) else value
    in
    (value, None)
  end

and unary (scope : scope) (operator : string) (operand : expr) : Ir.expr * Ir.ty =
  let value, ty = lower scope operand in
  match operator with
  | "~" -> (
      match ty with
      | Ir.Bool -> (Ir.Unop (Ir.Logic_not, value), Ir.Bool)
      | Ir.Uint _ -> (Ir.Unop (Ir.Bit_not, value), ty))
  | "!" -> (
      match ty with
      | Ir.Bool -> (Ir.Unop (Ir.Logic_not, value), Ir.Bool)
      | Ir.Uint _ -> fail "! needs a one-bit operand")
  | "&" -> (
      match ty with
      | Ir.Bool -> (value, Ir.Bool)
      | Ir.Uint _ -> (Ir.Binop (Ir.Equal, value, fill_value ty true), Ir.Bool))
  | "|" -> (
      match ty with
      | Ir.Bool -> (value, Ir.Bool)
      | Ir.Uint _ -> (Ir.Binop (Ir.Not_equal, value, Ir.Lit (ty, 0)), Ir.Bool))
  | "^" ->
      let rec parity = function
        | [] -> Ir.Lit (Ir.Bool, 0)
        | [bit] -> bit
        | bits ->
            let rec pairs = function
              | a :: b :: rest -> Ir.Binop (Ir.Not_equal, a, b) :: pairs rest
              | rest -> rest in
            parity (pairs bits) in
      (parity (List.init (width_of_ty ty) (fun bit -> fst (packed_slice value ty bit 1))), Ir.Bool)
  | _ -> fail "the unary operator %s is not supported yet" operator

and binary ?expected (scope : scope) (operator : string) (left : expr) (right : expr) : Ir.expr * Ir.ty =
  let context = if operator = "&" || operator = "|" || operator = "^" then expected else None in
  let (a, ta), (b, tb) =
    if operator = "<<" || operator = ">>" then
      let a, ta = lower scope left in
      (a, ta), (Ir.Lit (ta, constant_index scope right), ta)
    else lower_pair ?expected:context scope left right in
  let same_width () =
    if width_of_ty ta <> width_of_ty tb then
      fail "the operands of %s are %d and %d bits wide" operator (width_of_ty ta) (width_of_ty tb)
  in
  match operator with
  | "&" -> (
      same_width ();
      match ta with
      | Ir.Bool -> (Ir.Binop (Ir.Logic_and, a, b), Ir.Bool)
      | Ir.Uint _ -> (Ir.Binop (Ir.Bit_and, a, b), ta))
  | "|" -> (
      same_width ();
      match ta with
      | Ir.Bool -> (Ir.Binop (Ir.Logic_or, a, b), Ir.Bool)
      | Ir.Uint _ -> (Ir.Binop (Ir.Bit_or, a, b), ta))
  | "^" -> (
      same_width ();
      match ta with
      | Ir.Bool -> (Ir.Binop (Ir.Not_equal, a, b), Ir.Bool)
      | Ir.Uint _ -> (Ir.Binop (Ir.Bit_xor, a, b), ta))
  | "&&" | "||" ->
      if ta <> Ir.Bool || tb <> Ir.Bool then fail "%s needs one-bit operands" operator;
      ((if operator = "&&" then Ir.Binop (Ir.Logic_and, a, b) else Ir.Binop (Ir.Logic_or, a, b)), Ir.Bool)
  | "==" | "!=" ->
      same_width ();
      ((if operator = "==" then Ir.Binop (Ir.Equal, a, b) else Ir.Binop (Ir.Not_equal, a, b)), Ir.Bool)
  | "<<" | ">>" ->
      let amount = constant_index scope right in
      let width = width_of_ty ta in
      if amount < 0 || amount >= width then fail "runtime shift amount must be less than operand width";
      if ta = Ir.Bool then fail "runtime shifts require vectors wider than one bit";
      (Ir.Binop ((if operator = "<<" then Ir.Shift_left else Ir.Shift_right), a, Ir.Lit (ta, amount)), ta)
  | "*" ->
      same_width ();
      if ta = Ir.Bool then fail "multiplication requires vectors wider than one bit";
      (Ir.Truncate (width_of_ty ta, Ir.Binop (Ir.Multiply, a, b)), ta)
  | "+" | "-" | "<" | "<=" | ">" | ">=" ->
      same_width ();
      if has_signed_type scope left && has_signed_type scope right then
        fail "signed runtime arithmetic and relations are not supported";
      if ta = Ir.Bool then fail "arithmetic and relations require vectors wider than one bit";
      let op = match operator with
        | "+" -> Ir.Add | "-" -> Ir.Subtract | "<" -> Ir.Less
        | "<=" -> Ir.Less_equal | ">" -> Ir.Greater | _ -> Ir.Greater_equal in
      if operator = "+" || operator = "-" then
        (Ir.Truncate (width_of_ty ta, Ir.Binop (op, a, b)), ta)
      else (Ir.Binop (op, a, b), Ir.Bool)
  | _ -> fail "the binary operator %s is not supported yet" operator

and conditional ?expected (scope : scope) (condition : expr) (when_true : expr) (when_false : expr) : Ir.expr * Ir.ty =
  let c, tc = lower scope condition in
  if tc <> Ir.Bool then fail "the condition of ?: must be one bit wide";
  let (a, ta), (b, tb) = lower_pair ?expected scope when_true when_false in
  if ta <> tb then
    fail "the two values of ?: are %d and %d bits wide" (width_of_ty ta) (width_of_ty tb);
  (Ir.Mux (c, a, b), ta)

and replicate (scope : scope) (count : expr) (items : expr list) : Ir.expr * Ir.ty =
  let copies = constant_index scope count in
  if copies < 1 then fail "a replication count must be at least 1";
  let value, ty = concatenate (List.map (lower scope) items) in
  if copies > 4096 / width_of_ty ty then fail "a replication wider than 4096 bits is not supported yet";
  match ty with
  | Ir.Bool when copies = 1 -> (value, ty)
  | Ir.Bool ->
      ( Ir.Mux (value, fill_value (Ir.Uint copies) true, Ir.Lit (Ir.Uint copies, 0)),
        Ir.Uint copies )
  | Ir.Uint _ -> concatenate (List.init copies (fun _ -> (value, ty)))

(* The value of a right-hand side, which must have the width of its target. *)
let checked_value (scope : scope) (target : string) (expected : Ir.ty) (rhs : expr) : Ir.expr =
  let value, actual = lower ~expected scope rhs in
  if actual <> expected then
    fail "%s needs a %d-bit value, but this value is %d bits wide" target (width_of_ty expected)
      (width_of_ty actual);
  value

let packed_target scope target =
  (match target_name target with
  | Some name when (data_signal scope name).sig_length <> None ->
      fail "procedural packed targets must be whole scalar values"
  | Some _ | None -> ());
  selected_location scope target

let conjunction a b =
  if a = Ir.Lit (Ir.Bool, 1) then b
  else if b = Ir.Lit (Ir.Bool, 1) then a else Ir.Binop (Ir.Logic_and, a, b)

(* Enumerate only in-range destinations. Dynamic indices must cover exactly a
   power-of-two dimension, with unsigned index width checked by array_index. *)
let rec procedural_locations scope = function
  | Name name ->
      let signal = data_signal scope name in
      let total = signal.sig_width * Option.value signal.sig_length ~default:1 in
      signal, [0, total, Ir.Lit (Ir.Bool, 1)]
  | Index (base, index) ->
      let signal, locations = procedural_locations scope base in
      let count, stride = match base, signal.sig_length with
        | Name _, Some length -> length, signal.sig_width
        | (Name _ | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
          | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _), _ -> (match packed_shape scope base with
            | [] -> fail "a packed select has no remaining dimension"
            | count :: rest -> count, List.fold_left ( * ) 1 rest) in
      let address, position = array_index scope signal.sig_rtl count index in
      let indices = match position with Some n -> [n] | None -> List.init count Fun.id in
      signal, List.concat_map (fun (offset, _, guard) ->
        List.map (fun n ->
          let test = match position with Some _ -> Ir.Lit (Ir.Bool, 1)
            | None -> Ir.Binop (Ir.Equal, address, Ir.Lit (Ir.Uint (index_width count), n)) in
          offset + n * stride, stride, conjunction guard test) indices) locations
  | (Part _ | Indexed _) as target ->
      let signal, offset, width = selected_location scope target in
      signal, [offset, width, Ir.Lit (Ir.Bool, 1)]
  | Number _ | String_lit _ | Unary _ | Binary _ | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
      fail "procedural targets must be packed signals or array words"

let fresh_name scope =
  let rec choose index =
    let name = "__lower" ^ string_of_int index in
    if Hashtbl.mem scope.sc_spade_names name then choose (index + 1) else name in
  let name = choose (Hashtbl.length scope.sc_spade_names) in
  Hashtbl.add scope.sc_spade_names name ();
  name

let share_expression scope ty value =
  let name = fresh_name scope in
  scope.sc_extra := { pending_produces = [name]; pending_reads = references value;
    pending_stmt = Ir.Let { Ir.let_comments = []; let_name = name; let_ty = ty;
      let_length = None; let_value = value } } :: !(scope.sc_extra);
  Ir.Ref name

let claim_whole (scope : scope) (signal : signal) : unit =
  if signal.sig_role = Input_signal then fail "input %s cannot be driven" signal.sig_rtl;
  if Hashtbl.mem scope.sc_elements signal.sig_spade then
    fail "%s is driven %s by %s and as a whole" signal.sig_rtl
      (element_kind signal) (element_kind signal);
  if Hashtbl.mem scope.sc_whole signal.sig_spade then fail "%s has two drivers" signal.sig_rtl;
  Hashtbl.replace scope.sc_whole signal.sig_spade ()

let whole_driver (scope : scope) (name : string) (rhs : expr) (comments : string list) : pending =
  let signal = find_signal scope name in
  if signal.sig_length <> None then fail "continuous array writes are not supported";
  claim_whole scope signal;
  let ty = ty_of_width signal.sig_width in
  let value = checked_value scope name ty rhs in
  {
    pending_produces = [ signal.sig_spade ];
    pending_reads = references value;
    pending_stmt =
      Ir.Let
        {
          Ir.let_comments = signal.sig_comments @ comments;
          let_name = signal.sig_spade;
          let_ty = ty;
          let_length = None;
          let_value = value;
        };
  }

let claim_element (scope : scope) (name : string) (bit : int) =
  let signal = find_signal scope name in
  if signal.sig_role = Input_signal then fail "input %s cannot be driven" name;
  if Hashtbl.mem scope.sc_whole signal.sig_spade then
    fail "%s is driven as a whole and %s by %s" name (element_kind signal) (element_kind signal);
  let count = element_count signal in
  let kind = element_kind signal in
  if bit < 0 || bit >= count then
    fail "%s %d is outside %s, which has %d packed elements" kind bit name count;
  let driven =
    match Hashtbl.find_opt scope.sc_elements signal.sig_spade with
    | Some driven -> driven
    | None -> fail "%s has no element drivers" name
  in
  if driven.(bit) then fail "%s %d of %s has two drivers" kind bit name;
  driven.(bit) <- true;
  (element_name signal bit, element_ty signal)

let element_driver scope name bit rhs comments =
  let element, ty = claim_element scope name bit in
  let kind = element_kind (find_signal scope name) in
  let value = checked_value scope (Printf.sprintf "%s %d of %s" kind bit name) ty rhs in
  {
    pending_produces = [ element ];
    pending_reads = references value;
    pending_stmt =
      Ir.Let { Ir.let_comments = comments; let_name = element; let_ty = ty;
                     let_length = None; let_value = value };
  }

let partial_result scope lhs ty =
  let signal, offset, width = packed_target scope lhs in
  if ty <> ty_of_width width then fail "partial output connection has the wrong width";
  let temporary = fresh_name scope in
  for bit = 0 to width - 1 do
    let target, target_ty = claim_element scope signal.sig_rtl (offset + bit) in
    let value, _ = packed_slice (Ir.Ref temporary) ty bit 1 in
    scope.sc_extra := { pending_produces = [target]; pending_reads = [temporary];
      pending_stmt = Ir.Let { Ir.let_comments = []; let_name = target; let_ty = target_ty;
        let_length = None; let_value = value } } :: !(scope.sc_extra)
  done;
  temporary

let assignment (scope : scope) (lhs : expr) (rhs : expr) (comments : string list) : pending =
  match lhs with
  | (Index _ | Part _ | Indexed _) when
      (match target_name lhs with Some name -> (find_signal scope name).sig_bitwise | None -> false) ->
      let _, _, width = packed_target scope lhs in
      let ty = ty_of_width width in
      let value = checked_value scope "partial assignment" ty rhs in
      let name = partial_result scope lhs ty in
      { pending_produces = [name]; pending_reads = references value;
        pending_stmt = Ir.Let { Ir.let_comments = comments; let_name = name;
          let_ty = ty; let_length = None; let_value = value } }
  | Name name -> whole_driver scope name rhs comments
  | Index (base, index) -> (
      match plain_name base with
      | None -> fail "only a plain name, or one bit of a plain name, can be assigned"
      | Some name ->
          let bit = constant_index scope index in
          let signal = find_signal scope name in
          if element_count signal = 1 && signal.sig_length = None then begin
            if bit <> 0 then fail "%s %d is outside %s, which has 1 packed element"
              (element_kind signal) bit name;
            whole_driver scope name rhs comments
          end
          else element_driver scope name bit rhs comments)
  | Number _ | String_lit _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _ | Concat _
  | Replicate _ | Cast _ | Call _ ->
      fail "only a plain name or constant packed select can be assigned"

let specialize_child ctx ~checked_constants module_name parameters =
  let child = match Hashtbl.find_opt ctx.modules module_name with
    | Some child -> child
    | None -> fail "module %s is not in the sources" module_name in
  if parameters = [] then child else begin
    let overrides = Hashtbl.create 8 in
    List.iter (fun (name, expression) ->
      if Hashtbl.mem overrides name then fail "parameter %s of %s is overridden twice" name module_name;
      if not (List.exists (fun (decl : decl) -> decl.name = name) child.mparams) then
        fail "module %s has no parameter %s" module_name name;
      let value = generate_constant ctx checked_constants expression in
      if value.Const_eval.number < 0
         || (value.Const_eval.width = None && value.Const_eval.number > 0x7fff_ffff) then
        fail "parameter %s of %s must be a known nonnegative integer in range" name module_name;
      let literal_text = match value.Const_eval.width with
        | None -> string_of_int value.Const_eval.number
        | Some width -> Printf.sprintf "%d'd%d" width value.Const_eval.number in
      Hashtbl.add overrides name literal_text) parameters;
    let ordered = List.filter_map (fun (decl : decl) ->
      Option.map (fun value -> (decl.name, value)) (Hashtbl.find_opt overrides decl.name)) child.mparams in
    let key = module_name ^ String.concat "" (List.map (fun (name, value) -> ";" ^ name ^ "=" ^ value) ordered) in
    match Hashtbl.find_opt ctx.specializations key with
    | Some specialized -> specialized
    | None ->
        if Hashtbl.length ctx.specializations >= 1024 then fail "more than 1024 child specializations are not supported";
        let rec available index =
          let candidate = module_name ^ "__p" ^ string_of_int index in
          if Hashtbl.mem ctx.modules candidate then available (index + 1) else candidate in
        let name = available (Hashtbl.length ctx.specializations) in
        let specialized = { child with mname = name;
          mparams = List.map (fun (decl : decl) -> match Hashtbl.find_opt overrides decl.name with
            | None -> decl
            | Some text -> { decl with init = Some (Number text) }) child.mparams } in
        Hashtbl.add ctx.specializations key specialized;
        Hashtbl.add ctx.modules name specialized;
        ctx.pending_modules := specialized :: !(ctx.pending_modules);
        specialized
  end

let rec clock_names items =
  List.concat_map
    (function
      | Always_ff_item { clock; _ } -> [ clock ]
      | Generate_for_item { body; _ } | Generate_block_item { body; _ } -> clock_names body
      | Generate_if_item { then_branch; else_branch; _ } ->
          clock_names then_branch.branch_body
          @ (match else_branch with None -> [] | Some branch -> clock_names branch.branch_body)
      | Decl_item _ | Assign_item _ | Always_comb_item _ | Instance_item _ | System_item _ -> [])
    items

let rec selected_clocks ctx ancestors selected =
  List.concat_map (function
    | Direct_item item -> item_clocks ctx ancestors selected.selected_checked_constants item
    | Nested_scope nested -> selected_clocks ctx ancestors nested) selected.selected_items
and item_clocks ctx ancestors checked_constants = function
  | Instance_item { module_name; parameters; connections; _ } ->
      if List.mem module_name ancestors then fail "recursive module hierarchy through %s" module_name;
      let child = specialize_child ctx ~checked_constants module_name parameters in
      if List.mem child.mname ancestors then fail "recursive module hierarchy through %s" child.mname;
      let clocks = selected_clocks ctx (module_name :: child.mname :: ancestors) (select_module ctx child)
        |> List.sort_uniq String.compare in
      List.map (fun name -> match List.assoc_opt name connections with
        | Some (Some (Name source)) -> source
        | Some (Some (Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
          | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _)) ->
            fail "clock port %s of %s must connect to a plain input" name module_name
        | Some None | None -> fail "input port %s of %s is not connected" name module_name) clocks
  | (Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Generate_for_item _
    | Generate_if_item _ | Generate_block_item _ | System_item _) as item -> clock_names [ item ]

let child_ports (ctx : context) (child : module_def) : child_port list =
  let selected = select_module ctx child in
  let clocks = selected_clocks ctx [ child.mname ] selected in
  let table = selected.selected_constants in
  List.map
    (fun (port : port) ->
      {
        cp_rtl = port.pname;
        cp_direction = port.direction;
        cp_width = packed_width ctx table (Some port.ptype);
        cp_clock = List.mem port.pname clocks;
        cp_default = Option.map (fun expression ->
          if List.mem port.pname clocks then fail "clock port %s cannot have a default" port.pname;
          let width = packed_width ctx table (Some port.ptype) in
          if is_fill expression then fill_value (ty_of_width width) (expression = Number "'1")
          else begin
            let value = generate_constant ctx selected.selected_checked_constants expression in
            if value.Const_eval.width <> Some width then fail "default of port %s must have an explicit matching width" port.pname;
            fst (literal width value.Const_eval.number)
          end) port.default_value;
      })
    child.mports

(* An instance is one let that binds all of its outputs at once. Every input must be connected;
   outputs connect to whole nets, constant outer packed words, or nothing, with checked widths. *)
let instance_driver lower_child (scope : scope) (comments : string list) (module_name : string)
    (parameters : (string * expr) list) (connections : (string * expr option) list) : pending =
  List.iter (fun (bound_module, port, required) ->
    if bound_module = module_name then
      match List.assoc_opt port connections with
      | Some (Some value) when is_constant scope value && constant_index scope value = required -> ()
      | Some _ | None -> fail "binding %s requires %s tied to constant %d" module_name port required)
    scope.sc_ctx.constant_inputs;
  let child = specialize_child scope.sc_ctx ~checked_constants:scope.sc_checked_constants module_name parameters in
  let ports = child_ports scope.sc_ctx child in
  if not (List.exists (fun port -> port.cp_direction = Output) ports) then
    fail "module %s has no output, so an instance of it cannot be written in Spade" module_name;
  let connected = Hashtbl.create 8 in
  List.iter
    (fun (name, _) ->
      if Hashtbl.mem connected name then fail "port %s of %s is connected twice" name module_name;
      Hashtbl.add connected name ();
      if not (List.exists (fun port -> port.cp_rtl = name) ports) then
        fail "module %s has no port %s" module_name name)
    connections;
  let args = ref [] in
  let results = ref [] in
  let produced = ref [] in
  let notes = ref comments in
  List.iter
    (fun port ->
      let ty = ty_of_width port.cp_width in
      let connection = List.assoc_opt port.cp_rtl connections in
      match port.cp_direction with
      | Input -> (
          match connection with
          | Some (Some value) ->
              let target = Printf.sprintf "port %s of %s" port.cp_rtl module_name in
              let argument = if port.cp_clock then
                match plain_name value with
                | Some name when List.mem (find_signal scope name).sig_spade scope.sc_clocks ->
                    Ir.Ref (find_signal scope name).sig_spade
                | Some _ | None -> fail "clock port %s of %s must connect to a clock input" port.cp_rtl module_name
                else checked_value scope target ty value in
              args := (spade_name port.cp_rtl, argument) :: !args
          | Some None | None ->
              (match port.cp_default with
              | Some value -> args := (spade_name port.cp_rtl, value) :: !args
              | None -> fail "input port %s of %s is not connected" port.cp_rtl module_name))
      | Output -> (
          match connection with
          | None | Some None -> results := (None, ty) :: !results
          | Some (Some value) -> (
              match value with
              | (Index _ | Part _ | Indexed _) when
                  (match target_name value with Some name -> (find_signal scope name).sig_bitwise | None -> false) ->
                  let temporary = partial_result scope value ty in
                  results := (Some temporary, ty) :: !results;
                  produced := temporary :: !produced
              | Index (base, index) ->
                  let net = match plain_name base with
                    | Some name -> name
                    | None -> fail "output %s of %s must be connected to a plain net or constant outer word" port.cp_rtl module_name in
                  let signal = find_signal scope net in
                  let position = constant_index scope index in
                  if element_count signal = 1 && signal.sig_length = None then begin
                    if position <> 0 then fail "output word index is outside %s" net;
                    if signal.sig_width <> port.cp_width then fail "output %s of %s has the wrong word width" port.cp_rtl module_name;
                    claim_whole scope signal;
                    results := (Some signal.sig_spade, ty) :: !results;
                    produced := signal.sig_spade :: !produced
                  end else begin
                    if element_ty signal <> ty then fail "output %s of %s has the wrong word width" port.cp_rtl module_name;
                    let element, _ = claim_element scope net position in
                    results := (Some element, ty) :: !results;
                    produced := element :: !produced
                  end
              | Name net ->
                  let signal = find_signal scope net in
                  if signal.sig_length <> None then fail "array instance connections are not supported";
                  if signal.sig_width <> port.cp_width then
                    fail "output %s of %s is %d bits wide, but %s is %d bits" port.cp_rtl module_name
                      port.cp_width net signal.sig_width;
                  claim_whole scope signal;
                  results := (Some signal.sig_spade, ty) :: !results;
                  produced := signal.sig_spade :: !produced;
                  notes := !notes @ signal.sig_comments
              | Number _ | String_lit _ | Part _ | Indexed _ | Unary _ | Binary _
              | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
                  fail "output %s of %s must be connected to a plain net or constant outer word" port.cp_rtl module_name))
      | Inout -> fail "inout ports are not supported yet")
    ports;
  let args = List.rev !args in
  let lowered = lower_child child in
  let output_ports = List.filter (fun port -> port.cp_direction = Output) ports in
  List.iter2 (fun port (result, _) -> match result with
    | None -> ()
    | Some name ->
        let dependencies = List.assoc (spade_name port.cp_rtl) lowered.Ir.mod_dependencies in
        let reads = List.concat_map (fun input -> references (List.assoc input args)) dependencies in
        Hashtbl.replace scope.sc_dependencies name reads) output_ports (List.rev !results);
  {
    pending_produces = List.rev !produced;
    pending_reads = List.concat_map (fun (_, value) -> references value) args;
    pending_stmt =
      Ir.Let_inst
        {
          Ir.inst_comments = !notes;
          inst_results = List.rev !results;
          inst_entity = child.mname;
          inst_args = args;
        };
  }

(* Procedural loops are compile-time expansion, not runtime integer state. Evaluate
   constant guards before visiting their bodies so inactive negative indices stay dead. *)
let expand_process scope body =
  let rec expression bindings = function
    | Name name as value -> Option.value (List.assoc_opt name bindings) ~default:value
    | Index (base, index) -> Index (expression bindings base, expression bindings index)
    | Part (base, high, low) -> Part (expression bindings base, expression bindings high, expression bindings low)
    | Indexed (base, start, up, width) -> Indexed (expression bindings base, expression bindings start, up, expression bindings width)
    | Unary (op, value) -> Unary (op, expression bindings value)
    | Binary (op, a, b) -> Binary (op, expression bindings a, expression bindings b)
    | Conditional (c, a, b) -> Conditional (expression bindings c, expression bindings a, expression bindings b)
    | Concat values -> Concat (List.map (expression bindings) values)
    | Replicate (count, values) -> Replicate (expression bindings count, List.map (expression bindings) values)
    | Cast (Cast_size size, value) -> Cast (Cast_size (expression bindings size), expression bindings value)
    | Cast ((Cast_signed | Cast_unsigned) as kind, value) -> Cast (kind, expression bindings value)
    | Call (name, values) -> Call (name, List.map (expression bindings) values)
    | (Number _ | String_lit _) as value -> value in
  let iterations = ref 0 in
  let rec statements bindings body = List.concat_map (statement bindings) body
  and statement bindings = function
    | Assign ({ lhs; rhs; _ } as assignment) ->
        [ Assign { assignment with lhs = expression bindings lhs; rhs = expression bindings rhs } ]
    | If (condition, yes, no) ->
        let condition = expression bindings condition in
        if is_constant scope condition then
          statements bindings (if constant_index scope condition <> 0 then yes else no)
        else [ If (condition, statements bindings yes, statements bindings no) ]
    | Case (selector, arms) -> [ Case (expression bindings selector,
        List.map (fun (labels, body) -> (Option.map (List.map (expression bindings)) labels,
          statements bindings body)) arms) ]
    | Block ({ decls = []; body; _ } as block) -> [ Block { block with body = statements bindings body } ]
    | For { var; start; condition; step; body } ->
        if List.mem_assoc var bindings || Hashtbl.mem scope.sc_signals var
           || Hashtbl.mem scope.sc_constants var then fail "procedural loop variable %s shadows an existing name" var;
        let stop = match condition, step with
          | Binary ("<", Name name, stop), (Name target, Binary ("+", Name source, Number "1"))
            when name = var && target = var && source = var -> constant_index scope (expression bindings stop)
          | (Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _
            | Binary _ | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _), _ ->
              fail "procedural loops require constant bounds, <, and a unit increment" in
        let first = constant_index scope (expression bindings start) in
        if first < 0 || stop < first || stop - first > 1024 then
          fail "procedural loops require 0 to 1024 ascending iterations";
        List.concat (List.init (stop - first) (fun offset ->
          incr iterations;
          if !iterations > 4096 then fail "procedural expansion exceeds 4096 iterations";
          statements ((var, Number (string_of_int (first + offset))) :: bindings) body))
    | (Block _ | System_stmt _ | Null_stmt | Comment_stmt _) as value -> [ value ] in
  statements [] body


let replace_slice previous total offset width value =
  let parts =
    (if offset + width = total then [] else
      [ packed_slice previous (ty_of_width total) (offset + width) (total - offset - width) ])
    @ [ value, ty_of_width width ]
    @ (if offset = 0 then [] else [ packed_slice previous (ty_of_width total) 0 offset ]) in
  fst (concatenate parts)

(* Blocking processes are evaluated in source order. Only definitely assigned values survive
   a control-flow join; there is no implicit old-value input from which to infer a latch. *)
let combinational_drivers scope comments body =
  let body = expand_process scope body in
  let rec targets = function
    | Assign { lhs; nonblocking = false; _ } ->
        let signal = match target_name lhs with Some name -> data_signal scope name
          | None -> fail "procedural targets must be packed signals" in
        let name = signal.sig_rtl in
        if not signal.sig_variable then fail "always_comb cannot drive wire %s" name;
        if signal.sig_length <> None then fail "procedural packed targets must be whole scalar values: %s" name;
        [ signal ]
    | Assign { nonblocking = true; _ } -> fail "nonblocking assignments in always_comb are not supported"
    | If (_, yes, no) -> List.concat_map targets (yes @ no)
    | Case (_, arms) -> List.concat_map (fun (_, statements) -> List.concat_map targets statements) arms
    | Block { decls = []; body = statements; _ } -> List.concat_map targets statements
    | Block _ -> fail "local declarations in always_comb are not supported"
    | For _ -> fail "procedural loops in always_comb are not supported"
    | System_stmt _ -> fail "system tasks in always_comb are not supported"
    | Comment_stmt _ | Null_stmt -> [] in
  let assigned = List.concat_map targets body
    |> List.sort_uniq (fun left right -> String.compare left.sig_spade right.sig_spade) in
  let rec substitute environment = function
    | Ir.Ref name when List.exists (fun signal -> signal.sig_spade = name) assigned ->
        (match List.assoc_opt name environment with
        | Some value -> value
        | None -> fail "always_comb reads %s before definite assignment" name)
    | (Ir.Ref _ | Ir.Lit _) as value -> value
    | Ir.Index (name, index) -> Ir.Index (name, substitute environment index)
    | Ir.Unop (operator, value) -> Ir.Unop (operator, substitute environment value)
    | Ir.Truncate (width, value) -> Ir.Truncate (width, substitute environment value)
    | Ir.Binop (operator, left, right) ->
        Ir.Binop (operator, substitute environment left, substitute environment right)
    | Ir.Concat (high, low) -> Ir.Concat (substitute environment high, substitute environment low)
    | Ir.Mux (condition, yes, no) ->
        Ir.Mux (substitute environment condition, substitute environment yes, substitute environment no)
    | Ir.Array values -> Ir.Array (List.map (substitute environment) values) in
  let checked environment target ty value =
    substitute environment (checked_value scope target ty value) in
  let merge condition yes no =
    List.filter_map (fun signal ->
      match List.assoc_opt signal.sig_spade yes, List.assoc_opt signal.sig_spade no with
      | Some a, Some b -> Some (signal.sig_spade, if a = b then a else Ir.Mux (condition, a, b))
      | None, _ | _, None -> None) assigned in
  let rec statements environment values = List.fold_left statement environment values
  and statement environment = function
    | Assign { lhs; rhs; nonblocking = false; _ } ->
        let signal, locations = procedural_locations scope lhs in
        let _, width, _ = List.hd locations in
        let value = checked environment signal.sig_rtl (ty_of_width width) rhs in
        let value = if locations = [0, signal.sig_width, Ir.Lit (Ir.Bool, 1)] then value else
          let previous = match List.assoc_opt signal.sig_spade environment with
            | Some previous -> previous
            | None -> fail "always_comb partial write of %s requires a prior whole assignment" signal.sig_rtl in
          let updated = List.fold_left (fun old (offset, width, guard) ->
            let changed = replace_slice old signal.sig_width offset width value in
            let guard = substitute environment guard in
            if guard = Ir.Lit (Ir.Bool, 1) then changed else Ir.Mux (guard, changed, old)) previous locations in
          let temporary = fresh_name scope in
          scope.sc_extra := { pending_produces = [temporary]; pending_reads = references updated;
            pending_stmt = Ir.Let { Ir.let_comments = []; let_name = temporary;
              let_ty = ty_of_width signal.sig_width; let_length = None; let_value = updated } }
            :: !(scope.sc_extra);
          Ir.Ref temporary in
        (signal.sig_spade, value) :: List.remove_assoc signal.sig_spade environment
    | If (condition, yes, no) ->
        let test = checked environment "always_comb condition" Ir.Bool condition in
        merge test (statements environment yes) (statements environment no)
    | Case (selector, arms) ->
        let subject, ty = lower scope selector in
        let selected = substitute environment subject in
        let labels = Hashtbl.create 8 in
        let defaults = List.filter_map (function None, values -> Some values | Some _, _ -> None) arms in
        let fallback = match defaults with
          | [] -> environment
          | [ values ] -> statements environment values
          | _ -> fail "always_comb case has multiple defaults" in
        let choices = List.filter_map (function
          | None, _ -> None
          | Some values, branch ->
              if values = [] then fail "always_comb case has an empty label list";
              let tests = List.map (fun label ->
                let number = constant_index scope label in
                if Hashtbl.mem labels number then fail "always_comb case label %d is repeated" number;
                Hashtbl.add labels number ();
                let value = checked_value scope "always_comb case label" ty label in
                Ir.Binop (Ir.Equal, selected, value)) values in
              let test = match tests with
                | [] -> assert false
                | first :: rest -> List.fold_left (fun a b -> Ir.Binop (Ir.Logic_or, a, b)) first rest in
              Some (test, statements environment branch)) arms in
        List.fold_right (fun (test, branch) fallback_values -> merge test branch fallback_values)
          choices fallback
    | Block { decls = []; body = values; _ } -> statements environment values
    | Comment_stmt _ | Null_stmt -> environment
    | Assign { nonblocking = true; _ } | Block _ | For _ | System_stmt _ -> assert false in
  let values = statements [] body in
  List.map (fun signal ->
    let value = match List.assoc_opt signal.sig_spade values with
      | Some value -> value
      | None -> fail "always_comb does not assign %s on every path" signal.sig_rtl in
    claim_whole scope signal;
    { pending_produces = [ signal.sig_spade ]; pending_reads = references value;
      pending_stmt = Ir.Let
        { Ir.let_comments = signal.sig_comments @ source_comments comments;
          let_name = signal.sig_spade; let_ty = ty_of_width signal.sig_width;
          let_length = None; let_value = value } }) assigned

let concat_driver scope targets rhs comments =
  let signals = List.map (function
    | Name name ->
        let signal = data_signal scope name in
        if signal.sig_length <> None then fail "concatenated targets must be scalar packed values";
        signal
    | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
    | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
        fail "concatenated targets must be plain signal names") targets in
  let width = List.fold_left (fun total signal -> total + signal.sig_width) 0 signals in
  if width < 1 || width > 4096 then fail "concatenated target width must be in 1 to 4096";
  let ty = ty_of_width width in
  let source = share_expression scope ty (checked_value scope "concatenated assignment" ty rhs) in
  let offset = ref width in
  List.map (fun signal ->
    claim_whole scope signal;
    offset := !offset - signal.sig_width;
    let value, target_ty = packed_slice source ty !offset signal.sig_width in
    { pending_produces = [signal.sig_spade]; pending_reads = references value;
      pending_stmt = Ir.Let { Ir.let_comments = source_comments comments;
        let_name = signal.sig_spade; let_ty = target_ty; let_length = None; let_value = value } }) signals

let drive_items lower_child (scope : scope) (items : item list) : pending list =
  List.concat_map
    (fun (item : item) ->
      match item with
      | Decl_item decl -> (
          match decl.kind with
          | Wire -> (
              match decl.init with
              | Some rhs -> [ whole_driver scope decl.name rhs [] ]
              | None -> [])
          | Var | Param | Local_param | Genvar | Typedef -> [])
      | Assign_item { comments; lhs = Concat targets; rhs; _ } -> concat_driver scope targets rhs comments
      | Assign_item { comments; lhs = (Name _ | Number _ | String_lit _ | Index _ | Part _ | Indexed _
          | Unary _ | Binary _ | Conditional _ | Replicate _ | Cast _ | Call _) as lhs; rhs; _ } ->
          [ assignment scope lhs rhs comments ]
      | Instance_item { comments; module_name; parameters; connections; _ } ->
          [ instance_driver lower_child scope comments module_name parameters connections ]
      | Always_ff_item _ | Generate_for_item _ -> []
      | Always_comb_item { comments; body; _ } -> combinational_drivers scope comments body
      | Generate_if_item _ | Generate_block_item _ ->
          fail "generate blocks other than clocked for loops are not supported"
      | System_item _ -> fail "system tasks in a module body are not supported yet")
    items

type register = {
  state_signal : signal;
  state_clock : string;
  state_comments : string list;
  state_next : Ir.expr array;
  state_owners : int option array;
}

(* Each RHS and condition is lowered against the unchanged signal scope. Only next-state
   expressions are updated, in source order: later NBAs win, while every read sees old state.
   Different processes may own disjoint constant words, never overlapping or dynamic words. *)
let sequential_drivers items =
  let states = Hashtbl.create 8 in
  let order = ref [] in
  let process_id = ref 0 in
  let state_for scope signal clock comments =
    match Hashtbl.find_opt states signal.sig_spade with
    | Some state -> state
    | None ->
        claim_whole scope signal;
        let count = Option.value signal.sig_length ~default:1 in
        let state =
          { state_signal = signal; state_clock = (find_signal scope clock).sig_spade;
            state_comments = signal.sig_comments @ source_comments comments;
            state_next = Array.init count (fun index ->
                match signal.sig_length with
                | None -> Ir.Ref signal.sig_spade
                | Some length ->
                    Ir.Index (signal.sig_spade, Ir.Lit (Ir.Uint (index_width length), index)));
            state_owners = Array.make (count * signal.sig_width) None }
        in
        Hashtbl.add states signal.sig_spade state;
        order := state :: !order;
        state
  in
  let process local_scope clock comments body =
    incr process_id;
    let id = !process_id in
    let rec has_case = function
      | Case _ -> true
      | If (_, yes, no) -> List.exists has_case (yes @ no)
      | Block { body; _ } | For { body; _ } -> List.exists has_case body
      | Assign _ | System_stmt _ | Null_stmt | Comment_stmt _ -> false in
    let share ty value = if List.exists has_case body then share_expression local_scope ty value else value in
    let conjunction a b = share Ir.Bool (conjunction a b) in
    let rec notes = function
      | Comment_stmt comments -> source_comments comments
      | Block { body; _ } -> List.concat_map notes body
      | If (_, yes, no) -> List.concat_map notes (yes @ no)
      | Assign _ | Case _ | For _ | System_stmt _ | Null_stmt -> []
    in
    let comments = comments @ List.concat_map notes body in
    let rec statements guard body = List.iter (statement guard) body
    and statement guard = function
      | Assign { nonblocking = false; _ } -> fail "blocking assignments in always_ff are not supported"
      | Assign { lhs; rhs; nonblocking = true; _ } ->
          let signal, locations = procedural_locations local_scope lhs in
          if not signal.sig_variable then fail "always_ff cannot drive wire %s" signal.sig_rtl;
          (match lhs with
          | Name _ when signal.sig_length <> None && not (is_packed_array signal) ->
              fail "whole-array writes are not supported: %s" signal.sig_rtl
          | Name _ | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
          | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> ());
          let _, width, _ = List.hd locations in
          let value = checked_value local_scope signal.sig_rtl (ty_of_width width) rhs in
          let state = state_for local_scope signal clock comments in
          List.iter (fun (offset, width, selected) ->
            let condition = conjunction guard selected in
            for bit = offset to offset + width - 1 do
              match state.state_owners.(bit) with
              | Some owner when owner <> id -> fail "%s has overlapping always_ff drivers" signal.sig_rtl
              | _ -> state.state_owners.(bit) <- Some id
            done;
            let first_word = offset / signal.sig_width in
            let last_word = (offset + width - 1) / signal.sig_width in
            for index = first_word to last_word do
              let start = max offset (index * signal.sig_width) in
              let stop = min (offset + width) ((index + 1) * signal.sig_width) in
              let part = fst (packed_slice value (ty_of_width width) (start - offset) (stop - start)) in
              let previous = state.state_next.(index) in
              let updated = replace_slice previous signal.sig_width (start mod signal.sig_width) (stop - start) part in
              state.state_next.(index) <- share (ty_of_width signal.sig_width)
                (if condition = Ir.Lit (Ir.Bool, 1) then updated else Ir.Mux (condition, updated, previous))
            done) locations
      | If (condition, yes, no) ->
          let condition = checked_value local_scope "always_ff condition" Ir.Bool condition in
          statements (conjunction guard condition) yes;
          statements (conjunction guard (Ir.Unop (Ir.Logic_not, condition))) no
      | Block { decls = []; body; _ } -> statements guard body
      | Block _ -> fail "local declarations in always_ff are not supported"
      | Null_stmt | Comment_stmt _ -> ()
      | Case (selector, arms) ->
          let subject, ty = lower local_scope selector in
          let labels = Hashtbl.create 8 in
          let defaults = List.filter_map (function None, values -> Some values | _ -> None) arms in
          if List.length defaults > 1 then fail "always_ff case has multiple defaults";
          let choices = List.filter_map (function
            | None, _ -> None
            | Some values, branch ->
                if values = [] then fail "always_ff case has an empty label list";
                let tests = List.map (fun label ->
                  let number = constant_index local_scope label in
                  if Hashtbl.mem labels number then fail "always_ff case label %d is repeated" number;
                  Hashtbl.add labels number ();
                  Ir.Binop (Ir.Equal, subject, checked_value local_scope "always_ff case label" ty label)) values in
                let test = List.fold_left (fun a b -> Ir.Binop (Ir.Logic_or, a, b)) (List.hd tests) (List.tl tests) in
                Some (test, branch)) arms in
          List.iter (fun (test, branch) -> statements (conjunction guard test) branch) choices;
          let unmatched = List.fold_left (fun accumulated (test, _) ->
            conjunction accumulated (Ir.Unop (Ir.Logic_not, test))) guard choices in
          List.iter (statements unmatched) defaults
      | For _ -> fail "procedural loops in always_ff are not supported"
      | System_stmt _ -> fail "system tasks in always_ff are not supported"
    in
    statements (Ir.Lit (Ir.Bool, 1)) body
  in
  List.iter
    (fun (scope, item) -> match item with
      | Always_ff_item { clock; comments; body; _ } -> process scope clock comments (expand_process scope body)
      | Generate_for_item { genvar; start; condition; step; body; comments; _ } ->
          if Hashtbl.mem scope.sc_signals genvar || Hashtbl.mem scope.sc_constants genvar then
            fail "generate variable %s shadows an existing name" genvar;
          let stop =
            match condition with
            | Binary ("<", Name variable, stop)
              when variable = genvar && step = (Name genvar, Binary ("+", Name genvar, Number "1")) ->
                constant_index scope stop
            | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
            | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
                fail "generate loops require constant bounds, <, and a unit increment"
          in
          let start = constant_index scope start in
          if start < 0 || stop < start || stop - start > 1024 then
            fail "generate loops require 0 to 1024 ascending iterations";
          List.iter
            (function Always_ff_item _ -> ()
            | Decl_item _ | Assign_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
            | Generate_if_item _ | Generate_block_item _ | System_item _ ->
                fail "generate loop bodies must contain only always_ff processes")
            body;
          for index = start to stop - 1 do
            let constants = Hashtbl.copy scope.sc_constants in
            Hashtbl.add constants genvar (lazy { Const_eval.number = index; width = None });
            let checked = Hashtbl.copy scope.sc_checked_constants in
            Hashtbl.add checked genvar (lazy { Const_eval.number = index; width = None });
            let local_scope = { scope with sc_constants = constants; sc_checked_constants = checked } in
            List.iter
              (function
                | Always_ff_item { clock; comments = inner; body; _ } ->
                    process local_scope clock (if index = start then comments @ inner else []) body
                | Decl_item _ | Assign_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
                | Generate_if_item _ | Generate_block_item _ | System_item _ -> assert false)
              body
          done
      | Decl_item _ | Assign_item _ | Always_comb_item _ | Instance_item _
      | Generate_if_item _ | Generate_block_item _ | System_item _ -> ())
    items;
  let states = List.rev !order in
  let drivers =
    List.map
      (fun state ->
        let signal = state.state_signal in
        let value =
          match signal.sig_length with
          | None -> state.state_next.(0)
          | Some _ -> Ir.Array (Array.to_list state.state_next)
        in
        { pending_produces = []; pending_reads = references value;
          pending_stmt = Ir.Reg
            { Ir.reg_comments = state.state_comments; reg_name = signal.sig_spade;
              reg_clock = state.state_clock; reg_ty = ty_of_width signal.sig_width;
              reg_length = signal.sig_length; reg_value = value } })
      states
  in
  (drivers, List.map (fun state -> state.state_signal.sig_spade) states)

(* A partially driven packed value concatenates outer elements in descending index order. *)
let element_units (scope : scope) : pending list =
  List.filter_map
    (fun (signal : signal) ->
      match Hashtbl.find_opt scope.sc_elements signal.sig_spade with
      | None -> None
      | Some driven ->
          Array.iteri
            (fun bit ok -> if not ok then fail "%s %d of %s is never driven"
                (element_kind signal) bit signal.sig_rtl)
            driven;
          let bits = List.init (Array.length driven)
            (fun bit -> (Ir.Ref (element_name signal bit), element_ty signal)) in
          let value, ty = match signal.sig_length with
            | None -> concatenate (List.rev bits)
            | Some _ -> (Ir.Array (List.map fst bits), element_ty signal) in
          Some
            {
              pending_produces = [ signal.sig_spade ];
              pending_reads = references value;
              pending_stmt =
                Ir.Let
                  {
                    Ir.let_comments = signal.sig_comments;
                    let_name = signal.sig_spade;
                    let_ty = ty;
                    let_length = signal.sig_length;
                    let_value = value;
                  };
            })
    (List.rev !(scope.sc_order))

type status =
  | Unvisited
  | Active
  | Done

(* Orders the statements so that each one comes after the ones it reads. Units are visited in the
   order of the source, so the output keeps the order of the RTL where dependencies allow it. *)
(* Validate the signal graph before attempting atomic statement scheduling. Child
   result edges are derived from checked child IR; only register state is a root. *)
let dependency_analysis roots pendings overrides =
  let graph = Hashtbl.create 32 in
  List.iter (fun pending -> List.iter (fun name ->
    Hashtbl.add graph name (Option.value (Hashtbl.find_opt overrides name)
      ~default:pending.pending_reads)) pending.pending_produces) pendings;
  let active = Hashtbl.create 32 and resolved = Hashtbl.create 32 in
  let rec dependencies name =
    if List.mem name roots then [name] else
    match Hashtbl.find_opt resolved name with
    | Some values -> values
    | None ->
        if Hashtbl.mem active name then fail "combinational loop through %s" name;
        let reads = match Hashtbl.find_opt graph name with
          | Some reads -> reads | None -> fail "%s is read but never driven" name in
        Hashtbl.add active name ();
        let values = List.concat_map dependencies reads |> List.sort_uniq String.compare in
        Hashtbl.remove active name;
        Hashtbl.add resolved name values;
        values in
  List.iter (fun pending ->
    List.iter (fun name -> ignore (dependencies name))
      (pending.pending_produces @ pending.pending_reads)) pendings;
  dependencies

exception Forward_references

let schedule (inputs : string list) (pendings : pending list) : Ir.stmt list * bool =
  let units = Array.of_list pendings in
  let producer = Hashtbl.create 32 in
  Array.iteri
    (fun position (pending : pending) ->
      List.iter (fun spade -> Hashtbl.replace producer spade position) pending.pending_produces)
    units;
  let status = Array.make (Array.length units) Unvisited in
  let order = ref [] in
  let rec demand name =
    match Hashtbl.find_opt producer name with
    | Some position -> visit position
    | None -> if not (List.mem name inputs) then fail "%s is read but never driven" name
  and visit position =
    match status.(position) with
    | Done -> ()
    | Active -> raise Forward_references
    | Unvisited ->
        status.(position) <- Active;
        List.iter demand units.(position).pending_reads;
        status.(position) <- Done;
        order := units.(position).pending_stmt :: !order
  in
  try
    Array.iteri (fun position _ -> visit position) units;
    (List.rev !order, false)
  with Forward_references ->
    (* The signal graph already passed; the remaining cycle is only between atomic
       tuple bindings. Spade declarations permit these forward result references. *)
    (List.map (fun pending -> pending.pending_stmt) pendings, true)

let located (name : string) (f : unit -> 'a) : 'a =
  try f () with
  | Error message -> raise (Error (Printf.sprintf "module %s: %s" name message))
  | Const_eval.Error message -> raise (Error (Printf.sprintf "module %s: %s" name message))
  | Lazy.Undefined -> raise (Error (Printf.sprintf "module %s: a constant depends on itself" name))

(* The modules and packages of all the sources. A module name may be defined only once. *)
let context ?(constant_inputs = []) (units : unit_def list) : context =
  let modules = Hashtbl.create 16 in
  let packages = Hashtbl.create 8 in
  List.iter
    (fun (definition : unit_def) ->
      match definition with
      | Module m ->
          if Hashtbl.mem modules m.mname then fail "module %s is defined more than once" m.mname;
          Hashtbl.replace modules m.mname m
      | Package p ->
          if Hashtbl.mem packages p.pname_ then fail "package %s is defined more than once" p.pname_;
          Hashtbl.replace packages p.pname_ p)
    units;
  { modules; packages; constant_inputs; package_tables = Hashtbl.create 8;
      generate_package_tables = Hashtbl.create 8;
      specializations = Hashtbl.create 8; pending_modules = ref [];
      lowered_modules = Hashtbl.create 16 }

(* A let whose value is another name only copies it. Its readers name the copied name instead, so
   the output has no wire that nothing reads. An output keeps its let, because the module returns it.
   The comments of a dropped let go to the next statement, so the RTL's explanations are kept. *)
let inline_aliases (outputs : string list) (body : Ir.stmt list) : Ir.stmt list =
  let aliases : (string, string) Hashtbl.t = Hashtbl.create 8 in
  let carried = ref [] in
  let keep comments =
    let comments = !carried @ comments in
    carried := [];
    comments
  in
  let rec substitute (e : Ir.expr) : Ir.expr =
    match e with
    | Ir.Lit _ -> e
    | Ir.Ref name -> Ir.Ref (match Hashtbl.find_opt aliases name with Some source -> source | None -> name)
    | Ir.Unop (operator, operand) -> Ir.Unop (operator, substitute operand)
    | Ir.Truncate (width, value) -> Ir.Truncate (width, substitute value)
    | Ir.Binop (operator, left, right) -> Ir.Binop (operator, substitute left, substitute right)
    | Ir.Mux (condition, when_true, when_false) ->
        Ir.Mux (substitute condition, substitute when_true, substitute when_false)
    | Ir.Concat (high, low) -> Ir.Concat (substitute high, substitute low)
    | Ir.Index (name, index) -> Ir.Index (name, substitute index)
    | Ir.Array values -> Ir.Array (List.map substitute values)
  in
  List.filter_map
    (fun (stmt : Ir.stmt) ->
      match stmt with
      | Ir.Let def -> (
          let value = substitute def.Ir.let_value in
          match value with
          | Ir.Ref source when not (List.mem def.Ir.let_name outputs) ->
              Hashtbl.replace aliases def.Ir.let_name source;
              carried := !carried @ def.Ir.let_comments;
              None
          | Ir.Lit _ | Ir.Ref _ | Ir.Unop _ | Ir.Binop _ | Ir.Mux _ | Ir.Concat _ | Ir.Truncate _
          | Ir.Index _ | Ir.Array _ ->
              Some
                (Ir.Let { def with Ir.let_comments = keep def.Ir.let_comments; let_value = value }))
      | Ir.Reg def ->
          Some
            (Ir.Reg { def with Ir.reg_comments = keep def.Ir.reg_comments;
                               reg_value = substitute def.Ir.reg_value })
      | Ir.Let_inst def ->
          Some
            (Ir.Let_inst
               {
                 def with
                 Ir.inst_comments = keep def.Ir.inst_comments;
                 inst_args = List.map (fun (name, value) -> (name, substitute value)) def.Ir.inst_args;
               }))
    body

let rec module_ir (ctx : context) (m : module_def) : Ir.modul =
  match Hashtbl.find_opt ctx.lowered_modules m.mname with
  | Some lowered -> lowered
  | None ->
  let lowered = located m.mname (fun () ->
      if List.mem m.mname reserved_words then fail "%s is a Spade keyword and cannot be a module name" m.mname;
      let selected = select_module ctx m in
      let clocks = selected_clocks ctx [ m.mname ] selected in
      let scope =
        {
          sc_ctx = ctx;
          sc_prefix = "";
          sc_constants = selected.selected_constants;
          sc_checked_constants = selected.selected_checked_constants;
          sc_signals = Hashtbl.create 16;
          sc_order = ref [];
          sc_spade_names = Hashtbl.create 16;
          sc_elements = Hashtbl.create 4;
          sc_whole = Hashtbl.create 16;
          sc_clocks = clocks;
          sc_extra = ref [];
          sc_dependencies = Hashtbl.create 16;
        }
      in
      List.iter (declare_port scope) m.mports;
      let next_scope = ref 0 in
      (* Declare a complete lexical scope before visiting its children, so forward
         references work without leaking child declarations into parents or siblings. *)
      let rec scope_items local_scope selection =
        let direct = List.filter_map
          (function Direct_item item -> Some item | Nested_scope _ -> None)
          selection.selected_items in
        declare_items local_scope direct;
        List.concat_map
          (function
            | Direct_item item -> [ (local_scope, item) ]
            | Nested_scope nested ->
                incr next_scope;
                let signals = Hashtbl.copy local_scope.sc_signals in
                List.iter (Hashtbl.remove signals) nested.selected_bindings;
                let child_scope =
                  { local_scope with
                    sc_prefix = "__gen" ^ string_of_int !next_scope ^ "_";
                    sc_constants = nested.selected_constants;
                    sc_checked_constants = nested.selected_checked_constants;
                    sc_signals = signals }
                in
                scope_items child_scope nested)
          selection.selected_items
      in
      let items = scope_items scope selected in
      let clocks = List.concat_map
        (fun (local_scope, item) ->
          List.map
            (fun name ->
              let signal = find_signal local_scope name in
              if signal.sig_role <> Input_signal || signal.sig_width <> 1 || signal.sig_length <> None then
                fail "clock %s must be a one-bit input port" name;
              signal.sig_spade)
            (item_clocks ctx [ m.mname ] local_scope.sc_checked_constants item)) items
        |> List.sort_uniq String.compare in
      if List.length clocks > 1 then fail "multiple clocks are not supported";
      let items = List.map (fun (local_scope, item) -> ({ local_scope with sc_clocks = clocks }, item)) items in
      let mark_bits local_scope target =
        match target with
        | Name _ | Index (Name _, _) -> ()
        | Index _ | Part _ | Indexed _ ->
            (match target_name target with
            | None -> ()
            | Some name ->
                let signal = find_signal local_scope name in
                (match signal.sig_length with
                | Some length when is_packed_array signal ->
                    if length > 4096 / signal.sig_width then fail "a packed value wider than 4096 bits is not supported yet";
                    signal.sig_width <- signal.sig_width * length;
                    signal.sig_length <- None
                | Some _ -> fail "sub-word drivers of storage arrays are not supported"
                | None -> ());
                signal.sig_bitwise <- true)
        | Number _ | String_lit _ | Unary _ | Binary _ | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> () in
      let rec flatten_comb_target local_scope = function
        | Assign { lhs; _ } ->
            (match target_name lhs with
            | Some name ->
                let signal = find_signal local_scope name in
                (match signal.sig_length with
                | Some length when is_packed_array signal ->
                    if length > 4096 / signal.sig_width then fail "a packed value wider than 4096 bits is not supported yet";
                    signal.sig_width <- signal.sig_width * length;
                    signal.sig_length <- None
                | Some _ | None -> ())
            | None -> ())
        | If (_, yes, no) -> List.iter (flatten_comb_target local_scope) (yes @ no)
        | Case (_, arms) -> List.iter (fun (_, body) -> List.iter (flatten_comb_target local_scope) body) arms
        | Block { decls = []; body; _ } | For { body; _ } -> List.iter (flatten_comb_target local_scope) body
        | Block _ | System_stmt _ | Null_stmt | Comment_stmt _ -> () in
      List.iter (fun (local_scope, item) -> match item with
        | Assign_item { lhs; _ } -> mark_bits local_scope lhs
        | Always_comb_item { body; _ } -> List.iter (flatten_comb_target local_scope) body
        | Instance_item { module_name; parameters; connections; _ } ->
            let child = specialize_child ctx ~checked_constants:local_scope.sc_checked_constants module_name parameters in
            List.iter (fun port -> if port.cp_direction = Output then
              match List.assoc_opt port.cp_rtl connections with
              | Some (Some target) -> mark_bits local_scope target
              | Some None | None -> ()) (child_ports ctx child)
        | Decl_item _ | Always_ff_item _ | Generate_for_item _
        | Generate_if_item _ | Generate_block_item _ | System_item _ -> ()) items;
      List.iter (fun (local_scope, item) ->
        mark_elements local_scope [ item ];
        match item with
        | Instance_item { module_name; parameters; connections; _ } ->
            let child = specialize_child ctx ~checked_constants:local_scope.sc_checked_constants module_name parameters in
            List.iter (fun port -> if port.cp_direction = Output then
              match List.assoc_opt port.cp_rtl connections with
              | Some (Some target) -> mark_element_target local_scope target
              | Some None | None -> ()) (child_ports ctx child)
        | Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Generate_for_item _
        | Generate_if_item _ | Generate_block_item _ | System_item _ -> ()) items;
      (* The element drivers must be recorded before the vectors they complete are checked. *)
      let drivers = List.concat_map (fun (local_scope, item) -> drive_items (module_ir ctx) local_scope [ item ]) items in
      let sequential, registers = sequential_drivers items in
      let pendings = drivers @ List.rev !(scope.sc_extra) @ element_units scope @ sequential in
      let is_driven spade =
        List.mem spade registers
        || List.exists (fun pending -> List.mem spade pending.pending_produces) pendings
      in
      let ports direction = List.filter (fun (port : port) -> port.direction = direction) m.mports in
      let inputs =
        List.map
          (fun (port : port) ->
            let signal = find_signal scope port.pname in
            {
              Ir.arg_name = signal.sig_spade;
              arg_ty = ty_of_width signal.sig_width;
              arg_comments = signal.sig_comments;
            })
          (ports Input)
      in
      let outputs =
        List.map
          (fun (port : port) ->
            let signal = find_signal scope port.pname in
            { Ir.arg_name = signal.sig_spade; arg_ty = ty_of_width signal.sig_width; arg_comments = [] })
          (ports Output)
      in
      if outputs = [] then fail "a module needs an output, and this one has none";
      List.iter
        (fun (arg : Ir.arg) ->
          if not (is_driven arg.Ir.arg_name) then fail "output %s is never driven" arg.Ir.arg_name)
        outputs;
      let input_names = List.map (fun (arg : Ir.arg) -> arg.Ir.arg_name) inputs in
      let roots = registers @ input_names in
      let dependencies = dependency_analysis roots pendings scope.sc_dependencies in
      let body, forward = schedule roots pendings in
      let body = if forward then body else
        inline_aliases (List.map (fun (arg : Ir.arg) -> arg.Ir.arg_name) outputs) body in
      {
        Ir.mod_name = m.mname;
        mod_clocks = clocks;
        mod_comments = source_comments m.mcomments;
        mod_inputs = inputs;
        mod_outputs = outputs;
        mod_body = body;
        mod_forward = forward;
        mod_dependencies = List.map (fun (output : Ir.arg) ->
          output.Ir.arg_name, List.filter (fun name -> List.mem name input_names)
            (dependencies output.Ir.arg_name)) outputs;
      }) in
  Hashtbl.add ctx.lowered_modules m.mname lowered;
  lowered
