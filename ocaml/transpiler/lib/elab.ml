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
      | Some width when value.Const_eval.number < 0 || value.Const_eval.number >= 1 lsl width ->
          overflow ()
      | Some _ | None -> ());
      value
  | Number _ | Name _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _
  | Conditional _ | Concat _ | Replicate _ | Call _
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
    if number < 0 || number >= 1 lsl width then
      fail "constant %s = %d does not fit in %d bits" decl.name number width;
    { Const_eval.number; width = Some width }
  in
  match decl.dtype with
  | None -> raw
  | Some dtype -> (
      match dtype.base with
      | Integer -> { Const_eval.number; width = None }
      | Logic | Bit | Implicit -> fitted (packed_width ctx table (Some dtype))
      | Named _ | Enum _ -> fail "constant %s has an unsupported type" decl.name)

and packed_width (ctx : context) (table : table) (dtype : data_type option) : int =
  List.fold_left
    (fun width dimension ->
      if dimension > 60 / width then fail "a packed value wider than 60 bits is not supported yet";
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
      (match dtype.packed with
      | [] -> []
      | [ single ] -> [ dimension single ]
      | [ outer; inner ] -> [ dimension outer; dimension inner ]
      | _ -> fail "more than two packed dimensions are not supported yet")

and range_width (ctx : context) (table : table) (msb : expr) (lsb : expr) : int =
  let bound e = (eval_constant (lookup_constant ctx table) e).Const_eval.number in
  let high = bound msb in
  let low = bound lsb in
  if low <> 0 then fail "packed ranges must end at bit 0, but this one ends at bit %d" low;
  if high < 0 then fail "the packed range [%d:%d] is empty" high low;
  if high > 59 then fail "a width of %d bits is not supported yet" (high + 1);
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
      List.iter
        (function
          | Range (high, low) ->
              ignore (generate_constant ctx constants high);
              ignore (generate_constant ctx constants low)
          | Count _ -> fail "an unpacked dimension cannot be part of a packed type")
        dtype.packed;
      let width = packed_width ctx constants (Some dtype) in
      if raw.Const_eval.number >= 1 lsl width then fail "constant %s does not fit in %d bits" decl.name width;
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
        | (Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _
          | Instance_item _ | Generate_for_item _ | System_item _) as item -> [ Direct_item item ])
      items
  in
  { selected_constants = constants; selected_bindings = bindings; selected_items }

let select_module ctx (m : module_def) =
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
  sig_width : int;
  sig_length : int option;  (** An internal word array, not a flattened vector. *)
  sig_packed : int list;  (** Empty for scalars; outer-to-inner sizes otherwise. *)
  sig_variable : bool;

  sig_role : role;
  sig_comments : string list;
}

type scope = {
  sc_ctx : context;
  sc_prefix : string;
  sc_constants : table;
  sc_signals : (string, signal) Hashtbl.t;
  sc_order : signal list ref;  (** Declaration order, latest first. *)
  sc_spade_names : (string, unit) Hashtbl.t;
  sc_elements : (string, bool array) Hashtbl.t;  (** Driven bits, keyed by unique Spade name. *)
  sc_whole : (string, unit) Hashtbl.t;  (** Whole drivers, keyed by unique Spade name. *)
  sc_clocks : string list;
}

(* One let or one instance, with the Spade names it defines and the names it reads. *)
type pending = {
  pending_produces : string list;
  pending_reads : string list;
  pending_stmt : Ir.stmt;
}

type child_port = {
  cp_rtl : string;
  cp_direction : direction;
  cp_width : int;
}

let element_name (signal : signal) (bit : int) : string =
  signal.sig_spade ^ "_" ^ string_of_int bit

let find_signal (scope : scope) (name : string) : signal =
  match Hashtbl.find_opt scope.sc_signals name with
  | Some signal -> signal
  | None -> fail "%s is not declared" name

let declare (scope : scope) ?(length = None) ~packed ?(variable = true) ?(two_state = false)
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
      sig_packed = packed; sig_variable = variable;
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

let array_length scope dimension =
  let integer e = (eval_constant (lookup_constant scope.sc_ctx scope.sc_constants) e).Const_eval.number in
  let length =
    match dimension with
    | Count n -> integer n
    | Range (high, low) ->
        if integer low <> 0 then fail "array ranges must end at index 0";
        integer high + 1
  in
  if length < 1 || length > 1024 then fail "array length must be in 1 to 1024";
  length

let declare_decl (scope : scope) (decl : decl) : unit =
  match decl.kind with
  | Wire | Var ->
      if decl.kind = Var && decl.init <> None then
        fail "%s is initialised in its declaration; use a continuous assign instead" decl.name;
      let dtype, length, packed =
        match (decl.dtype, decl.unpacked) with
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
                (decl.dtype, None, packed_dimensions scope.sc_ctx scope.sc_constants decl.dtype))
        | Some { packed = _ :: _ :: _; _ }, [ _ ] ->
            fail "multi-dimensional packed elements of unpacked arrays are not supported yet"
        | _, [ dimension ] ->
            (decl.dtype, Some (array_length scope dimension),
             packed_dimensions scope.sc_ctx scope.sc_constants decl.dtype)
        | _, [] -> (decl.dtype, None, [])
        | _ -> fail "%s has more than one unpacked dimension" decl.name
      in
      if length <> None && (decl.kind <> Var || decl.init <> None) then
        fail "array %s must be an uninitialised variable" decl.name;
      let width = packed_width scope.sc_ctx scope.sc_constants dtype in
      let two_state = match dtype with Some dtype -> dtype.base = Bit | None -> false in
      declare scope ~length ~packed ~variable:(decl.kind = Var) ~two_state ~rtl:decl.name ~width ~role:Net_signal
        ~comments:decl.comments ()
  | Param -> fail "parameter %s in a module body is not supported yet" decl.name
  | Local_param -> ()
  | Genvar -> fail "genvar %s is not supported yet" decl.name
  | Typedef -> fail "typedef %s is not supported yet" decl.name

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

(* The vector that a target such as x[i] names, or None when the target is not a bit select. *)
let bit_select_name (lhs : expr) : string option =
  match lhs with
  | Index (base, _) -> plain_name base
  | Number _ | String_lit _ | Name _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _
  | Concat _ | Replicate _ | Cast _ | Call _ ->
      None

(* A vector that an assign drives one bit at a time gets one let per bit, named like Name_bit,
   and one let for the whole vector. The bits are recorded here, before any expression is lowered,
   because a read of one bit must name the bit's let, which may come later in the source. *)
let mark_elements (scope : scope) (items : item list) : unit =
  List.iter
    (fun (item : item) ->
      match item with
      | Assign_item { lhs; _ } -> (
          match bit_select_name lhs with
          | None -> ()
          | Some name ->
              let signal = find_signal scope name in
              if signal.sig_length <> None then fail "continuous array writes are not supported";
              if signal.sig_packed = [] then fail "a packed select has no remaining dimension";
              if List.length signal.sig_packed > 1 then
                fail "continuous packed word writes are not supported";
              if signal.sig_width > 1 && not (Hashtbl.mem scope.sc_elements signal.sig_spade) then begin
                for bit = 0 to signal.sig_width - 1 do
                  let element = element_name signal bit in
                  if Hashtbl.mem scope.sc_spade_names element then
                    fail "bit %d of %s would be named %s, which is already a name" bit name element
                done;
                Hashtbl.replace scope.sc_elements signal.sig_spade (Array.make signal.sig_width false)
              end)
      | Decl_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
      | Generate_if_item _ | Generate_block_item _ | System_item _ ->
          ())
    items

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
      if total > 60 then fail "a concatenation of %d bits is not supported yet" total;
      let rec nest = function
        | [] -> fail "an empty concatenation"
        | [ (value, _) ] -> value
        | (value, _) :: rest -> Ir.Concat (value, nest rest)
      in
      (nest bits, Ir.Uint total)

let constant_index (scope : scope) (e : expr) : int =
  (eval_constant (lookup_constant scope.sc_ctx scope.sc_constants) e).Const_eval.number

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
  | Part _ -> fail "selects after a part select are not supported"
  | Number _ | String_lit _ | Indexed _ | Unary _ | Binary _ | Conditional _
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

let rec lower (scope : scope) (e : expr) : Ir.expr * Ir.ty =
  match e with
  | Number text -> (
      let value = Const_eval.parse_literal text in
      match value.Const_eval.width with
      | Some width -> literal width value.Const_eval.number
      | None -> fail "the literal %s needs a size, such as 4'd%d" text value.Const_eval.number)
  | String_lit text -> fail "the string %s is not supported" text
  | Name name -> reference scope name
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
  | Indexed _ -> fail "indexed part selects are not supported yet"
  | Unary (operator, operand) -> unary scope operator operand
  | Binary (operator, left, right) -> binary scope operator left right
  | Conditional (condition, when_true, when_false) -> conditional scope condition when_true when_false
  | Concat items -> concatenate (List.map (lower scope) items)
  | Replicate (count, items) -> replicate scope count items
  | Cast (Cast_size _, _) when is_constant scope e ->
      let value = eval_constant (lookup_constant scope.sc_ctx scope.sc_constants) e in
      literal (Option.get value.Const_eval.width) value.Const_eval.number
  | Cast ((Cast_size _ | Cast_signed | Cast_unsigned), _) -> fail "only constant size casts are supported"
  | Call (name, _) -> fail "%s is not supported yet" name

and reference (scope : scope) (name : string) : Ir.expr * Ir.ty =
  match Hashtbl.find_opt scope.sc_signals name with
  | Some _ ->
      let signal = data_signal scope name in
      (match signal.sig_length with
      | Some length when is_packed_array signal ->
          if length > 60 / signal.sig_width then
            fail "a packed value wider than 60 bits is not supported yet";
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
      let index, _ = array_index scope name length index in
      (Ir.Index (signal.sig_spade, index), ty_of_width signal.sig_width)
  | None when signal.sig_packed = [] -> fail "a packed select has no remaining dimension"
  | None when List.length signal.sig_packed > 1 -> packed_index scope (Name name) index
  | None ->
      let bit = constant_index scope index in
      if bit < 0 || bit >= signal.sig_width then
        fail "bit %d is outside %s, which is %d bits wide" bit name signal.sig_width;
      let width = signal.sig_width in
      if Hashtbl.mem scope.sc_elements signal.sig_spade then (Ir.Ref (element_name signal bit), Ir.Bool)
      else if width = 1 then (Ir.Ref signal.sig_spade, Ir.Bool)
      else
        let shifted = Ir.Binop (Ir.Shift_right, Ir.Ref signal.sig_spade, Ir.Lit (Ir.Uint width, bit)) in
        let masked = Ir.Binop (Ir.Bit_and, shifted, Ir.Lit (Ir.Uint width, 1)) in
        (Ir.Binop (Ir.Not_equal, masked, Ir.Lit (Ir.Uint width, 0)), Ir.Bool)

and packed_index scope base index =
  let position = constant_index scope index in
  match packed_shape scope base with
  | [] -> fail "a packed select has no remaining dimension"
  | count :: rest ->
      if position < 0 || position >= count then
        fail "index %d is outside a packed dimension of %d elements" position count;
      let stride = List.fold_left ( * ) 1 rest in
      let value, ty = lower scope base in
      packed_slice value ty (position * stride) stride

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
      | Ir.Uint width -> (Ir.Binop (Ir.Equal, value, Ir.Lit (ty, (1 lsl width) - 1)), Ir.Bool))
  | "|" -> (
      match ty with
      | Ir.Bool -> (value, Ir.Bool)
      | Ir.Uint _ -> (Ir.Binop (Ir.Not_equal, value, Ir.Lit (ty, 0)), Ir.Bool))
  | _ -> fail "the unary operator %s is not supported yet" operator

and binary (scope : scope) (operator : string) (left : expr) (right : expr) : Ir.expr * Ir.ty =
  let a, ta = lower scope left in
  let b, tb = lower scope right in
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
  | _ -> fail "the binary operator %s is not supported yet" operator

and conditional (scope : scope) (condition : expr) (when_true : expr) (when_false : expr) : Ir.expr * Ir.ty =
  let c, tc = lower scope condition in
  if tc <> Ir.Bool then fail "the condition of ?: must be one bit wide";
  let a, ta = lower scope when_true in
  let b, tb = lower scope when_false in
  if ta <> tb then
    fail "the two values of ?: are %d and %d bits wide" (width_of_ty ta) (width_of_ty tb);
  (Ir.Mux (c, a, b), ta)

and replicate (scope : scope) (count : expr) (items : expr list) : Ir.expr * Ir.ty =
  let copies = constant_index scope count in
  if copies < 1 then fail "a replication count must be at least 1";
  let value, ty = concatenate (List.map (lower scope) items) in
  match ty with
  | Ir.Bool when copies = 1 -> (value, ty)
  | Ir.Bool ->
      if copies > 60 then fail "a replication of %d bits is not supported yet" copies;
      ( Ir.Mux (value, Ir.Lit (Ir.Uint copies, (1 lsl copies) - 1), Ir.Lit (Ir.Uint copies, 0)),
        Ir.Uint copies )
  | Ir.Uint _ -> concatenate (List.init copies (fun _ -> (value, ty)))

(* The value of a right-hand side, which must have the width of its target. *)
let checked_value (scope : scope) (target : string) (expected : Ir.ty) (rhs : expr) : Ir.expr =
  let value, actual = lower scope rhs in
  if actual <> expected then
    fail "%s needs a %d-bit value, but this value is %d bits wide" target (width_of_ty expected)
      (width_of_ty actual);
  value

let claim_whole (scope : scope) (signal : signal) : unit =
  if signal.sig_role = Input_signal then fail "input %s cannot be driven" signal.sig_rtl;
  if Hashtbl.mem scope.sc_elements signal.sig_spade then
    fail "%s is driven bit by bit and as a whole" signal.sig_rtl;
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
          let_value = value;
        };
  }

let element_driver (scope : scope) (name : string) (bit : int) (rhs : expr) (comments : string list) :
    pending =
  let signal = find_signal scope name in
  if signal.sig_role = Input_signal then fail "input %s cannot be driven" name;
  if Hashtbl.mem scope.sc_whole signal.sig_spade then fail "%s is driven as a whole and bit by bit" name;
  if bit < 0 || bit >= signal.sig_width then
    fail "bit %d is outside %s, which is %d bits wide" bit name signal.sig_width;
  let driven =
    match Hashtbl.find_opt scope.sc_elements signal.sig_spade with
    | Some driven -> driven
    | None -> fail "%s has no bit drivers" name
  in
  if driven.(bit) then fail "bit %d of %s has two drivers" bit name;
  driven.(bit) <- true;
  let element = element_name signal bit in
  let value = checked_value scope (Printf.sprintf "bit %d of %s" bit name) Ir.Bool rhs in
  {
    pending_produces = [ element ];
    pending_reads = references value;
    pending_stmt =
      Ir.Let { Ir.let_comments = comments; let_name = element; let_ty = Ir.Bool; let_value = value };
  }

let assignment (scope : scope) (lhs : expr) (rhs : expr) (comments : string list) : pending =
  match lhs with
  | Name name -> whole_driver scope name rhs comments
  | Index (base, index) -> (
      match plain_name base with
      | None -> fail "only a plain name, or one bit of a plain name, can be assigned"
      | Some name ->
          let bit = constant_index scope index in
          if (find_signal scope name).sig_width = 1 then begin
            if bit <> 0 then fail "bit %d is outside %s, which is 1 bit wide" bit name;
            whole_driver scope name rhs comments
          end
          else element_driver scope name bit rhs comments)
  | Number _ | String_lit _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _ | Concat _
  | Replicate _ | Cast _ | Call _ ->
      fail "only a plain name, or one bit of a plain name, can be assigned"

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

let rec selected_clocks selected =
  List.concat_map
    (function
      | Direct_item item -> clock_names [ item ]
      | Nested_scope nested -> selected_clocks nested)
    selected.selected_items

let child_ports (ctx : context) (child : module_def) : child_port list =
  let selected = select_module ctx child in
  if selected_clocks selected <> [] then
    fail "instances of sequential module %s are not supported" child.mname;
  let table = selected.selected_constants in
  List.map
    (fun (port : port) ->
      {
        cp_rtl = port.pname;
        cp_direction = port.direction;
        cp_width = packed_width ctx table (Some port.ptype);
      })
    child.mports

(* An instance is one let that binds all of its outputs at once. Every input must be connected,
   and every output connects to a whole net of the same width or to nothing. *)
let instance_driver (scope : scope) (comments : string list) (module_name : string)
    (parameters : (string * expr) list) (connections : (string * expr option) list) : pending =
  if parameters <> [] then fail "parameter overrides on %s are not supported yet" module_name;
  let child =
    match Hashtbl.find_opt scope.sc_ctx.modules module_name with
    | Some child -> child
    | None -> fail "module %s is not in the sources" module_name
  in
  let ports = child_ports scope.sc_ctx child in
  if not (List.exists (fun port -> port.cp_direction = Output) ports) then
    fail "module %s has no output, so an instance of it cannot be written in Spade" module_name;
  List.iter
    (fun (name, _) ->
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
              args := (spade_name port.cp_rtl, checked_value scope target ty value) :: !args
          | Some None | None -> fail "input port %s of %s is not connected" port.cp_rtl module_name)
      | Output -> (
          match connection with
          | None | Some None -> results := (None, ty) :: !results
          | Some (Some value) -> (
              match plain_name value with
              | None -> fail "output %s of %s must be connected to a plain net" port.cp_rtl module_name
              | Some net ->
                  let signal = find_signal scope net in
                  if signal.sig_length <> None then fail "array instance connections are not supported";
                  if signal.sig_width <> port.cp_width then
                    fail "output %s of %s is %d bits wide, but %s is %d bits" port.cp_rtl module_name
                      port.cp_width net signal.sig_width;
                  claim_whole scope signal;
                  results := (Some signal.sig_spade, ty) :: !results;
                  produced := signal.sig_spade :: !produced;
                  notes := !notes @ signal.sig_comments))
      | Inout -> fail "inout ports are not supported yet")
    ports;
  let args = List.rev !args in
  {
    pending_produces = List.rev !produced;
    pending_reads = List.concat_map (fun (_, value) -> references value) args;
    pending_stmt =
      Ir.Let_inst
        {
          Ir.inst_comments = !notes;
          inst_results = List.rev !results;
          inst_entity = module_name;
          inst_args = args;
        };
  }

let drive_items (scope : scope) (items : item list) : pending list =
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
      | Assign_item { comments; lhs; rhs; _ } -> [ assignment scope lhs rhs comments ]
      | Instance_item { comments; module_name; parameters; connections; _ } ->
          [ instance_driver scope comments module_name parameters connections ]
      | Always_ff_item _ | Generate_for_item _ -> []
      | Always_comb_item _ -> fail "always_comb blocks are not supported yet"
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
            state_owners = Array.make count None }
        in
        Hashtbl.add states signal.sig_spade state;
        order := state :: !order;
        state
  in
  let conjunction a b =
    if a = Ir.Lit (Ir.Bool, 1) then b else Ir.Binop (Ir.Logic_and, a, b)
  in
  let process local_scope clock comments body =
    incr process_id;
    let id = !process_id in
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
      | Assign { lhs; rhs; nonblocking = true } ->
          let signal, selection =
            match lhs with
            | Name name ->
                let signal = data_signal local_scope name in
                if signal.sig_length <> None then fail "whole-array writes are not supported: %s" name;
                (signal, None)
            | Index (Name name, index) ->
                let signal = data_signal local_scope name in
                (match signal.sig_length with
                | None -> fail "partial scalar writes in always_ff are not supported: %s" name
                | Some length -> (signal, Some (array_index local_scope name length index)))
            | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
            | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
                fail "always_ff targets must be whole scalars or whole array words"
          in
          if not signal.sig_variable then fail "always_ff cannot drive wire %s" signal.sig_rtl;

          let value = checked_value local_scope signal.sig_rtl (ty_of_width signal.sig_width) rhs in
          let state = state_for local_scope signal clock comments in
          let update index condition =
            (match state.state_owners.(index) with
            | Some owner when owner <> id ->
                fail "%s has overlapping always_ff drivers" signal.sig_rtl
            | _ -> state.state_owners.(index) <- Some id);
            state.state_next.(index) <-
              (if condition = Ir.Lit (Ir.Bool, 1) then value
               else Ir.Mux (condition, value, state.state_next.(index)))
          in
          (match selection with
          | None -> update 0 guard
          | Some (_, Some index) -> update index guard
          | Some (address, None) ->
              let width = index_width (Array.length state.state_next) in
              Array.iteri
                (fun index _ ->
                  let selected = Ir.Binop (Ir.Equal, address, Ir.Lit (Ir.Uint width, index)) in
                  update index (conjunction guard selected))
                state.state_next)
      | If (condition, yes, no) ->
          let condition = checked_value local_scope "always_ff condition" Ir.Bool condition in
          statements (conjunction guard condition) yes;
          statements (conjunction guard (Ir.Unop (Ir.Logic_not, condition))) no
      | Block { decls = []; body; _ } -> statements guard body
      | Block _ -> fail "local declarations in always_ff are not supported"
      | Null_stmt | Comment_stmt _ -> ()
      | Case _ -> fail "case statements in always_ff are not supported"
      | For _ -> fail "procedural loops in always_ff are not supported"
      | System_stmt _ -> fail "system tasks in always_ff are not supported"
    in
    statements (Ir.Lit (Ir.Bool, 1)) body
  in
  List.iter
    (fun (scope, item) -> match item with
      | Always_ff_item { clock; comments; body; _ } -> process scope clock comments body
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
            let local_scope = { scope with sc_constants = constants } in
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

(* A vector driven bit by bit is one concat of its bit lets, after every bit is checked to be
   driven. *)
let element_units (scope : scope) : pending list =
  List.filter_map
    (fun (signal : signal) ->
      match Hashtbl.find_opt scope.sc_elements signal.sig_spade with
      | None -> None
      | Some driven ->
          Array.iteri
            (fun bit ok -> if not ok then fail "bit %d of %s is never driven" bit signal.sig_rtl)
            driven;
          let bits = List.init signal.sig_width (fun bit -> (Ir.Ref (element_name signal bit), Ir.Bool)) in
          let value, ty = concatenate (List.rev bits) in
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
let schedule (inputs : string list) (pendings : pending list) : Ir.stmt list =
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
    | Active ->
        let label =
          match units.(position).pending_produces with
          | name :: _ -> name
          | [] -> "an instance"
        in
        fail "combinational loop through %s" label
    | Unvisited ->
        status.(position) <- Active;
        List.iter demand units.(position).pending_reads;
        status.(position) <- Done;
        order := units.(position).pending_stmt :: !order
  in
  Array.iteri (fun position _ -> visit position) units;
  List.rev !order

let located (name : string) (f : unit -> 'a) : 'a =
  try f () with
  | Error message -> raise (Error (Printf.sprintf "module %s: %s" name message))
  | Const_eval.Error message -> raise (Error (Printf.sprintf "module %s: %s" name message))
  | Lazy.Undefined -> raise (Error (Printf.sprintf "module %s: a constant depends on itself" name))

(* The modules and packages of all the sources. A module name may be defined only once. *)
let context (units : unit_def list) : context =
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
  { modules; packages; package_tables = Hashtbl.create 8;
      generate_package_tables = Hashtbl.create 8 }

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

let module_ir (ctx : context) (m : module_def) : Ir.modul =
  located m.mname (fun () ->
      if List.mem m.mname reserved_words then fail "%s is a Spade keyword and cannot be a module name" m.mname;
      let selected = select_module ctx m in
      let clocks = selected_clocks selected in
      let scope =
        {
          sc_ctx = ctx;
          sc_prefix = "";
          sc_constants = selected.selected_constants;
          sc_signals = Hashtbl.create 16;
          sc_order = ref [];
          sc_spade_names = Hashtbl.create 16;
          sc_elements = Hashtbl.create 4;
          sc_whole = Hashtbl.create 16;
          sc_clocks = clocks;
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
            (clock_names [ item ])) items
        |> List.sort_uniq String.compare in
      if List.length clocks > 1 then fail "multiple clocks are not supported";
      let items = List.map (fun (local_scope, item) -> ({ local_scope with sc_clocks = clocks }, item)) items in
      List.iter (fun (local_scope, item) -> mark_elements local_scope [ item ]) items;
      (* The element drivers must be recorded before the vectors they complete are checked. *)
      let drivers = List.concat_map (fun (local_scope, item) -> drive_items local_scope [ item ]) items in
      let sequential, registers = sequential_drivers items in
      let pendings = drivers @ element_units scope @ sequential in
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
      let body = schedule (registers @ List.map (fun (arg : Ir.arg) -> arg.Ir.arg_name) inputs) pendings in
      let body = inline_aliases (List.map (fun (arg : Ir.arg) -> arg.Ir.arg_name) outputs) body in
      {
        Ir.mod_name = m.mname;
        mod_comments = source_comments m.mcomments;
        mod_inputs = inputs;
        mod_outputs = outputs;
        mod_body = body;
      })
