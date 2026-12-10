(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Prints the parsed SystemVerilog as Veryl 0.23 source. The structure is kept: parameters stay
   parameters and generate blocks stay generate blocks, so Veryl does the elaboration. The rewrites
   are the ones Veryl 0.23 needs, each checked with a probe (target/tmp/vprobe5a, vprobe5b):
   - identifiers that Veryl reserves get a _v suffix;
   - an enum member is written Enum::MEMBER, since Veryl does not import enum members;
   - a size cast N'(x) goes through a type alias, since "as" takes only named types;
   - "wire x = e" becomes "let x: T = e", and every "assign" stays an assign (Veryl emits always_comb);
   - a name that drives an always_ff clock, or a child's clock port, is typed "clock";
   - a case becomes an if chain, since Veryl's case is SystemVerilog's "case inside", which iverilog
     cannot read;
   - $error inside a generate branch becomes a comment, since Veryl rejects it there;
   - a size cast N'(x) is written (x as alias), which Veryl emits as the same SystemVerilog cast;
   - an instance of a module outside the sources (a PDK cell) is written $sv::name, which Veryl
     passes through unchanged;
   - the constants of a body come before its cast aliases, since Veryl needs a name declared first.
   Veryl does not check widths or signedness, so this module does not compute expression widths:
   every printed expression has the same meaning in SystemVerilog as the source. *)

open Ast

exception Error of string

let fail fmt = Printf.ksprintf (fun message -> raise (Error message)) fmt

(* Veryl 0.23 rejects these as identifiers. The SystemVerilog keywords are listed too, because the
   emitted SystemVerilog keeps the same names. *)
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
    "table"; "typedef" ]

let rename name = if List.mem name reserved_words then name ^ "_v" else name

let indentation level = String.make (4 * level) ' '

let comment_lines level comments =
  List.concat_map
    (fun comment -> List.map (fun line -> indentation level ^ line) (String.split_on_char '\n' comment))
    comments

type scope = {
  enum_members : (string, string) Hashtbl.t;  (** Member name to the Veryl name of its enum. *)
  clocks : (string, unit) Hashtbl.t;  (** Names of this module that are typed as clocks. *)
  casts : (string, string) Hashtbl.t;  (** Cast alias to the width text it stands for. *)
  defined : (string, unit) Hashtbl.t;  (** Every module of the sources; any other module is external. *)
}

type context =
  | Sequential  (** Inside always_ff: "=" in Veryl is a nonblocking assignment. *)
  | Combinational  (** Inside always_comb: "=" is a blocking assignment. *)

(* A qualified name such as pe_pkg::NUM_REGS keeps its package, and each part is renamed. *)
let qualified_name name =
  let length = String.length name in
  let rec separator index =
    if index + 1 >= length then None
    else if name.[index] = ':' && name.[index + 1] = ':' then Some index
    else separator (index + 1)
  in
  match separator 0 with
  | Some index ->
      rename (String.sub name 0 index) ^ "::" ^ rename (String.sub name (index + 2) (length - index - 2))
  | None -> rename name

let name_text scope name =
  match Hashtbl.find_opt scope.enum_members name with
  | Some enum when not (String.contains name ':') -> enum ^ "::" ^ rename name
  | Some _ | None -> qualified_name name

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

let rec expression scope (e : expr) : string =
  match e with
  | Number text | String_lit text -> text
  | Name name -> name_text scope name
  | Index (base, index) -> Printf.sprintf "%s[%s]" (expression scope base) (expression scope index)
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
      Printf.sprintf "((%s) as %s)" (expression scope operand) (cast_alias scope width)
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

and cast_alias scope width =
  let text = expression scope width in
  let alias = "cast_" ^ identifier_part text in
  (match Hashtbl.find_opt scope.casts alias with
  | Some previous when previous <> text -> fail "cast aliases for %s and %s collide" previous text
  | Some _ | None -> Hashtbl.replace scope.casts alias text);
  alias

let cast_lines scope =
  let entries = Hashtbl.fold (fun alias text entries -> (alias, text) :: entries) scope.casts [] in
  List.map
    (fun (alias, text) -> indentation 1 ^ "type " ^ alias ^ " = logic<" ^ text ^ ">;")
    (List.sort compare entries)

(* SystemVerilog "[msb:lsb]" has msb - lsb + 1 bits. The common [N-1:0] form prints as N. *)
let minus_one_operand (e : expr) =
  match e with
  | Binary ("-", top, Number "1") -> Some top
  | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
  | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
      None

let packed_width scope (dim : dim) =
  match dim with
  | Count _ -> fail "a packed dimension cannot be a count"
  | Range (msb, lsb) ->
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

let decl_type scope (decl : decl) =
  if Hashtbl.mem scope.clocks decl.name then "clock" else type_text scope decl.dtype

let unpacked_text scope (dims : dim list) =
  String.concat ""
    (List.map
       (fun (dim : dim) ->
         match dim with
         | Count count -> "[" ^ expression scope count ^ "]"
         | Range _ -> fail "an unpacked range is not supported")
       dims)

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

let rec stmt_lines scope context level (s : stmt) : string list =
  let pad = indentation level in
  match s with
  | Comment_stmt comments -> comment_lines level comments
  | Assign { lhs; rhs; nonblocking } ->
      (match (context, nonblocking) with
      | Sequential, true | Combinational, false -> ()
      | Sequential, false -> fail "a blocking assignment inside always_ff"
      | Combinational, true -> fail "a nonblocking assignment inside always_comb");
      [ pad ^ expression scope lhs ^ " = " ^ expression scope rhs ^ ";" ]
  | If (condition, then_body, else_body) ->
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
  let pad = indentation level in
  let comments = comment_lines level decl.comments in
  let name = rename decl.name in
  match decl.kind with
  | Genvar -> comments
  | Var ->
      comments
      @ [ pad ^ "var " ^ name ^ ": " ^ decl_type scope decl ^ unpacked_text scope decl.unpacked ^ ";" ]
  | Wire -> (
      match decl.init with
      | None -> comments @ [ pad ^ "var " ^ name ^ ": " ^ decl_type scope decl ^ ";" ]
      | Some init ->
          comments @ [ pad ^ "let " ^ name ^ ": " ^ decl_type scope decl ^ " = " ^ expression scope init ^ ";" ])
  | Param | Local_param -> (
      match decl.init with
      | None -> fail "parameter %s has no value" decl.name
      | Some init ->
          comments @ [ pad ^ "const " ^ name ^ ": " ^ value_type scope decl.dtype ^ " = " ^ expression scope init ^ ";" ])
  | Typedef -> comments @ typedef_lines scope level decl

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
  | Decl_item decl -> decl_lines scope level decl
  | Assign_item { comments; lhs; rhs; _ } ->
      comment_lines level comments @ [ pad ^ "assign " ^ expression scope lhs ^ " = " ^ expression scope rhs ^ ";" ]
  | Always_ff_item { comments; clock; body; _ } ->
      List.concat
        [
          comment_lines level comments;
          [ pad ^ "always_ff (" ^ name_text scope clock ^ ") {" ];
          stmts scope Sequential (level + 1) body;
          [ pad ^ "}" ];
        ]
  | Always_comb_item { comments; body; _ } ->
      List.concat
        [
          comment_lines level comments;
          [ pad ^ "always_comb {" ];
          stmts scope Combinational (level + 1) body;
          [ pad ^ "}" ];
        ]
  | Instance_item { comments; module_name; instance_name; parameters; connections; _ } ->
      (* A module outside the sources is a black box, such as a PDK cell. $sv:: makes Veryl take it
         from SystemVerilog unchanged. *)
      let target = if Hashtbl.mem scope.defined module_name then module_name else "$sv::" ^ module_name in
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
        rename port ^ ": " ^ (match value with None -> "_" | Some value -> expression scope value)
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
      let label = label_text id None in
      List.concat
        [
          comment_lines level comments;
          List.concat
            (List.mapi
               (fun index (arm_condition, body) ->
                 let header =
                   match arm_condition with
                   | Some (arm_condition : expr) when index = 0 ->
                       pad ^ "if " ^ expression scope arm_condition ^ " :" ^ label ^ " {"
                   | Some (arm_condition : expr) -> pad ^ "} else if " ^ expression scope arm_condition ^ " {"
                   | None -> pad ^ "} else {"
                 in
                 header :: List.concat_map (item_lines scope (level + 1)) body)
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
  | System_item { comments; name; arguments; _ } ->
      if name <> "$error" then fail "system task %s in a module body is not supported" name;
      comment_lines level comments
      @ [
          pad ^ "// " ^ name ^ "("
          ^ String.concat ", " (List.map (expression scope) arguments)
          ^ ") is not emitted: Veryl has no error at generate time";
        ]

and generate_arms (condition : expr) (then_branch : branch) (else_branch : branch option) =
  let first = (Some condition, then_branch.branch_body) in
  match else_branch with
  | None -> [ first ]
  | Some branch -> (
      match branch.branch_body with
      | [ single ] -> (
          match single with
          | Generate_if_item { condition = nested; then_branch = nested_then; else_branch = nested_else; _ } ->
              first :: generate_arms nested nested_then nested_else
          | Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _
          | Generate_for_item _ | Generate_block_item _ | System_item _ ->
              [ first; (None, branch.branch_body) ])
      | [] | _ :: _ -> [ first; (None, branch.branch_body) ])

let register_enum scope (item : item) =
  match item with
  | Decl_item decl when decl.kind = Typedef -> (
      match decl.dtype with
      | None -> ()
      | Some data -> (
          match data.base with
          | Enum (_, members) ->
              List.iter
                (fun member -> Hashtbl.replace scope.enum_members member.member_name (rename decl.name))
                members
          | Logic | Bit | Integer | Named _ | Implicit -> ()))
  | Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _
  | Generate_for_item _ | Generate_if_item _ | Generate_block_item _ | System_item _ ->
      ()

let new_scope defined clocks =
  { enum_members = Hashtbl.create 8; clocks; casts = Hashtbl.create 8; defined }

let port_lines scope (port : port) =
  let direction = match port.direction with Input -> "input" | Output -> "output" | Inout -> "inout" in
  let type_name =
    if Hashtbl.mem scope.clocks port.pname then "clock" else data_type_text scope port.ptype
  in
  comment_lines 1 port.port_comments
  @ [ indentation 1 ^ rename port.pname ^ ": " ^ direction ^ " " ^ type_name ^ "," ]

(* Veryl refers to a name only after its declaration. The constants of a body therefore come first,
   then the cast aliases, which may use them, then the rest. A constant must not use a size cast,
   since it would then come before its alias; no RTL constant does. *)
let body_lines scope (items : item list) : string list =
  let is_constant (item : item) =
    match item with
    | Decl_item { kind = Param | Local_param; _ } -> true
    | Decl_item { kind = Wire | Var | Genvar | Typedef; _ }
    | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
    | Generate_if_item _ | Generate_block_item _ | System_item _ ->
        false
  in
  let constants, others = List.partition is_constant items in
  let constant_lines = List.concat_map (item_lines scope 1) constants in
  let other_lines = List.concat_map (item_lines scope 1) others in
  let aliases = cast_lines scope in
  constant_lines @ aliases @ other_lines

let module_lines defined clocks (m : module_def) : string list =
  let scope = new_scope defined clocks in
  List.iter (register_enum scope) m.mitems;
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
  let body = body_lines scope m.mitems in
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

let package_lines (p : package_def) : string list =
  let scope = new_scope (Hashtbl.create 1) (Hashtbl.create 1) in
  List.iter (register_enum scope) p.pitems;
  let body = body_lines scope p.pitems in
  List.concat [ comment_lines 0 p.pcomments; [ "package " ^ p.pname_ ^ " {" ]; body; [ "}" ] ]

(* For every module, the names that are clocks: those that drive an always_ff clock, and those
   that connect to a child's clock port. Iterated to a fixed point, because a child may get its
   clock from a grandchild. *)
let infer_clocks (modules : module_def list) : (string, (string, unit) Hashtbl.t) Hashtbl.t =
  let table = Hashtbl.create 32 in
  List.iter (fun (m : module_def) -> Hashtbl.replace table m.mname (Hashtbl.create 4)) modules;
  let rec visit add items =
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
        | Generate_for_item { body; _ } | Generate_block_item { body; _ } -> visit add body
        | Generate_if_item { then_branch; else_branch; _ } ->
            visit add then_branch.branch_body;
            Option.iter (fun (branch : branch) -> visit add branch.branch_body) else_branch
        | Decl_item _ | Assign_item _ | Always_comb_item _ | System_item _ -> ())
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
        visit add m.mitems)
      modules
  done;
  table

let unit_lines defined clocks (definition : unit_def) =
  match definition with
  | Module m -> (
      try module_lines defined (Hashtbl.find clocks m.mname) m
      with Error message -> fail "module %s: %s" m.mname message)
  | Package p -> (
      try package_lines p with Error message -> fail "package %s: %s" p.pname_ message)

let unit_name (definition : unit_def) = match definition with Module m -> m.mname | Package p -> p.pname_

(* One Veryl file per module or package, named after it, so that each file declares one module, as
   Verilator's DECLFILENAME expects. *)
let unit_text clocks (definition : unit_def) : string =
  let defined = Hashtbl.create 32 in
  Hashtbl.iter (fun name _ -> Hashtbl.replace defined name ()) clocks;
  String.concat "\n" (unit_lines defined clocks definition) ^ "\n"
