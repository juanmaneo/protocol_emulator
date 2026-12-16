(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Prints the parsed SystemVerilog as Veryl 0.23 source. The structure is kept: parameters stay
   parameters and generate blocks stay generate blocks, so Veryl does the elaboration. The rewrites
   are the ones Veryl 0.23 needs, each checked with a probe (target/tmp/vprobe5a, vprobe5b):
   - identifiers that Veryl reserves get a _v suffix;
   - an enum member is written Enum::MEMBER (pkg::Enum::MEMBER in a package), since Veryl does not
     import enum members;
   - a size cast N'(x) goes through a type alias, since "as" takes only named types, and the alias is
     signed when x is, since a size cast keeps the sign of its operand;
   - continuous four-state drivers use tri logic so Veryl emits native SystemVerilog assign;
     ports and instance-connected variables keep their types through whole-value net bridges;
   - a name that drives an always_ff clock, or a child's clock port, is typed "clock";
   - a case becomes an if chain, since Veryl's case is SystemVerilog's "case inside", which iverilog
     cannot read;
   - $error becomes an embed of SystemVerilog, since Veryl 0.23 has no such task;
   - a size cast N'(x) is written (x as alias), which Veryl emits as the same SystemVerilog cast;
   - an instance of a module outside the sources (a PDK cell) is written $sv::name, which Veryl
     passes through unchanged, so a port of it that Veryl reserves is refused, since it cannot be named;
   - a cast alias is declared just before the first item of the body that uses it, and the items keep
     their order, since Veryl needs a name declared before it is used.
   Veryl does not check widths or signedness, so this module does not compute widths. It computes the
   sign of a size cast's operand, to pick the alias; every other printed expression has the same
   meaning in SystemVerilog as the source. *)

open Ast

exception Error of string

let fail fmt = Printf.ksprintf (fun message -> raise (Error message)) fmt

(* Veryl 0.23 rejects these as identifiers: its own keywords and built-in type names, and the
   SystemVerilog keywords, which the emitted SystemVerilog keeps as names. *)
let reserved_words =
  [ "alias"; "always_comb"; "always_ff"; "assign"; "bind"; "bit"; "break"; "case"; "clock"; "const";
    "default"; "else"; "enum"; "final"; "for"; "function"; "if"; "import"; "in"; "initial"; "inout";
    "input"; "inside"; "inst"; "interface"; "let"; "logic"; "lsb"; "modport"; "module"; "msb";
    "output"; "package"; "param"; "repeat"; "reset"; "return"; "signed"; "step"; "string"; "struct";
    "tri"; "type"; "union"; "var"; "local"; "localparam"; "negedge"; "posedge"; "parameter";
    "priority"; "ref"; "unique"; "unsigned"; "while"; "wire"; "reg"; "genvar"; "generate";
    "endgenerate"; "begin"; "end"; "endmodule"; "endpackage"; "endcase"; "endfunction"; "int";
    "integer"; "byte"; "shortint"; "longint"; "real"; "time"; "void"; "task"; "static"; "automatic";
    "packed"; "new"; "this"; "super"; "class"; "program"; "property"; "sequence"; "specify";
    "table"; "typedef"; "as"; "embed"; "f32"; "f64"; "i8"; "i16"; "i32"; "i64"; "if_reset";
    "outside"; "proto"; "pub"; "rev"; "switch"; "u8"; "u16"; "u32"; "u64"; "unsafe";
    "clock_negedge"; "clock_posedge"; "export"; "gen"; "include"; "reset_async_high";
    "reset_async_low"; "reset_sync_high"; "reset_sync_low"; "unique0"; "with";
    (* The other IEEE 1800 keywords. Veryl 0.23 rejects them too, and the SystemVerilog keeps them as names. *)
    "accept_on"; "always"; "always_latch"; "and"; "assert"; "assume"; "before"; "bins"; "binsof";
    "buf"; "bufif0"; "bufif1"; "casex"; "casez"; "cell"; "chandle"; "checker"; "cmos"; "config";
    "constraint"; "context"; "continue"; "cover"; "covergroup"; "coverpoint"; "cross"; "deassign";
    "defparam"; "design"; "disable"; "dist"; "do"; "edge"; "endchecker"; "endclass"; "endclocking";
    "endconfig"; "endgroup"; "endinterface"; "endprimitive"; "endprogram"; "endproperty";
    "endsequence"; "endspecify"; "endtable"; "endtask"; "event"; "eventually"; "expect"; "extends";
    "extern"; "first_match"; "force"; "foreach"; "forever"; "fork"; "forkjoin"; "global"; "highz0";
    "highz1"; "iff"; "ifnone"; "ignore_bins"; "illegal_bins"; "implements"; "implies"; "incdir";
    "instance"; "interconnect"; "intersect"; "join"; "join_any"; "join_none"; "large"; "liblist";
    "library"; "macromodule"; "matches"; "medium"; "nand"; "nettype"; "nexttime"; "nmos"; "nor";
    "noshowcancelled"; "not"; "notif0"; "notif1"; "null"; "or"; "pmos"; "primitive"; "protected";
    "pull0"; "pull1"; "pulldown"; "pullup"; "pulsestyle_ondetect"; "pulsestyle_onevent"; "pure";
    "rand"; "randc"; "randcase"; "randsequence"; "rcmos"; "realtime"; "reject_on"; "release";
    "restrict"; "rnmos"; "rpmos"; "rtran"; "rtranif0"; "rtranif1"; "s_always"; "s_eventually";
    "s_nexttime"; "s_until"; "s_until_with"; "scalared"; "shortreal"; "showcancelled"; "small";
    "soft"; "solve"; "specparam"; "strong"; "strong0"; "strong1"; "supply0"; "supply1";
    "sync_accept_on"; "sync_reject_on"; "tagged"; "throughout"; "timeprecision"; "timeunit"; "tran";
    "tranif0"; "tranif1"; "tri0"; "tri1"; "triand"; "trior"; "trireg"; "until"; "until_with";
    "untyped"; "use"; "uwire"; "vectored"; "virtual"; "wait"; "wait_order"; "wand"; "weak";
    "weak0"; "weak1"; "wildcard"; "within"; "wor"; "xnor"; "xor" ]

let rename name = if List.mem name reserved_words then name ^ "_v" else name

let indentation level = String.make (4 * level) ' '

let comment_lines level comments =
  List.concat_map
    (fun comment -> List.map (fun line -> indentation level ^ line) (String.split_on_char '\n' comment))
    comments

(* What a name denotes: [signed] is its SystemVerilog sign, [dims] the number of unpacked dimensions
   of an array, and [enum_of] the Veryl name of the enum that an enum member belongs to. *)
type symbol =
  | Known of {
      signed : bool;
      dims : int;
      enum_of : string option;
    }
  | Unknown  (** Declared two ways, or with a type that is not resolved. *)

(** A size cast alias: the width it stands for, and whether the operand it casts is signed. *)
type alias = {
  alias_width : string;
  alias_signed : bool;
}

(** The units of all the sources. *)
type project = {
  modules : (string, module_def) Hashtbl.t;  (** Authored port directions; any other module is external. *)
  module_clocks : (string, (string, unit) Hashtbl.t) Hashtbl.t;  (** Per module, the names that are clocks. *)
  module_domains : (string, (string, string) Hashtbl.t) Hashtbl.t;

  packages : (string, (string, symbol) Hashtbl.t) Hashtbl.t;  (** Per package, its names. *)
}

type scope = {
  project : project;
  symbols : (string, symbol) Hashtbl.t;  (** The names of the unit being printed. *)
  clocks : (string, unit) Hashtbl.t;  (** Names of this module that are typed as clocks. *)
  domains : (string, string) Hashtbl.t;  (** Proven independent domains; empty for single-clock units. *)
  casts : (string, alias) Hashtbl.t;  (** Cast alias to the width and sign it stands for. *)
  ranged_arrays : (string, int) Hashtbl.t;  (** Arrays whose direction may only change for element access. *)
  continuous_drivers : (string, unit) Hashtbl.t;
  continuous_bridges : (string, string) Hashtbl.t;
  assignment_bridges : (int, string) Hashtbl.t;
  procedural_drivers : (string, unit) Hashtbl.t;
  connected_signals : (string, unit) Hashtbl.t;
  signal_types : (string, data_type option * dim list) Hashtbl.t;
  shared_resets : (string, unit) Hashtbl.t;
  cdc_bridges : (string * string, string) Hashtbl.t;
  active_domain : string option;
  replacements : (string * string) list;
}

type context =
  | Sequential  (** Inside always_ff: "=" in Veryl is a nonblocking assignment. *)
  | Combinational  (** Inside always_comb: "=" is a blocking assignment. *)

(* "pkg::name" as its two parts, or None for a plain name. *)
let split_qualified name =
  let length = String.length name in
  let rec separator index =
    if index + 1 >= length then None
    else if name.[index] = ':' && name.[index + 1] = ':' then Some index
    else separator (index + 1)
  in
  match separator 0 with
  | Some index -> Some (String.sub name 0 index, String.sub name (index + 2) (length - index - 2))
  | None -> None

(* A qualified name such as pe_pkg::NUM_REGS keeps its package, and each part is renamed. *)
let qualified_name name =
  match split_qualified name with
  | Some (package, member) -> rename package ^ "::" ^ rename member
  | None -> rename name

(* The symbol a name denotes, if it is known. A qualified name is looked up in its package. *)
let find scope name : symbol option =
  match split_qualified name with
  | None -> Hashtbl.find_opt scope.symbols name
  | Some (package, member) -> (
      match Hashtbl.find_opt scope.project.packages package with
      | Some symbols -> Hashtbl.find_opt symbols member
      | None -> None)

(* As [find], but a qualified name must resolve: a package outside the sources, or a member that its
   package does not declare, is an error. *)
let resolve scope name : symbol option =
  match split_qualified name with
  | Some (package, _) when not (Hashtbl.mem scope.project.packages package) ->
      fail "package %s is not in the sources, so its names cannot be resolved" package
  | Some (package, member) when not (Hashtbl.mem (Hashtbl.find scope.project.packages package) member) ->
      fail "package %s does not declare %s" package member
  | Some _ | None -> find scope name

(* Veryl does not import enum members, so a member is written with its enum: Enum::MEMBER, or
   pkg::Enum::MEMBER when the member is in a package. *)
let cdc_bridge scope source domain =
  match Hashtbl.find_opt scope.cdc_bridges (source, domain) with
  | Some name -> name
  | None ->
      let rec fresh candidate =
        if Hashtbl.mem scope.symbols candidate then fresh (candidate ^ "_") else candidate in
      let name = fresh ("cdc_" ^ rename source ^ "_" ^ domain) in
      Hashtbl.add scope.symbols name (Hashtbl.find scope.symbols source);
      Hashtbl.add scope.cdc_bridges (source, domain) name;
      name

let name_text scope name =
  match List.assoc_opt name scope.replacements, scope.active_domain with
  | Some replacement, _ -> replacement
  | None, Some domain when Hashtbl.mem scope.shared_resets name -> cdc_bridge scope name domain
  | None, (None | Some _) ->
  match resolve scope name with
  | Some (Known { enum_of = Some enum; _ }) -> (
      match split_qualified name with
      | None -> enum ^ "::" ^ rename name
      | Some (package, member) -> rename package ^ "::" ^ enum ^ "::" ^ rename member)
  | Some (Known { enum_of = None; _ }) | Some Unknown | None -> qualified_name name

(* A number is signed when it is an unsized decimal, or when its base has the s of 32'sd0. *)
let number_signed text =
  match String.index_opt text '\'' with
  | None -> true
  | Some index -> index + 1 < String.length text && (text.[index + 1] = 's' || text.[index + 1] = 'S')

let rec data_signed scope (data : data_type) : bool option =
  match data.base with
  | Logic | Bit | Implicit | Integer -> Some data.dsigned
  | Named name -> (
      match find scope name with
      | Some (Known { signed; _ }) -> Some signed
      | Some Unknown | None -> None)
  | Enum (base, _) -> data_signed scope base

(* The sign of the elements that an expression selects, and the unpacked dimensions it still has. A
   bit or a part of a packed vector has no unpacked dimension, and is unsigned. *)
let rec element scope (e : expr) : bool * int =
  match e with
  | Name name -> (
      match find scope name with
      | Some (Known { signed; dims; _ }) -> (signed, dims)
      | Some Unknown | None -> fail "cannot tell whether %s is signed" name)
  | Index (base, _) ->
      let signed, dims = element scope base in
      if dims > 0 then (signed, dims - 1) else (false, 0)
  | Number _ | String_lit _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _ | Concat _
  | Replicate _ | Cast _ | Call _ ->
      (false, 0)

(* SystemVerilog's sign of an expression: an arithmetic or bitwise operator is signed when all its
   operands are, a shift takes the sign of its left operand, and comparisons, logical operators,
   reductions, concatenations and selects are unsigned. A size cast keeps the sign of its operand. *)
let rec signed_expr scope (e : expr) : bool =
  match e with
  | Number text -> number_signed text
  | String_lit _ | Part _ | Indexed _ | Concat _ | Replicate _ -> false
  | Name _ | Index _ -> fst (element scope e)
  | Unary (("+" | "-" | "~"), operand) -> signed_expr scope operand
  | Unary (("!" | "&" | "|" | "^" | "~&" | "~|" | "~^" | "^~"), _) -> false
  | Unary (operator, _) -> fail "unsupported unary operator %s" operator
  | Binary (("+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "~^" | "^~"), left, right) ->
      signed_expr scope left && signed_expr scope right
  | Binary (("<<" | ">>" | "<<<" | ">>>"), left, _) -> signed_expr scope left
  | Binary (("<" | "<=" | ">" | ">=" | "==" | "!=" | "&&" | "||"), _, _) -> false
  | Binary (operator, _, _) -> fail "unsupported binary operator %s" operator
  | Conditional (_, when_true, when_false) -> signed_expr scope when_true && signed_expr scope when_false
  | Cast (Cast_size _, operand) -> signed_expr scope operand
  | Cast (Cast_signed, _) -> true
  | Cast (Cast_unsigned, _) -> false
  | Call ("$clog2", _) -> true
  | Call (name, _) -> fail "cannot tell whether %s is signed" name

(* A cast alias is named after its width text, so that the same width reuses one alias. *)
let identifier_part text =
  let buffer = Buffer.create (String.length text) in
  String.iter
    (fun character ->
      match character with
      | 'a' .. 'z' | 'A' .. 'Z' | '0' .. '9' -> Buffer.add_char buffer character
      | _ ->
          let length = Buffer.length buffer in
          if length > 0 && Buffer.nth buffer (length - 1) <> '_' then Buffer.add_char buffer '_')
    text;
  let result = Buffer.contents buffer in
  let length = String.length result in
  if length > 0 && result.[length - 1] = '_' then String.sub result 0 (length - 1) else result

let unary_operator = function
  | ("+" | "-" | "!" | "~" | "&" | "|" | "^" | "~&" | "~|" | "~^" | "^~") as operator -> operator
  | operator -> fail "unsupported unary operator %s" operator

let binary_operator = function
  | "<" -> "<:"
  | ">" -> ">:"
  | ("===" | "!==" | "**") as operator -> fail "unsupported binary operator %s" operator
  | operator -> operator

let plain_name (e : expr) =
  match e with
  | Name name -> Some name
  | Number _ | String_lit _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _
  | Concat _ | Replicate _ | Cast _ | Call _ ->
      None

let rec expression ?(select_depth = 0) scope (e : expr) : string =
  match e with
  | Number text | String_lit text -> text
  | Name name ->
      (match Hashtbl.find_opt scope.ranged_arrays name with
      | Some dims when select_depth < dims ->
          fail "ranged array %s must be fully indexed; whole-array ordering is not supported" name
      | Some _ | None -> ());
      name_text scope name
  | Index (base, index) ->
      Printf.sprintf "%s[%s]" (expression ~select_depth:(select_depth + 1) scope base) (expression scope index)
  | Part (base, msb, lsb) ->
      Printf.sprintf "%s[%s:%s]" (expression scope base) (expression scope msb) (expression scope lsb)
  | Indexed (base, start, ascending, width) ->
      Printf.sprintf "%s[%s %s %s]" (expression scope base) (expression scope start)
        (if ascending then "+:" else "-:")
        (expression scope width)
  | Unary (operator, operand) -> unary_operator operator ^ expression scope operand
  | Binary (operator, left, right) ->
      Printf.sprintf "(%s %s %s)" (expression scope left) (binary_operator operator)
        (expression scope right)
  | Conditional (condition, when_true, when_false) ->
      Printf.sprintf "(if %s ? %s : %s)" (expression scope condition) (expression scope when_true)
        (expression scope when_false)
  | Concat items -> concatenation scope items
  | Replicate (count, items) ->
      Printf.sprintf "{%s repeat %s}" (replicated scope items) (expression scope count)
  | Cast (Cast_size width, operand) ->
      let value = expression scope operand in
      let alias = cast_alias scope (signed_expr scope operand) width in
      Printf.sprintf "((%s) as %s)" value alias
  | Cast (Cast_signed, operand) -> Printf.sprintf "$signed(%s)" (expression scope operand)
  | Cast (Cast_unsigned, operand) -> Printf.sprintf "$unsigned(%s)" (expression scope operand)
  | Call (name, arguments) ->
      Printf.sprintf "%s(%s)" name (String.concat ", " (List.map (expression scope) arguments))

and concatenation scope items =
  "{" ^ String.concat ", " (List.map (expression scope) items) ^ "}"

(* {x repeat n} for one item; a list of items is one concatenation, as in SystemVerilog. *)
and replicated scope items =
  match items with
  | [ single ] -> expression scope single
  | several -> concatenation scope several

(* A size cast keeps the sign of its operand in SystemVerilog, and a comparison, a shift, a division
   or a modulo of the cast depends on it, so a signed operand needs a signed alias. The alias is named
   after its width text and its sign, so that one width and sign share one alias. *)
and cast_alias scope signed width =
  let text = expression scope width in
  let alias = (if signed then "cast_signed_" else "cast_") ^ identifier_part text in
  let entry = { alias_width = text; alias_signed = signed } in
  (match Hashtbl.find_opt scope.casts alias with
  | Some previous when previous <> entry ->
      fail "cast aliases for %s and %s collide" previous.alias_width text
  | Some _ | None -> Hashtbl.replace scope.casts alias entry);
  alias

(* The cast aliases that are not yet in [declared], in name order; they are marked declared. *)
let new_cast_lines scope declared =
  let fresh =
    Hashtbl.fold
      (fun alias entry fresh -> if Hashtbl.mem declared alias then fresh else (alias, entry) :: fresh)
      scope.casts []
  in
  List.map
    (fun (alias, entry) ->
      Hashtbl.replace declared alias ();
      let sign = if entry.alias_signed then "signed " else "" in
      indentation 1 ^ "type " ^ alias ^ " = " ^ sign ^ "logic<" ^ entry.alias_width ^ ">;")
    (List.sort (fun (first, _) (second, _) -> compare first second) fresh)

(* SystemVerilog "[msb:lsb]" has msb - lsb + 1 bits. The common [N-1:0] form prints as N. *)
let minus_one_operand (e : expr) =
  match e with
  | Binary ("-", top, Number "1") -> Some top
  | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
  | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
      None

let decimal (e : expr) =
  match e with
  | Number text -> int_of_string_opt text
  | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _
  | Concat _ | Replicate _ | Cast _ | Call _ ->
      None

(* [0:N-1] and [1:7] count upward. Veryl writes a width as msb - lsb + 1, which is the same bit
   count only for a descending range, so an ascending range is refused. *)
let ascending (msb : expr) (lsb : expr) =
  match (decimal msb, decimal lsb) with
  | Some high, Some low -> high < low
  | Some 0, None -> true
  | Some _, None | None, _ -> false

let packed_width scope (dim : dim) =
  match dim with
  | Count _ -> fail "a packed dimension cannot be a count"
  | Range (msb, lsb) ->
      if ascending msb lsb then
        fail "an ascending packed range [%s:%s] is not supported; declare it descending"
          (expression scope msb) (expression scope lsb);
      if lsb <> Number "0" then "(" ^ expression scope msb ^ " - " ^ expression scope lsb ^ " + 1)"
      else (
        match minus_one_operand msb with
        | Some top -> expression scope top
        | None -> "(" ^ expression scope msb ^ " + 1)")

let data_type_text scope (data : data_type) =
  match data.base with
  | Integer ->
      if data.packed <> [] then fail "a packed integer type is not supported";
      if data.dsigned then "i32" else "u32"
  | Named name -> qualified_name name
  | Enum _ -> fail "an inline enum type is not supported; declare it with typedef"
  | Logic | Implicit | Bit ->
      let keyword = match data.base with Bit -> "bit" | Logic | Implicit | Integer | Named _ | Enum _ -> "logic" in
      let dims = List.map (packed_width scope) data.packed in
      let body = if dims = [] then keyword else Printf.sprintf "%s<%s>" keyword (String.concat ", " dims) in
      if data.dsigned then "signed " ^ body else body

let type_text scope (dtype : data_type option) =
  match dtype with None -> "logic" | Some data -> data_type_text scope data

(* Parameters with no type keep SystemVerilog's default of a 32-bit signed integer. *)
let value_type scope (dtype : data_type option) =
  match dtype with
  | None -> "i32"
  | Some data when data.base = Integer && data.packed = [] -> if data.dsigned then "i32" else "u32"
  | Some data -> data_type_text scope data

(* A continuous expression must remain a net driver, including constant expressions and
   disjoint slices. Never change a procedural destination, clock or two-state type. *)
let continuous_net scope name dtype =
  Hashtbl.mem scope.continuous_drivers name
  && not (Hashtbl.mem scope.procedural_drivers name)
  && not (Hashtbl.mem scope.clocks name)
  && match dtype with
     | None | Some { base = Logic | Implicit; _ } -> true
     | Some { base = Bit | Integer | Named _ | Enum _; _ } -> false

let continuous_type scope name dtype =
  (if continuous_net scope name dtype && not (Hashtbl.mem scope.continuous_bridges name)
   then "tri " else "") ^ type_text scope dtype

(* Veryl emits invalid tri variable ports, and Icarus coerces input-var ports connected to
   tri nets into inout. Keep these boundaries as variables, fed by one whole-value copy.
   All expression evaluation and partial drivers stay on the internal four-state net. *)
let register_bridge scope name dtype =
  if continuous_net scope name dtype && not (Hashtbl.mem scope.continuous_bridges name) then begin
    let rec fresh suffix =
      let candidate = "continuous_" ^ name ^ suffix in
      if Hashtbl.mem scope.symbols candidate then fresh (suffix ^ "_") else candidate
    in
    let bridge = fresh "" in
    Hashtbl.add scope.symbols bridge (Hashtbl.find scope.symbols name);
    Hashtbl.add scope.continuous_bridges name bridge
  end

let continuous_destination scope lhs =
  let rec redirect = function
    | Name name as original -> (
        match Hashtbl.find_opt scope.continuous_bridges name with
        | Some bridge -> Name bridge
        | None -> original)
    | Index (base, index) -> Index (redirect base, index)
    | Part (base, high, low) -> Part (redirect base, high, low)
    | Indexed (base, start, ascending, width) -> Indexed (redirect base, start, ascending, width)
    | Concat items -> Concat (List.map redirect items)
    | (Number _ | String_lit _ | Unary _ | Binary _ | Conditional _ | Replicate _ | Cast _ | Call _) as other -> other
  in
  (* Check ranged-array use against the authored name before redirecting it. *)
  ignore (expression scope lhs);
  expression scope (redirect lhs)

let domain_prefix scope name =
  match Hashtbl.find_opt scope.domains name with
  | None -> ""
  | Some domain -> "'" ^ domain ^ " "

let decl_type scope (decl : decl) =
  domain_prefix scope decl.name
  ^ (if Hashtbl.mem scope.clocks decl.name then "clock"
     else continuous_type scope decl.name decl.dtype)

let unpacked_text scope (dims : dim list) =
  match dims with
  | [] -> ""
  | _ :: _ ->
      "["
      ^ String.concat ", "
          (List.map
             (fun (dim : dim) ->
               match dim with
               | Count count -> expression scope count
               | Range (high, low) ->
                   if low = Number "0" then packed_width scope dim
                   else if high = Number "0" then
                     (match minus_one_operand low with
                     | Some count -> expression scope count
                     | None -> "(" ^ expression scope low ^ " + 1)")
                   else fail "only zero-based unpacked ranges are supported")
             dims)
      ^ "]"

let loop_bound var (condition : expr) =
  let bound =
    match condition with
    | Binary (("<" | "<=") as operator, left, last) when plain_name left = Some var ->
        Some (last, operator = "<=")
    | Binary _ | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _
    | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
        None
  in
  match bound with
  | Some result -> result
  | None -> fail "loop over %s must test it with < or <=" var

let check_step var (target, value) =
  if target <> Name var || value <> Binary ("+", Name var, Number "1") then
    fail "loop over %s must step by one with ++" var

let label_text id label = match label with Some name -> rename name | None -> Printf.sprintf "gen_%d" id

(* Veryl writes its case as SystemVerilog "case inside", which iverilog cannot read. A case with
   constant labels is a chain of comparisons, so it is written as an if chain, with the default last;
   the default runs only when no label matches, so moving it last does not change the behaviour. *)
let case_chain (subject : expr) (items : (expr list option * stmt list) list) : stmt list =
  let test values =
    match values with
    | [] -> fail "a case item has no label"
    | first :: rest ->
        List.fold_left
          (fun acc value -> Binary ("||", acc, Binary ("==", subject, value)))
          (Binary ("==", subject, first))
          rest
  in
  let default_body = match List.filter (fun (labels, _) -> labels = None) items with [] -> [] | (_, body) :: _ -> body in
  let arms = List.filter_map (fun (labels, body) -> Option.map (fun values -> (values, body)) labels) items in
  List.fold_right (fun (values, body) rest -> [ If (test values, body, rest) ]) arms default_body

let has_substring text piece =
  let length = String.length piece in
  let rec from index =
    index + length <= String.length text && (String.sub text index length = piece || from (index + 1))
  in
  from 0

(* The arguments of a $error, as SystemVerilog text. Veryl 0.23 has no $error, so the call goes in an
   embed, which Veryl wraps in an ifndef SYNTHESIS guard. An expression is refused, since its
   operators would need SystemVerilog spelling inside the embed. *)
let error_call scope (arguments : expr list) : string =
  let argument (e : expr) =
    match e with
    | String_lit text ->
        if has_substring text "}}}" then fail "the text of $error contains }}}, which ends an embed";
        text
    | Number text -> text
    | Name name -> (
        match resolve scope name with
        | Some (Known { enum_of = Some _; _ }) -> fail "a $error argument cannot be an enum member: %s" name
        | Some (Known { enum_of = None; _ }) | Some Unknown | None -> qualified_name name)
    | Index _ | Part _ | Indexed _ | Unary _ | Binary _ | Conditional _ | Concat _ | Replicate _
    | Cast _ | Call _ ->
        fail "a $error argument must be a string, a number or a name"
  in
  match arguments with
  | [] -> "$error;"
  | several -> "$error(" ^ String.concat ", " (List.map argument several) ^ ");"

(* Keep time-zero guards procedural. Literal-only arguments cannot acquire different name or
   expression semantics when copied into inline SystemVerilog. *)
let initial_fatal_call (arguments : expr list) : string =
  let invalid () =
    fail "initial $fatal requires literal severity 0, 1 or 2 and one string literal message"
  in
  match arguments with
  | [ severity; message ] ->
      let severity_text = match severity with
        | Number ("0" | "1" | "2" as text) -> text
        | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
        | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> invalid ()
      in
      let message_text = match message with
        | String_lit text -> text
        | Number _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
        | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ -> invalid ()
      in
      if has_substring message_text "}}}" then fail "the text of $fatal contains }}}, which ends an embed";
      "initial $fatal(" ^ severity_text ^ ", " ^ message_text ^ ");"
  | [] | [ _ ] | _ :: _ :: _ :: _ -> invalid ()

let scope_for_names scope names =
  let domains = List.filter_map (Hashtbl.find_opt scope.domains) names |> List.sort_uniq String.compare in
  match domains with
  | [] -> scope
  | [domain] -> { scope with active_domain = Some domain }
  | _ -> fail "an expression combines distinct clock domains without explicit CDC intent"

let scope_for_target scope lhs = scope_for_names scope (Veryl_domains.references lhs)

let crossing_scope scope = function
  | None -> scope
  | Some intent ->
      let domain = Hashtbl.find scope.domains intent.to_clock in
      { scope with active_domain = Some domain;
        replacements = List.map (fun source -> source, cdc_bridge scope source domain) intent.signals }

let rec statement_targets = function
  | Assign { lhs; _ } -> Veryl_domains.references lhs
  | If (_, yes, no) -> List.concat_map statement_targets (yes @ no)
  | Case (_, arms) -> List.concat_map (fun (_, body) -> List.concat_map statement_targets body) arms
  | Block { body; _ } | For { body; _ } -> List.concat_map statement_targets body
  | System_stmt _ | Null_stmt | Comment_stmt _ -> []

let cdc_lines scope level source =
  Hashtbl.fold (fun (signal, domain) bridge entries ->
    if signal = source then (domain, bridge) :: entries else entries) scope.cdc_bridges []
  |> List.sort compare
  |> List.concat_map (fun (domain, bridge) ->
    let dtype, unpacked = Hashtbl.find scope.signal_types source in
    if unpacked <> [] then fail "CDC crossing of unpacked array %s is not supported" source;
    (* Veryl requires tri even on a let to emit a continuous identity net rather
       than an always_comb copy, which can race reset at a sampling edge. *)
    [ indentation level ^ "unsafe (cdc) {";
      indentation (level + 1) ^ "let " ^ bridge ^ ": '" ^ domain ^ " tri " ^ type_text scope dtype
        ^ " = " ^ rename source ^ ";";
      indentation level ^ "}" ])

let rec stmt_lines scope context level (s : stmt) : string list =
  let pad = indentation level in
  match s with
  | Comment_stmt comments -> comment_lines level comments
  | Assign { lhs; rhs; nonblocking; cdc } ->
      (match (context, nonblocking) with
      | Sequential, true | Combinational, false -> ()
      | Sequential, false -> fail "a blocking assignment inside always_ff"
      | Combinational, true -> fail "a nonblocking assignment inside always_comb");
      let local = scope_for_target scope lhs in
      [ pad ^ expression local lhs ^ " = " ^ expression (crossing_scope local cdc) rhs ^ ";" ]
  | If (condition, then_body, else_body) ->
      if scope.active_domain = None && List.exists (Hashtbl.mem scope.shared_resets)
          (Veryl_domains.references condition) then
        fail "shared reset predicate requires a unique process clock domain";
      let branches = if_branches (condition, then_body, else_body) in
      List.concat
        (List.mapi
           (fun index (branch_condition, body) ->
             let header =
               match branch_condition with
               | Some (condition : expr) when index = 0 -> pad ^ "if " ^ expression scope condition ^ " {"
               | Some (condition : expr) -> pad ^ "} else if " ^ expression scope condition ^ " {"
               | None -> pad ^ "} else {"
             in
             header :: stmts scope context (level + 1) body)
           branches)
      @ [ pad ^ "}" ]
  | Case (subject, items) -> stmts scope context level (case_chain subject items)
  | For { var; start; condition; step; body } ->
      let last, inclusive = loop_bound var condition in
      check_step var step;
      List.concat
        [
          [
            Printf.sprintf "%sfor %s in %s%s%s {" pad (rename var) (expression scope start)
              (if inclusive then "..=" else "..")
              (expression scope last);
          ];
          stmts scope context (level + 1) body;
          [ pad ^ "}" ];
        ]
  | Block { decls; body; _ } ->
      List.concat_map (decl_lines scope level) decls @ stmts scope context level body
  | System_stmt (name, arguments) ->
      [ pad ^ name ^ "(" ^ String.concat ", " (List.map (expression scope) arguments) ^ ");" ]
  | Null_stmt -> []

and stmts scope context level (body : stmt list) =
  List.concat_map (stmt_lines scope context level) body

(* An else-if chain is flattened into one list of branches, so it prints as "} else if". *)
and if_branches ((condition : expr), then_body, else_body) =
  (Some condition, then_body) :: else_branches else_body

and else_branches (body : stmt list) =
  match body with
  | [] -> []
  | [ single ] -> (
      match single with
      | If (condition, then_body, else_body) -> (Some condition, then_body) :: else_branches else_body
      | Assign _ | Block _ | Case _ | For _ | System_stmt _ | Null_stmt | Comment_stmt _ ->
          [ (None, body) ])
  | _ :: _ -> [ (None, body) ]

and decl_lines scope level (decl : decl) : string list =
  let scope = scope_for_target scope (Name decl.name) in
  let pad = indentation level in
  let comments = comment_lines level decl.comments in
  let name = rename decl.name in
  if Hashtbl.mem scope.ranged_arrays decl.name && decl.init <> None then
    fail "ranged array %s cannot have an initializer; whole-array ordering is not supported" decl.name;
  match decl.kind with
  | Genvar -> comments
  | Var -> (
      (* An initializer sets the value at time zero. Veryl 0.23 has no variable initializer, and a let
         would be a continuous net, so the declaration is refused. *)
      match decl.init with
      | Some _ ->
          fail "variable %s has an initializer, and Veryl 0.23 has no variable initializers" decl.name
      | None ->
          comments @ variable_lines scope level decl)
  | Wire -> (
      let wire_type = decl_type scope decl ^ unpacked_text scope decl.unpacked in
      match decl.init with
      | None -> comments @ variable_lines scope level decl
      | Some init -> (
          match Hashtbl.find_opt scope.continuous_bridges decl.name with
          | None -> comments @ [ pad ^ "let " ^ name ^ ": " ^ wire_type ^ " = " ^ expression scope init ^ ";" ]
          | Some bridge ->
              comments
              @ [ pad ^ "var " ^ name ^ ": " ^ wire_type ^ ";";
                  pad ^ "let " ^ bridge ^ ": " ^ domain_prefix scope decl.name ^ "tri " ^ type_text scope decl.dtype
                  ^ unpacked_text scope decl.unpacked ^ " = " ^ expression scope init ^ ";";
                  pad ^ "assign " ^ name ^ " = " ^ bridge ^ ";" ]))
  | Param | Local_param -> (
      match decl.init with
      | None -> fail "parameter %s has no value" decl.name
      | Some init ->
          comments @ [ pad ^ "const " ^ name ^ ": " ^ value_type scope decl.dtype ^ " = " ^ expression scope init ^ ";" ])
  | Typedef -> comments @ typedef_lines scope level decl

and variable_lines scope level (decl : decl) =
  let pad = indentation level in
  let declaration = pad ^ "var " ^ rename decl.name ^ ": " ^ decl_type scope decl
      ^ unpacked_text scope decl.unpacked ^ ";" in
  match Hashtbl.find_opt scope.continuous_bridges decl.name with
  | None -> [ declaration ]
  | Some bridge ->
      [ declaration;
        pad ^ "var " ^ bridge ^ ": " ^ domain_prefix scope decl.name ^ "tri " ^ type_text scope decl.dtype ^ unpacked_text scope decl.unpacked ^ ";";
        pad ^ "assign " ^ rename decl.name ^ " = " ^ bridge ^ ";" ]

and typedef_lines scope level (decl : decl) =
  let pad = indentation level in
  match decl.dtype with
  | None -> fail "typedef %s has no type" decl.name
  | Some data -> (
      match data.base with
      | Enum (base, members) ->
          List.concat
            [
              [ pad ^ "enum " ^ rename decl.name ^ ": " ^ data_type_text scope base ^ " {" ];
              List.map
                (fun member ->
                  let value =
                    match member.member_value with None -> "" | Some value -> " = " ^ expression scope value
                  in
                  pad ^ "    " ^ rename member.member_name ^ value ^ ",")
                members;
              [ pad ^ "}" ];
            ]
      | Logic | Bit | Integer | Named _ | Implicit ->
          [ pad ^ "type " ^ rename decl.name ^ " = " ^ data_type_text scope data ^ ";" ])

and item_lines scope level (item : item) : string list =
  let pad = indentation level in
  match item with
  | Decl_item decl -> decl_lines scope level decl @ cdc_lines scope level decl.name
  | Assign_item { id; comments; lhs; rhs; cdc } ->
      let local = scope_for_target scope lhs in
      let destination = continuous_destination local lhs in
      let source = expression (crossing_scope local cdc) rhs in
      let assignment = match lhs with
        | Name name when Hashtbl.mem local.procedural_drivers name
            && not (Hashtbl.mem local.clocks name) -> (
            match Hashtbl.find_opt local.signal_types name with
            | Some ((None | Some { base = Logic | Implicit; _ }) as dtype, []) ->
                (* Alternative generate branches can drive the same variable either
                   procedurally or continuously. Keep the net in this branch: a
                   module-wide bridge would add an active driver to the FF branch.
                   Its destination type also preserves fill sizing and signedness. *)
                let bridge = match Hashtbl.find_opt local.assignment_bridges id with
                  | Some existing -> existing
                  | None ->
                      let rec fresh suffix =
                        let candidate = Printf.sprintf "continuous_assign_%d%s"
                          (Hashtbl.length local.assignment_bridges) suffix in
                        if Hashtbl.mem local.symbols candidate then fresh (suffix ^ "_") else candidate
                      in
                      let bridge_name = fresh "" in
                      Hashtbl.add local.assignment_bridges id bridge_name;
                      Hashtbl.add local.symbols bridge_name (Hashtbl.find local.symbols name);
                      bridge_name
                in
                [ pad ^ "let " ^ bridge ^ ": " ^ domain_prefix local name ^ "tri "
                  ^ type_text local dtype ^ " = " ^ source ^ ";";
                  pad ^ "assign " ^ destination ^ " = " ^ bridge ^ ";" ]
            | Some (_, _ :: _) | Some (Some { base = Bit | Integer | Named _ | Enum _; _ }, []) | None ->
                [ pad ^ "assign " ^ destination ^ " = " ^ source ^ ";" ])
        | Name _ | Index _ | Part _ | Indexed _ | Concat _ | Number _ | String_lit _
        | Unary _ | Binary _ | Conditional _ | Replicate _ | Cast _ | Call _ ->
            [ pad ^ "assign " ^ destination ^ " = " ^ source ^ ";" ]
      in
      comment_lines level comments @ assignment
  | Always_ff_item { comments; clock; body; _ } ->
      let scope = { scope with active_domain = Hashtbl.find_opt scope.domains clock } in
      List.concat
        [
          comment_lines level comments;
          [ pad ^ "always_ff (" ^ name_text scope clock ^ ") {" ];
          stmts scope Sequential (level + 1) body;
          [ pad ^ "}" ];
        ]
  | Always_comb_item { comments; body; _ } ->
      let domains = List.concat_map statement_targets body
        |> List.filter_map (Hashtbl.find_opt scope.domains) |> List.sort_uniq String.compare in
      let scope = match domains with [domain] -> { scope with active_domain = Some domain } | [] | _ :: _ -> scope in
      List.concat
        [
          comment_lines level comments;
          [ pad ^ "always_comb {" ];
          stmts scope Combinational (level + 1) body;
          [ pad ^ "}" ];
        ]
  | Instance_item { comments; module_name; instance_name; parameters; connections; _ } ->
      (* A module outside the sources is a black box, such as a PDK cell. $sv:: makes Veryl take it
         from SystemVerilog unchanged, so its names must be ones Veryl can write: a reserved name would
         be renamed and the cell would not find its port. *)
      let black_box = not (Hashtbl.mem scope.project.modules module_name) in
      let target = if black_box then "$sv::" ^ module_name else module_name in
      if black_box then
        List.iter
          (fun name ->
            if rename name <> name then
              fail "instance %s of black box %s has a port or parameter %s, which Veryl 0.23 cannot name"
                instance_name module_name name)
          (List.map fst parameters @ List.map fst connections);
      let parameter_text =
        match parameters with
        | [] -> ""
        | several ->
            " #("
            ^ String.concat ", "
                (List.map (fun (name, value) -> rename name ^ ": " ^ expression scope value) several)
            ^ ")"
      in
      let connection_text (port, value) =
        let output =
          match Hashtbl.find_opt scope.project.modules module_name with
          | None -> false
          | Some child ->
              List.exists (fun (child_port : port) ->
                child_port.pname = port && child_port.direction = Output) child.mports
        in
        let local = match Hashtbl.find_opt scope.project.modules module_name with
          | None -> scope
          | Some _ ->
              let domains = Hashtbl.find scope.project.module_domains module_name in
              let target = Hashtbl.find_opt domains port in
              let names = List.concat_map (fun (formal, actual) ->
                if Hashtbl.find_opt domains formal = target then
                  Option.fold ~none:[] ~some:Veryl_domains.references actual else []) connections in
              { (scope_for_names scope names) with replacements = [] } in
        rename port ^ ": " ^ (match value with
          | None -> "_"
          | Some connection ->
              if output then continuous_destination local connection
              else match plain_name connection, local.active_domain with
              | Some name, Some _ when Hashtbl.mem scope.shared_resets name ->
                  (* This unsigned scalar identity keeps X/Z and prevents Icarus
                     collapsing a tri reset net into a child's variable input. *)
                  expression local (Cast (Cast_unsigned, connection))
              | _ -> expression local connection)
      in
      comment_lines level comments
      @ [
          pad ^ "inst " ^ rename instance_name ^ ": " ^ target ^ parameter_text ^ " ("
          ^ String.concat ", " (List.map connection_text connections)
          ^ ");";
        ]
  | Generate_for_item { comments; id; label; genvar; start; condition; step; body; _ } ->
      let last, inclusive = loop_bound genvar condition in
      check_step genvar step;
      List.concat
        [
          comment_lines level comments;
          [
            Printf.sprintf "%sfor %s in %s%s%s :%s {" pad (rename genvar) (expression scope start)
              (if inclusive then "..=" else "..")
              (expression scope last) (label_text id label);
          ];
          List.concat_map (item_lines scope (level + 1)) body;
          [ pad ^ "}" ];
        ]
  | Generate_if_item { comments; id; condition; then_branch; else_branch; _ } ->
      let arms = generate_arms condition then_branch else_branch in
      List.concat
        [
          comment_lines level comments;
          List.concat
            (List.mapi
               (fun index (arm_condition, branch) ->
                 let label =
                   if index = 0 then " :" ^ label_text id branch.branch_label
                   else match branch.branch_label with Some name -> " :" ^ rename name | None -> ""
                 in
                 let header =
                   match arm_condition with
                   | Some (arm_condition : expr) when index = 0 ->
                       pad ^ "if " ^ expression scope arm_condition ^ label ^ " {"
                   | Some (arm_condition : expr) ->
                       pad ^ "} else if " ^ expression scope arm_condition ^ label ^ " {"
                   | None -> pad ^ "} else" ^ label ^ " {"
                 in
                 header :: List.concat_map (item_lines scope (level + 1)) branch.branch_body)
               arms);
          [ pad ^ "}" ];
        ]
  | Generate_block_item { comments; id; label; body; _ } ->
      List.concat
        [
          comment_lines level comments;
          [ pad ^ "if 1 == 1 :" ^ label_text id label ^ " {" ];
          List.concat_map (item_lines scope (level + 1)) body;
          [ pad ^ "}" ];
        ]
  | System_item { comments; task; arguments; _ } ->
      let call = match task with
        | Initial_fatal -> initial_fatal_call arguments
        | Elaboration_task "$error" -> error_call scope arguments
        | Elaboration_task name -> fail "system task %s in a module body is not supported" name
      in
      comment_lines level comments
      @ [ pad ^ "embed (inline) sv{{{"; indentation (level + 1) ^ call; pad ^ "}}}" ]

and generate_arms (condition : expr) (then_branch : branch) (else_branch : branch option) =
  let first = (Some condition, then_branch) in
  match else_branch with
  | None -> [ first ]
  | Some branch -> (
      (* A named wrapper is an authored scope, even when it contains only another if. *)
      match (branch.branch_label, branch.branch_body) with
      | None, [ single ] -> (
          match single with
          | Generate_if_item { condition = nested; then_branch = nested_then; else_branch = nested_else; _ } ->
              first :: generate_arms nested nested_then nested_else
          | Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _
          | Generate_for_item _ | Generate_block_item _ | System_item _ ->
              [ first; (None, branch) ])
      | Some _, _ | None, ([] | _ :: _) -> [ first; (None, branch) ])

(* Loop variables and genvars are integers, which SystemVerilog makes signed. *)
let loop_symbol = Known { signed = true; dims = 0; enum_of = None }

(* A name declared twice with different symbols becomes Unknown. Scopes are not tracked, so the two
   declarations may be in different scopes of one unit. *)
let add_symbol table name (symbol : symbol) =
  match Hashtbl.find_opt table name with
  | None -> Hashtbl.replace table name symbol
  | Some previous -> if previous <> symbol then Hashtbl.replace table name Unknown

let symbol_of_type scope (dtype : data_type option) dims : symbol =
  match dtype with
  | None -> Known { signed = false; dims; enum_of = None }
  | Some data -> (
      match data_signed scope data with
      | Some signed -> Known { signed; dims; enum_of = None }
      | None -> Unknown)

(* A parameter with no type is printed as i32, so it is signed. *)
let decl_symbol scope (decl : decl) : symbol =
  let dims = List.length decl.unpacked in
  match (decl.kind, decl.dtype) with
  | Genvar, _ | (Param | Local_param), None -> Known { signed = true; dims = 0; enum_of = None }
  | (Param | Local_param | Wire | Var | Typedef), dtype -> symbol_of_type scope dtype dims

let collect_decl scope (decl : decl) =
  Hashtbl.replace scope.signal_types decl.name (decl.dtype, decl.unpacked);
  add_symbol scope.symbols decl.name (decl_symbol scope decl);
  if decl.kind = Wire && decl.init <> None then Hashtbl.replace scope.continuous_drivers decl.name ();
  if List.exists (function Range _ -> true | Count _ -> false) decl.unpacked then
    Hashtbl.replace scope.ranged_arrays decl.name (List.length decl.unpacked);
  match decl.dtype with
  | Some { base = Enum (base, members); _ } when decl.kind = Typedef ->
      let enum = rename decl.name in
      let symbol =
        match data_signed scope base with
        | Some signed -> Known { signed; dims = 0; enum_of = Some enum }
        | None -> Unknown
      in
      List.iter (fun (member : member) -> add_symbol scope.symbols member.member_name symbol) members
  | Some { base = Enum _ | Logic | Bit | Integer | Named _ | Implicit; _ } | None -> ()

let collect_port scope (port : port) =
  Hashtbl.replace scope.signal_types port.pname (Some port.ptype, []);
  if port.shared_sync_reset then Hashtbl.add scope.shared_resets port.pname ();
  add_symbol scope.symbols port.pname (symbol_of_type scope (Some port.ptype) 0)

let rec destination_names (e : expr) =
  match e with
  | Name name -> [ name ]
  | Index (base, _) | Part (base, _, _) | Indexed (base, _, _, _) -> destination_names base
  | Concat items -> List.concat_map destination_names items
  | Number _ | String_lit _ | Unary _ | Binary _ | Conditional _ | Replicate _ | Cast _ | Call _ -> []

let rec collect_stmt scope (s : stmt) =
  match s with
  | Assign { lhs; _ } ->
      List.iter (fun name -> Hashtbl.replace scope.procedural_drivers name ()) (destination_names lhs)
  | System_stmt _ | Null_stmt | Comment_stmt _ -> ()
  | If (_, then_body, else_body) -> List.iter (collect_stmt scope) (then_body @ else_body)
  | Case (_, items) -> List.iter (fun (_, body) -> List.iter (collect_stmt scope) body) items
  | For { var; body; _ } ->
      add_symbol scope.symbols var loop_symbol;
      List.iter (collect_stmt scope) body
  | Block { decls; body; _ } ->
      List.iter (collect_decl scope) decls;
      List.iter (collect_stmt scope) body

let rec collect_item scope (item : item) =
  match item with
  | Decl_item decl -> collect_decl scope decl
  | Assign_item { lhs; _ } ->
      List.iter (fun name -> Hashtbl.replace scope.continuous_drivers name ()) (destination_names lhs)
  | Instance_item { instance_name; connections; _ } ->
      add_symbol scope.symbols instance_name Unknown;
      List.iter
        (fun (_, connection) ->
          Option.iter
            (fun value -> List.iter (fun name -> Hashtbl.replace scope.connected_signals name ()) (destination_names value))
            connection)
        connections
  | System_item _ -> ()
  | Always_ff_item { body; _ } | Always_comb_item { body; _ } -> List.iter (collect_stmt scope) body
  | Generate_for_item { genvar; label; body; _ } ->
      Option.iter (fun name -> add_symbol scope.symbols name Unknown) label;
      add_symbol scope.symbols genvar loop_symbol;
      List.iter (collect_item scope) body
  | Generate_if_item { then_branch; else_branch; _ } ->
      let collect_branch branch =
        Option.iter (fun name -> add_symbol scope.symbols name Unknown) branch.branch_label;
        List.iter (collect_item scope) branch.branch_body in
      collect_branch then_branch;
      Option.iter collect_branch else_branch
  | Generate_block_item { label; body; _ } ->
      Option.iter (fun name -> add_symbol scope.symbols name Unknown) label;
      List.iter (collect_item scope) body

let rec register_item_bridges scope (item : item) =
  match item with
  | Decl_item decl ->
      if Hashtbl.mem scope.connected_signals decl.name then register_bridge scope decl.name decl.dtype
  | Generate_for_item { body; _ } | Generate_block_item { body; _ } ->
      List.iter (register_item_bridges scope) body
  | Generate_if_item { then_branch; else_branch; _ } ->
      List.iter (register_item_bridges scope) then_branch.branch_body;
      Option.iter (fun (branch : branch) -> List.iter (register_item_bridges scope) branch.branch_body) else_branch
  | Assign_item _ | Instance_item _ | System_item _ | Always_ff_item _ | Always_comb_item _ -> ()

(* Veryl 0.23 always emits variable ports: a tri modifier here would produce invalid
   "output var tri logic". Continuous port drivers use an internal net bridge instead. *)
let port_lines scope (port : port) =
  let direction = match port.direction with Input -> "input" | Output -> "output" | Inout -> "inout" in
  let type_name =
    if Hashtbl.mem scope.clocks port.pname then "clock" else data_type_text scope port.ptype
  in
  let default = match port.default_value with
    | None -> ""
    | Some value -> " = " ^ expression scope value in
  comment_lines 1 port.port_comments
  @ [ indentation 1 ^ rename port.pname ^ ": " ^ direction ^ " " ^ domain_prefix scope port.pname ^ type_name ^ default ^ "," ]

(* The items keep their order, since a constant may use a typedef of the body. Each cast alias is
   printed just before the first item that uses it, so Veryl and SystemVerilog see every name after its
   declaration. *)
let body_lines scope (items : item list) : string list =
  let declared = Hashtbl.create 8 in
  List.concat_map
    (fun item ->
      let lines = item_lines scope 1 item in
      new_cast_lines scope declared @ lines)
    items

let module_lines project (m : module_def) : string list =
  let scope =
    { project; symbols = Hashtbl.create 64; clocks = Hashtbl.find project.module_clocks m.mname;
      domains = Hashtbl.find project.module_domains m.mname;
      casts = Hashtbl.create 8; ranged_arrays = Hashtbl.create 8;
      continuous_drivers = Hashtbl.create 8; continuous_bridges = Hashtbl.create 8;
      assignment_bridges = Hashtbl.create 8;
      procedural_drivers = Hashtbl.create 8; connected_signals = Hashtbl.create 8;
      signal_types = Hashtbl.create 16; shared_resets = Hashtbl.create 4; cdc_bridges = Hashtbl.create 4;
      active_domain = None; replacements = [] }
  in
  List.iter (collect_decl scope) m.mparams;
  List.iter (collect_port scope) m.mports;
  List.iter (collect_item scope) m.mitems;
  List.iter (fun (port : port) -> register_bridge scope port.pname (Some port.ptype)) m.mports;
  List.iter (register_item_bridges scope) m.mitems;
  let parameter_lines =
    List.concat_map
      (fun (decl : decl) ->
        let value =
          match decl.init with
          | Some init -> expression scope init
          | None -> fail "parameter %s has no default value" decl.name
        in
        comment_lines 1 decl.comments
        @ [ indentation 1 ^ "param " ^ rename decl.name ^ ": " ^ value_type scope decl.dtype ^ " = " ^ value ^ "," ])
      m.mparams
  in
  let ports = List.concat_map (port_lines scope) m.mports in
  if Hashtbl.length scope.casts > 0 then
    fail "a size cast in a parameter or port is not supported; move it into the body";
  let port_bridges =
    List.concat_map (fun (port : port) ->
      match Hashtbl.find_opt scope.continuous_bridges port.pname with
      | None -> []
      | Some bridge ->
          [ indentation 1 ^ "var " ^ bridge ^ ": " ^ domain_prefix scope port.pname ^ "tri " ^ data_type_text scope port.ptype ^ ";";
            indentation 1 ^ "assign " ^ rename port.pname ^ " = " ^ bridge ^ ";" ]) m.mports
  in
  let first_pass = body_lines scope m.mitems in
  (* Retain discovered bridges, but rediscover cast aliases in source order: the
     discarded render must not hoist aliases before their localparam dependencies. *)
  let contents = if Hashtbl.length scope.cdc_bridges = 0 then first_pass else begin
    Hashtbl.clear scope.casts;
    body_lines scope m.mitems
  end in
  let port_cdc = List.concat_map (fun port -> cdc_lines scope 1 port.pname) m.mports in
  let body = port_bridges @ port_cdc @ contents in
  let header =
    match parameter_lines with
    | [] -> [ "module " ^ m.mname ^ " (" ]
    | several -> ("module " ^ m.mname ^ " #(") :: (several @ [ ") (" ])
  in
  List.concat
    [
      comment_lines 0 m.mcomments;
      header;
      ports;
      [ ") {" ];
      body;
      [ "}" ];
    ]

let package_lines project (p : package_def) : string list =
  let scope =
    { project; symbols = Hashtbl.find project.packages p.pname_; clocks = Hashtbl.create 1;
      domains = Hashtbl.create 1;
      casts = Hashtbl.create 8; ranged_arrays = Hashtbl.create 8;
      continuous_drivers = Hashtbl.create 8; continuous_bridges = Hashtbl.create 8;
      assignment_bridges = Hashtbl.create 8;
      procedural_drivers = Hashtbl.create 8; connected_signals = Hashtbl.create 8;
      signal_types = Hashtbl.create 1; shared_resets = Hashtbl.create 1; cdc_bridges = Hashtbl.create 1;
      active_domain = None; replacements = [] }
  in
  let body = body_lines scope p.pitems in
  List.concat [ comment_lines 0 p.pcomments; [ "package " ^ p.pname_ ^ " {" ]; body; [ "}" ] ]

(* For every module, the names that are clocks: those that drive an always_ff clock, and those
   that connect to a child's clock port. Iterated to a fixed point, because a child may get its
   clock from a grandchild. *)
let infer_clocks (modules : module_def list) : (string, (string, unit) Hashtbl.t) Hashtbl.t =
  let table = Hashtbl.create 32 in
  List.iter (fun (m : module_def) -> Hashtbl.replace table m.mname (Hashtbl.create 4)) modules;
  let rec visit known add items =
    List.iter
      (fun item ->
        match item with
        | Always_ff_item { clock; _ } -> add clock
        | Instance_item { module_name; connections; _ } -> (
            match Hashtbl.find_opt table module_name with
            | None -> ()
            | Some child_clocks ->
                List.iter
                  (fun (port, value) ->
                    match value with
                    | None -> ()
                    | Some value ->
                        if Hashtbl.mem child_clocks port then (
                          match plain_name value with
                          | Some net -> add net
                          | None -> fail "clock port %s of %s must be connected to a plain name" port module_name))
                  connections)
        | Generate_for_item { body; _ } | Generate_block_item { body; _ } -> visit known add body
        | Generate_if_item { then_branch; else_branch; _ } ->
            visit known add then_branch.branch_body;
            Option.iter (fun (branch : branch) -> visit known add branch.branch_body) else_branch
        | Assign_item { lhs; rhs; cdc; _ } -> (
            match (if Option.is_none cdc then plain_name lhs else None), plain_name rhs with
            | Some left, Some right ->
                if Hashtbl.mem known left then add right;
                if Hashtbl.mem known right then add left
            | Some _, None | None, Some _ | None, None -> ())
        | Decl_item decl -> (
            match decl.kind, Option.bind decl.init plain_name with
            | Wire, Some right ->
                if Hashtbl.mem known decl.name then add right;
                if Hashtbl.mem known right then add decl.name
            | Wire, None | (Var | Param | Local_param | Genvar | Typedef), _ -> ())
        | Always_comb_item _ | System_item _ -> ())
      items
  in
  let changed = ref true in
  while !changed do
    changed := false;
    List.iter
      (fun (m : module_def) ->
        let clocks = Hashtbl.find table m.mname in
        let add name =
          if not (Hashtbl.mem clocks name) then begin
            Hashtbl.replace clocks name ();
            changed := true
          end
        in
        visit clocks add m.mitems)
      modules
  done;
  table

let unit_name (definition : unit_def) = match definition with Module m -> m.mname | Package p -> p.pname_

(* Each unit is written to "<name>.veryl", so no two units may share a name. The clocks are inferred
   over all the modules, because a clock can pass through a module defined in another file. *)
let project (units : unit_def list) : project =
  let names = Hashtbl.create 32 in
  List.iter
    (fun definition ->
      let name = unit_name definition in
      if Hashtbl.mem names name then fail "%s is defined more than once" name;
      Hashtbl.replace names name ())
    units;
  let module_defs =
    List.filter_map
      (fun (definition : unit_def) -> match definition with Module m -> Some m | Package _ -> None)
      units
  in
  let modules = Hashtbl.create 32 in
  List.iter (fun (m : module_def) -> Hashtbl.replace modules m.mname m) module_defs;
  let packages = Hashtbl.create 8 in
  let module_clocks = infer_clocks module_defs in
  let module_domains =
    try Veryl_domains.infer ~rename ~unit_names:(List.map unit_name units) module_defs module_clocks
    with Veryl_domains.Error message -> fail "%s" message in
  let projected = { modules; module_clocks; module_domains; packages } in
  List.iter
    (fun (definition : unit_def) ->
      match definition with
      | Module _ -> ()
      | Package p ->
          let symbols = Hashtbl.create 16 in
          Hashtbl.replace packages p.pname_ symbols;
          let scope =
            { project = projected; symbols; clocks = Hashtbl.create 1; domains = Hashtbl.create 1;
              casts = Hashtbl.create 1;
              ranged_arrays = Hashtbl.create 1; continuous_drivers = Hashtbl.create 1;
              continuous_bridges = Hashtbl.create 1; assignment_bridges = Hashtbl.create 1;
              procedural_drivers = Hashtbl.create 1; connected_signals = Hashtbl.create 1;
              signal_types = Hashtbl.create 1; shared_resets = Hashtbl.create 1; cdc_bridges = Hashtbl.create 1;
              active_domain = None; replacements = [] }
          in
          List.iter (collect_item scope) p.pitems)
    units;
  projected

let unit_lines project (definition : unit_def) =
  match definition with
  | Module m -> (
      try module_lines project m with Error message -> fail "module %s: %s" m.mname message)
  | Package p -> (
      try package_lines project p with Error message -> fail "package %s: %s" p.pname_ message)

(* One Veryl file per module or package, named after it, so that each file declares one module, as
   Verilator's DECLFILENAME expects. *)
let unit_text project (definition : unit_def) : string =
  String.concat "\n" (unit_lines project definition) ^ "\n"
