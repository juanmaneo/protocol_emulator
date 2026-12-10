(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Elaboration of one parsed module into Ir. Constants are folded, every width is checked, each
   continuous assignment becomes one let, and the lets are put in dependency order. Only the
   combinational subset that the ALU slice uses is accepted. Any other construct is an error that
   names it, so no Spade is written for a module that the elaborator does not understand. *)

open Ast

exception Error of string

let fail fmt = Printf.ksprintf (fun message -> raise (Error message)) fmt

(* Words that Spade 0.21 rejects as names (checked with spade 0.21.0). concat is the built-in that
   the emitter calls, so a signal with that name would shadow it. *)
let reserved_words =
  [ "as"; "assert"; "concat"; "const"; "decl"; "else"; "entity"; "enum"; "false"; "fn"; "for"; "if";
    "impl"; "initial"; "inst"; "inv"; "let"; "match"; "mod"; "mut"; "pipeline"; "pub"; "reg";
    "reset"; "set"; "stage"; "struct"; "trait"; "true"; "type"; "unsafe"; "use"; "where" ]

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
  let raw = Const_eval.eval (lookup_constant ctx table) init in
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
  match dtype with
  | None -> 1
  | Some dtype -> (
      check_plain dtype;
      match dtype.packed with
      | [] -> 1
      | [ Range (msb, lsb) ] -> range_width ctx table msb lsb
      | [ Count _ ] -> fail "an unpacked dimension cannot be part of a packed type"
      | _ :: _ :: _ -> fail "multi-dimensional packed types are not supported yet")

and range_width (ctx : context) (table : table) (msb : expr) (lsb : expr) : int =
  let bound e = (Const_eval.eval (lookup_constant ctx table) e).Const_eval.number in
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

type role =
  | Input_signal
  | Output_signal
  | Net_signal

type signal = {
  sig_rtl : string;
  sig_spade : string;
  sig_width : int;
  sig_role : role;
  sig_comments : string list;
}

type scope = {
  sc_ctx : context;
  sc_constants : table;
  sc_signals : (string, signal) Hashtbl.t;
  sc_order : signal list ref;  (** Declaration order, latest first. *)
  sc_spade_names : (string, unit) Hashtbl.t;
  sc_elements : (string, bool array) Hashtbl.t;  (** Vectors driven bit by bit, and the bits driven. *)
  sc_whole : (string, unit) Hashtbl.t;  (** Signals driven as a whole. *)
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

let declare (scope : scope) ~(rtl : string) ~(width : int) ~(role : role) ~(comments : string list) : unit =
  if Hashtbl.mem scope.sc_signals rtl then fail "%s is declared twice" rtl;
  let spade = spade_name rtl in
  if Hashtbl.mem scope.sc_spade_names spade then fail "%s is already a name in the Spade output" spade;
  let signal =
    { sig_rtl = rtl; sig_spade = spade; sig_width = width; sig_role = role; sig_comments = source_comments comments }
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
  declare scope ~rtl:port.pname ~width ~role ~comments:port.port_comments

let declare_decl (scope : scope) (decl : decl) : unit =
  match decl.kind with
  | Wire | Var ->
      if decl.unpacked <> [] then fail "%s is an unpacked array, which is not supported yet" decl.name;
      if decl.kind = Var && decl.init <> None then
        fail "%s is initialised in its declaration; use a continuous assign instead" decl.name;
      let width = packed_width scope.sc_ctx scope.sc_constants decl.dtype in
      declare scope ~rtl:decl.name ~width ~role:Net_signal ~comments:decl.comments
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

(* The identifier of a plain name, the only expression that a bit select may index. *)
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
              if signal.sig_width > 1 && not (Hashtbl.mem scope.sc_elements name) then begin
                for bit = 0 to signal.sig_width - 1 do
                  let element = element_name signal bit in
                  if Hashtbl.mem scope.sc_spade_names element then
                    fail "bit %d of %s would be named %s, which is already a name" bit name element
                done;
                Hashtbl.replace scope.sc_elements name (Array.make signal.sig_width false)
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
  | Ir.Unop (_, operand) -> references operand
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
  (Const_eval.eval (lookup_constant scope.sc_ctx scope.sc_constants) e).Const_eval.number

let rec lower (scope : scope) (e : expr) : Ir.expr * Ir.ty =
  match e with
  | Number text -> (
      let value = Const_eval.parse_literal text in
      match value.Const_eval.width with
      | Some width -> literal width value.Const_eval.number
      | None -> fail "the literal %s needs a size, such as 4'd%d" text value.Const_eval.number)
  | String_lit text -> fail "the string %s is not supported" text
  | Name name -> reference scope name
  | Index (base, index) -> (
      match plain_name base with
      | Some name -> bit_select scope name index
      | None -> fail "only a plain name can be indexed")
  | Part _ -> fail "part selects are not supported yet"
  | Indexed _ -> fail "indexed part selects are not supported yet"
  | Unary (operator, operand) -> unary scope operator operand
  | Binary (operator, left, right) -> binary scope operator left right
  | Conditional (condition, when_true, when_false) -> conditional scope condition when_true when_false
  | Concat items -> concatenate (List.map (lower scope) items)
  | Replicate (count, items) -> replicate scope count items
  | Cast _ -> fail "size and sign casts are not supported yet"
  | Call (name, _) -> fail "%s is not supported yet" name

and reference (scope : scope) (name : string) : Ir.expr * Ir.ty =
  match Hashtbl.find_opt scope.sc_signals name with
  | Some signal -> (Ir.Ref signal.sig_spade, ty_of_width signal.sig_width)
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
  let signal = find_signal scope name in
  let bit = constant_index scope index in
  if bit < 0 || bit >= signal.sig_width then
    fail "bit %d is outside %s, which is %d bits wide" bit name signal.sig_width;
  let width = signal.sig_width in
  if Hashtbl.mem scope.sc_elements name then (Ir.Ref (element_name signal bit), Ir.Bool)
  else if width = 1 then (Ir.Ref signal.sig_spade, Ir.Bool)
  else
    let shifted = Ir.Binop (Ir.Shift_right, Ir.Ref signal.sig_spade, Ir.Lit (Ir.Uint width, bit)) in
    let masked = Ir.Binop (Ir.Bit_and, shifted, Ir.Lit (Ir.Uint width, 1)) in
    (Ir.Binop (Ir.Not_equal, masked, Ir.Lit (Ir.Uint width, 0)), Ir.Bool)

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
  if Hashtbl.mem scope.sc_elements signal.sig_rtl then
    fail "%s is driven bit by bit and as a whole" signal.sig_rtl;
  if Hashtbl.mem scope.sc_whole signal.sig_rtl then fail "%s has two drivers" signal.sig_rtl;
  Hashtbl.replace scope.sc_whole signal.sig_rtl ()

let whole_driver (scope : scope) (name : string) (rhs : expr) (comments : string list) : pending =
  let signal = find_signal scope name in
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
  if Hashtbl.mem scope.sc_whole name then fail "%s is driven as a whole and bit by bit" name;
  if bit < 0 || bit >= signal.sig_width then
    fail "bit %d is outside %s, which is %d bits wide" bit name signal.sig_width;
  let driven =
    match Hashtbl.find_opt scope.sc_elements name with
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

let child_ports (ctx : context) (child : module_def) : child_port list =
  if child.mparams <> [] then fail "module %s has parameters, which are not supported yet" child.mname;
  let table = constant_table ctx (local_params child.mitems) in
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
      | Always_ff_item _ -> fail "always_ff blocks are not supported yet"
      | Always_comb_item _ -> fail "always_comb blocks are not supported yet"
      | Generate_for_item _ | Generate_if_item _ | Generate_block_item _ ->
          fail "generate blocks are not supported yet"
      | System_item _ -> fail "system tasks in a module body are not supported yet")
    items

(* A vector driven bit by bit is one concat of its bit lets, after every bit is checked to be
   driven. *)
let element_units (scope : scope) : pending list =
  List.filter_map
    (fun (signal : signal) ->
      match Hashtbl.find_opt scope.sc_elements signal.sig_rtl with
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
  { modules; packages; package_tables = Hashtbl.create 8 }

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
    | Ir.Binop (operator, left, right) -> Ir.Binop (operator, substitute left, substitute right)
    | Ir.Mux (condition, when_true, when_false) ->
        Ir.Mux (substitute condition, substitute when_true, substitute when_false)
    | Ir.Concat (high, low) -> Ir.Concat (substitute high, substitute low)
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
          | Ir.Lit _ | Ir.Ref _ | Ir.Unop _ | Ir.Binop _ | Ir.Mux _ | Ir.Concat _ ->
              Some
                (Ir.Let { def with Ir.let_comments = keep def.Ir.let_comments; let_value = value }))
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
      if m.mparams <> [] then fail "module parameters are not supported yet";
      if List.mem m.mname reserved_words then fail "%s is a Spade keyword and cannot be a module name" m.mname;
      let scope =
        {
          sc_ctx = ctx;
          sc_constants = constant_table ctx (local_params m.mitems);
          sc_signals = Hashtbl.create 16;
          sc_order = ref [];
          sc_spade_names = Hashtbl.create 16;
          sc_elements = Hashtbl.create 4;
          sc_whole = Hashtbl.create 16;
        }
      in
      List.iter (declare_port scope) m.mports;
      declare_items scope m.mitems;
      mark_elements scope m.mitems;
      (* The element drivers must be recorded before the vectors they complete are checked. *)
      let drivers = drive_items scope m.mitems in
      let pendings = drivers @ element_units scope in
      let is_driven spade = List.exists (fun pending -> List.mem spade pending.pending_produces) pendings in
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
      let body = schedule (List.map (fun (arg : Ir.arg) -> arg.Ir.arg_name) inputs) pendings in
      let body = inline_aliases (List.map (fun (arg : Ir.arg) -> arg.Ir.arg_name) outputs) body in
      {
        Ir.mod_name = m.mname;
        mod_comments = source_comments m.mcomments;
        mod_inputs = inputs;
        mod_outputs = outputs;
        mod_body = body;
      })
