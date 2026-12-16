(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Ast

exception Error of Lexer.error

type state = {
  tokens : Lexer.token array;
  mutable position : int;
}

let fresh_id =
  let counter = ref 0 in
  fun () ->
    incr counter;
    !counter

let keywords =
  [ "module"; "endmodule"; "package"; "endpackage"; "begin"; "end"; "if"; "else"; "case";
    "endcase"; "default"; "for"; "always_ff"; "always_comb"; "assign"; "wire"; "logic"; "reg";
    "bit"; "int"; "integer"; "genvar"; "localparam"; "parameter"; "typedef"; "enum"; "input";
    "output"; "inout"; "posedge"; "negedge"; "generate"; "endgenerate"; "initial"; "always" ]

let logic_type = { base = Logic; dsigned = false; packed = [] }

let token_at st offset =
  let index = min (st.position + offset) (Array.length st.tokens - 1) in
  st.tokens.(index)

let peek_text st offset = (token_at st offset).Lexer.text
let current st = token_at st 0
let advance st = if st.position < Array.length st.tokens - 1 then st.position <- st.position + 1

let describe (token : Lexer.token) =
  if token.Lexer.text = "" then "end of file" else "'" ^ token.Lexer.text ^ "'"

let fail st message =
  let token = current st in
  raise
    (Error
       {
         Lexer.error_line = token.Lexer.line;
         error_column = token.Lexer.column;
         error_message = Printf.sprintf "%s, found %s" message (describe token);
       })

let accept st text =
  if peek_text st 0 = text then begin
    advance st;
    true
  end
  else false

let expect st text = if not (accept st text) then fail st (Printf.sprintf "expected '%s'" text)

let is_identifier_text text =
  String.length text > 0
  && (match text.[0] with 'a' .. 'z' | 'A' .. 'Z' | '_' | '$' -> true | _ -> false)

let is_keyword text = List.mem text keywords

let is_number_text text =
  String.length text > 0
  && match text.[0] with '0' .. '9' -> true | '\'' -> String.length text > 1 | _ -> false

let ident st =
  let token = current st in
  if is_identifier_text token.Lexer.text && not (is_keyword token.Lexer.text) then begin
    advance st;
    token.Lexer.text
  end
  else fail st "expected an identifier"

type attribute = Crossing of cdc_crossing | Shared_sync_reset

let parse_attribute st =
  if peek_text st 0 <> "(" || peek_text st 1 <> "*" then None
  else begin
    expect st "(";
    expect st "*";
    let name = ident st in
    let result = match name with
      | "veryl_shared_sync_reset" -> Shared_sync_reset
      | "veryl_cdc" ->
          expect st "=";
          let value = peek_text st 0 in
          if String.length value < 2 || value.[0] <> '"' then
            fail st "veryl_cdc requires a string: source_clock -> destination_clock : signals";
          let specification = String.sub value 1 (String.length value - 2) in
          let intent =
            try
              let inner = { tokens = Lexer.tokenize specification; position = 0 } in
              let from_clock = ident inner in
              expect inner "-";
              expect inner ">";
              let to_clock = ident inner in
              expect inner ":";
              let rec signals acc =
                let signal = ident inner in
                if List.mem signal acc then fail inner "duplicate CDC signal";
                let next = signal :: acc in
                if accept inner "," then signals next else List.rev next in
              let signals = signals [] in
              if peek_text inner 0 <> "" then fail inner "unexpected CDC metadata";
              { from_clock; to_clock; signals }
            with Lexer.Error _ | Error _ ->
              fail st "invalid veryl_cdc syntax; expected source_clock -> destination_clock : unique signals" in
          advance st;
          Crossing intent
      | _ -> fail st ("unsupported source attribute " ^ name) in
    expect st "*";
    expect st ")";
    Some result
  end

let binary_precedence = function
  | "||" -> 1
  | "&&" -> 2
  | "|" -> 3
  | "^" | "^~" | "~^" -> 4
  | "&" -> 5
  | "==" | "!=" | "===" | "!==" -> 6
  | "<" | "<=" | ">" | ">=" -> 7
  | "<<" | ">>" | "<<<" | ">>>" -> 8
  | "+" | "-" -> 9
  | "*" | "/" | "%" -> 10
  | "**" -> 11
  | _ -> 0

(* A declaration starts with a type and a name, so "TYPE name" is a named-type declaration. The
   caller checks for an instance first, since "module inst (" also looks like two identifiers. *)
let is_named_type_ahead st =
  let first = peek_text st 0 in
  is_identifier_text first
  && (not (is_keyword first))
  &&
  match peek_text st 1 with
  | "::" -> is_identifier_text (peek_text st 2) && is_identifier_text (peek_text st 3)
  | second -> is_identifier_text second && not (is_keyword second)

let rec parse_expr st = parse_conditional st

and parse_conditional st =
  let condition = parse_binary st 1 in
  if accept st "?" then begin
    let when_true = parse_conditional st in
    expect st ":";
    let when_false = parse_conditional st in
    Conditional (condition, when_true, when_false)
  end
  else condition

and parse_binary st minimum =
  let rec climb left =
    let operator = peek_text st 0 in
    let precedence = binary_precedence operator in
    if precedence > 0 && precedence >= minimum then begin
      advance st;
      let right = parse_binary st (precedence + 1) in
      climb (Binary (operator, left, right))
    end
    else left
  in
  climb (parse_unary st)

and parse_unary st =
  match peek_text st 0 with
  | ("+" | "-" | "!" | "~" | "&" | "|" | "^" | "~&" | "~|" | "~^" | "^~") as operator ->
      advance st;
      Unary (operator, parse_unary st)
  | _ -> parse_postfix st (parse_primary st)

and parse_primary st =
  let token = current st in
  let text = token.Lexer.text in
  if is_number_text text then begin
    advance st;
    Number text
  end
  else if String.length text > 0 && text.[0] = '"' then begin
    advance st;
    String_lit text
  end
  else if text = "(" then begin
    advance st;
    let inner = parse_expr st in
    expect st ")";
    inner
  end
  else if text = "{" then begin
    advance st;
    parse_concat st
  end
  else if is_identifier_text text && not (is_keyword text) then begin
    advance st;
    if text.[0] = '$' && peek_text st 0 = "(" then Call (text, parse_arguments st)
    else if peek_text st 0 = "::" then begin
      advance st;
      let member = ident st in
      Name (text ^ "::" ^ member)
    end
    else Name text
  end
  else fail st "expected an expression"

and parse_concat st =
  let first = parse_expr st in
  if accept st "{" then begin
    let items = parse_expr_list st in
    expect st "}";
    expect st "}";
    Replicate (first, items)
  end
  else begin
    let items = if accept st "," then first :: parse_expr_list st else [ first ] in
    expect st "}";
    Concat items
  end

and parse_expr_list st =
  let first = parse_expr st in
  if accept st "," then first :: parse_expr_list st else [ first ]

and parse_arguments st =
  expect st "(";
  if accept st ")" then []
  else begin
    let arguments = parse_expr_list st in
    expect st ")";
    arguments
  end

and parse_postfix st base =
  match peek_text st 0 with
  | "[" ->
      advance st;
      let first = parse_expr st in
      let selected =
        if accept st ":" then begin
          let lsb = parse_expr st in
          Part (base, first, lsb)
        end
        else if accept st "+:" then begin
          let width = parse_expr st in
          Indexed (base, first, true, width)
        end
        else if accept st "-:" then begin
          let width = parse_expr st in
          Indexed (base, first, false, width)
        end
        else Index (base, first)
      in
      expect st "]";
      parse_postfix st selected
  | "'" ->
      advance st;
      expect st "(";
      let operand = parse_expr st in
      expect st ")";
      let kind =
        match base with
        | Name "signed" -> Cast_signed
        | Name "unsigned" -> Cast_unsigned
        | Number _ | String_lit _ | Name _ | Index _ | Part _ | Indexed _ | Unary _ | Binary _
        | Conditional _ | Concat _ | Replicate _ | Cast _ | Call _ ->
            Cast_size base
      in
      parse_postfix st (Cast (kind, operand))
  | _ -> base

and parse_lvalue st = parse_postfix st (parse_primary st)

and parse_qualified_name st =
  let first = ident st in
  if accept st "::" then begin
    let second = ident st in
    first ^ "::" ^ second
  end
  else first

and parse_dims st =
  if accept st "[" then begin
    let first = parse_expr st in
    let dim =
      if accept st ":" then begin
        let lsb = parse_expr st in
        Range (first, lsb)
      end
      else Count first
    in
    expect st "]";
    dim :: parse_dims st
  end
  else []

and parse_type_opt st : data_type option =
  match peek_text st 0 with
  | "enum" -> Some (parse_enum st)
  | "logic" | "reg" | "wire" | "bit" | "int" | "integer" | "signed" | "unsigned" | "[" ->
      Some (parse_simple_type st)
  | _ -> if is_named_type_ahead st then Some (parse_simple_type st) else None

and parse_simple_type st : data_type =
  let base =
    match peek_text st 0 with
    | "logic" | "reg" | "wire" ->
        advance st;
        Logic
    | "bit" ->
        advance st;
        Bit
    | "int" | "integer" ->
        advance st;
        Integer
    | "signed" | "unsigned" | "[" -> Implicit
    | _ -> Named (parse_qualified_name st)
  in
  let signed = ref (base = Integer) in
  let rec signing () =
    match peek_text st 0 with
    | "signed" ->
        advance st;
        signed := true;
        signing ()
    | "unsigned" ->
        advance st;
        signed := false;
        signing ()
    | _ -> ()
  in
  signing ();
  let packed = parse_dims st in
  { base; dsigned = !signed; packed }

and parse_enum st : data_type =
  expect st "enum";
  let base =
    match peek_text st 0 with
    | "logic" | "reg" | "bit" | "int" | "integer" | "wire" | "signed" | "unsigned" ->
        parse_simple_type st
    | _ -> { base = Integer; dsigned = true; packed = [] }
  in
  expect st "{";
  let rec members () =
    let member_name = ident st in
    let member_value = if accept st "=" then Some (parse_expr st) else None in
    let member = { member_name; member_value } in
    if accept st "," then member :: members () else [ member ]
  in
  let items = members () in
  expect st "}";
  { base = Enum (base, items); dsigned = base.dsigned; packed = [] }

(* Entries are separated by commas. An entry without its own type or keyword takes the previous
   one, as SV does, so "parameter int A = 1, B = 2" gives B the type int. *)
and parse_params st : decl list =
  let rec entries ~local ~inherited ~first =
    let comments = (current st).Lexer.comments in
    let local =
      match peek_text st 0 with
      | "localparam" ->
          advance st;
          true
      | "parameter" ->
          advance st;
          false
      | _ -> local
    in
    let declared = parse_type_opt st in
    let dtype = match declared with Some _ -> declared | None -> inherited in
    let name = ident st in
    let init = if accept st "=" then Some (parse_expr st) else None in
    let decl =
      {
        id = fresh_id ();
        comments = (if first then comments else []);
        kind = (if local then Local_param else Param);
        dtype;
        name;
        unpacked = [];
        init;
      }
    in
    if accept st "," then decl :: entries ~local ~inherited:dtype ~first:false else [ decl ]
  in
  entries ~local:false ~inherited:None ~first:true

and parse_declarators st ~kind ~dtype ~comments : decl list =
  let rec loop first =
    let name = ident st in
    let unpacked = parse_dims st in
    let init = if accept st "=" then Some (parse_expr st) else None in
    let decl =
      {
        id = fresh_id ();
        comments = (if first then comments else []);
        kind;
        dtype;
        name;
        unpacked;
        init;
      }
    in
    if accept st "," then decl :: loop false else [ decl ]
  in
  let decls = loop true in
  expect st ";";
  decls

and parse_ports st : port list =
  expect st "(";
  if accept st ")" then []
  else begin
    let rec loop ~direction ~ptype =
      let comments = (current st).Lexer.comments in
      let shared_sync_reset = match parse_attribute st with
        | None -> false
        | Some Shared_sync_reset -> true
        | Some (Crossing _) -> fail st "veryl_cdc is only valid on an assignment" in
      let explicit_direction =
        match peek_text st 0 with
        | "input" ->
            advance st;
            Some Input
        | "output" ->
            advance st;
            Some Output
        | "inout" ->
            advance st;
            Some Inout
        | _ -> None
      in
      let direction = match explicit_direction with Some d -> d | None -> direction in
      let declared = parse_type_opt st in
      let ptype =
        match (declared, explicit_direction) with
        | Some t, _ -> Some t
        | None, Some _ -> None
        | None, None -> ptype
      in
      let pname = ident st in
      let default_value = if accept st "=" then Some (parse_expr st) else None in
      if default_value <> None && direction <> Input then fail st "only input ports may have default values";
      let port =
        {
          port_id = fresh_id ();
          port_comments = comments;
          direction;
          ptype = (match ptype with Some t -> t | None -> logic_type);
          pname;
          shared_sync_reset;
          default_value;
        }
      in
      if accept st "," then port :: loop ~direction ~ptype
      else begin
        expect st ")";
        [ port ]
      end
    in
    loop ~direction:Input ~ptype:None
  end

and parse_label_opt st = if accept st ":" then Some (ident st) else None

and parse_step st : expr * expr =
  let target = Name (ident st) in
  if accept st "++" then (target, Binary ("+", target, Number "1"))
  else if accept st "--" then (target, Binary ("-", target, Number "1"))
  else begin
    expect st "=";
    (target, parse_expr st)
  end

and parse_stmt st : stmt list =
  let comments = (current st).Lexer.comments in
  let attribute = parse_attribute st in
  let parsed = parse_statement st in
  let statement = match attribute, parsed with
    | None, _ -> parsed
    | Some (Crossing cdc), Assign assignment -> Assign { assignment with cdc = Some cdc }
    | Some (Crossing _), (If _ | Case _ | For _ | Block _ | System_stmt _ | Null_stmt | Comment_stmt _) ->
        fail st "veryl_cdc is only valid on an assignment"
    | Some Shared_sync_reset, _ -> fail st "veryl_shared_sync_reset is only valid on an input port" in
  if comments = [] then [ statement ] else [ Comment_stmt comments; statement ]

and parse_statement st : stmt =
  let text = peek_text st 0 in
  match text with
  | "begin" ->
      advance st;
      let label = parse_label_opt st in
      let rec body decls stmts =
        if accept st "end" then (List.rev decls, List.rev stmts)
        else if is_declaration_start st then
          body (List.rev_append (parse_local_declarations st) decls) stmts
        else body decls (List.rev_append (parse_stmt st) stmts)
      in
      let decls, stmts = body [] [] in
      ignore (parse_label_opt st);
      Block { label; decls; body = stmts }
  | "if" ->
      advance st;
      expect st "(";
      let condition = parse_expr st in
      expect st ")";
      let then_body = parse_stmt st in
      let else_body = if accept st "else" then parse_stmt st else [] in
      If (condition, then_body, else_body)
  | "case" ->
      advance st;
      expect st "(";
      let subject = parse_expr st in
      expect st ")";
      let rec items acc =
        if accept st "endcase" then List.rev acc
        else if accept st "default" then begin
          ignore (accept st ":");
          let body = parse_stmt st in
          items ((None, body) :: acc)
        end
        else begin
          let labels = parse_expr_list st in
          expect st ":";
          let body = parse_stmt st in
          items ((Some labels, body) :: acc)
        end
      in
      Case (subject, items [])
  | "for" ->
      advance st;
      expect st "(";
      ignore (accept st "int" || accept st "integer" || accept st "genvar");
      let var = ident st in
      expect st "=";
      let start = parse_expr st in
      expect st ";";
      let condition = parse_expr st in
      expect st ";";
      let step = parse_step st in
      expect st ")";
      let body = parse_stmt st in
      For { var; start; condition; step; body }
  | ";" ->
      advance st;
      Null_stmt
  | _ when String.length text > 0 && text.[0] = '$' ->
      advance st;
      let arguments = parse_arguments st in
      expect st ";";
      System_stmt (text, arguments)
  | _ ->
      let lhs = parse_lvalue st in
      let nonblocking =
        match peek_text st 0 with
        | "<=" ->
            advance st;
            true
        | "=" ->
            advance st;
            false
        | _ -> fail st "expected '=' or '<='"
      in
      let rhs = parse_expr st in
      expect st ";";
      Assign { lhs; rhs; nonblocking; cdc = None }

and is_declaration_start st =
  match peek_text st 0 with
  | "logic" | "reg" | "wire" | "bit" | "int" | "integer" | "signed" | "unsigned" | "enum" -> true
  | _ -> is_named_type_ahead st

and parse_local_declarations st : decl list =
  let comments = (current st).Lexer.comments in
  let kind = if peek_text st 0 = "wire" then Wire else Var in
  let dtype = parse_type_opt st in
  parse_declarators st ~kind ~dtype ~comments

and parse_items st ~until : item list =
  let rec loop acc =
    let text = peek_text st 0 in
    if List.mem text until then List.rev acc
    else if text = "" then fail st (Printf.sprintf "expected '%s'" (List.hd until))
    else loop (List.rev_append (parse_item st) acc)
  in
  loop []

and parse_branch st : branch =
  if peek_text st 0 = "begin" then begin
    advance st;
    let branch_label = parse_label_opt st in
    let branch_body = parse_items st ~until:[ "end" ] in
    expect st "end";
    ignore (parse_label_opt st);
    { branch_label; branch_body }
  end
  else { branch_label = None; branch_body = parse_item st }

and parse_item st : item list =
  let comments = (current st).Lexer.comments in
  let attribute = parse_attribute st in
  let parsed = parse_unattributed_item st in
  match attribute, parsed with
  | None, _ -> parsed
  | Some (Crossing cdc), [Assign_item assignment] ->
      [Assign_item { assignment with cdc = Some cdc; comments = comments @ assignment.comments }]
  | Some (Crossing _), ([] | _ :: _ :: _
      | [Decl_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _
        | Generate_for_item _ | Generate_if_item _ | Generate_block_item _ | System_item _]) ->
      fail st "veryl_cdc is only valid on an assignment"
  | Some Shared_sync_reset, _ -> fail st "veryl_shared_sync_reset is only valid on an input port"

and parse_unattributed_item st : item list =
  let token = current st in
  let comments = token.Lexer.comments in
  let text = token.Lexer.text in
  match text with
  | ";" ->
      advance st;
      []
  | "generate" | "endgenerate" ->
      advance st;
      []
  | "wire" | "logic" | "reg" | "bit" | "int" | "integer" | "signed" | "unsigned" | "enum" ->
      let kind = if text = "wire" then Wire else Var in
      let dtype = parse_type_opt st in
      List.map (fun decl -> Decl_item decl) (parse_declarators st ~kind ~dtype ~comments)
  | "localparam" | "parameter" ->
      let decls = parse_params st in
      expect st ";";
      List.map (fun decl -> Decl_item decl) decls
  | "genvar" ->
      advance st;
      let rec names first =
        let name = ident st in
        let decl =
          {
            id = fresh_id ();
            comments = (if first then comments else []);
            kind = Genvar;
            dtype = None;
            name;
            unpacked = [];
            init = None;
          }
        in
        if accept st "," then decl :: names false else [ decl ]
      in
      let decls = names true in
      expect st ";";
      List.map (fun decl -> Decl_item decl) decls
  | "typedef" ->
      advance st;
      let dtype =
        match parse_type_opt st with Some t -> t | None -> fail st "expected a type after 'typedef'"
      in
      let name = ident st in
      expect st ";";
      [
        Decl_item
          {
            id = fresh_id ();
            comments;
            kind = Typedef;
            dtype = Some dtype;
            name;
            unpacked = [];
            init = None;
          };
      ]
  | "assign" ->
      advance st;
      let lhs = parse_lvalue st in
      expect st "=";
      let rhs = parse_expr st in
      expect st ";";
      [ Assign_item { id = fresh_id (); comments; lhs; rhs; cdc = None } ]
  | "always_ff" ->
      advance st;
      expect st "@";
      expect st "(";
      expect st "posedge";
      let clock = ident st in
      expect st ")";
      let body = parse_stmt st in
      [ Always_ff_item { id = fresh_id (); comments; clock; body } ]
  | "always_comb" ->
      advance st;
      let body = parse_stmt st in
      [ Always_comb_item { id = fresh_id (); comments; body } ]
  | "for" ->
      advance st;
      expect st "(";
      ignore (accept st "genvar" || accept st "int" || accept st "integer");
      let genvar = ident st in
      expect st "=";
      let start = parse_expr st in
      expect st ";";
      let condition = parse_expr st in
      expect st ";";
      let step = parse_step st in
      expect st ")";
      let branch = parse_branch st in
      [
        Generate_for_item
          {
            id = fresh_id ();
            comments;
            label = branch.branch_label;
            genvar;
            start;
            condition;
            step;
            body = branch.branch_body;
          };
      ]
  | "if" ->
      advance st;
      expect st "(";
      let condition = parse_expr st in
      expect st ")";
      let then_branch = parse_branch st in
      let else_branch =
        if accept st "else" then begin
          if peek_text st 0 = "if" then
            Some { branch_label = None; branch_body = parse_item st }
          else Some (parse_branch st)
        end
        else None
      in
      [ Generate_if_item { id = fresh_id (); comments; condition; then_branch; else_branch } ]
  | "begin" ->
      let branch = parse_branch st in
      [
        Generate_block_item
          { id = fresh_id (); comments; label = branch.branch_label; body = branch.branch_body };
      ]
  | "initial" ->
      advance st;
      if peek_text st 0 <> "$fatal" then
        fail st "only initial $fatal with literal severity and message is supported";
      advance st;
      let arguments = parse_arguments st in
      expect st ";";
      [ System_item { id = fresh_id (); comments; task = Initial_fatal; arguments } ]
  | _ when String.length text > 0 && text.[0] = '$' ->
      advance st;
      let arguments = parse_arguments st in
      expect st ";";
      [ System_item { id = fresh_id (); comments; task = Elaboration_task text; arguments } ]
  | _ when is_identifier_text text && not (is_keyword text) ->
      if peek_text st 1 = "#" || (is_identifier_text (peek_text st 1) && peek_text st 2 = "(") then
        [ parse_instance st comments ]
      else if is_named_type_ahead st then begin
        let dtype = parse_type_opt st in
        List.map
          (fun decl -> Decl_item decl)
          (parse_declarators st ~kind:Var ~dtype ~comments)
      end
      else fail st "expected a declaration, an instance or an assignment"
  | _ -> fail st "expected a module item"

and parse_instance st comments : item =
  let module_name = ident st in
  let parameters =
    if accept st "#" then begin
      expect st "(";
      let rec entries acc =
        if accept st ")" then List.rev acc
        else begin
          expect st ".";
          let name = ident st in
          expect st "(";
          let value = parse_expr st in
          expect st ")";
          if (not (accept st ",")) && peek_text st 0 <> ")" then
            fail st "expected ',' or ')' in the parameter list";
          entries ((name, value) :: acc)
        end
      in
      entries []
    end
    else []
  in
  let instance_name = ident st in
  expect st "(";
  let rec connections acc =
    if accept st ")" then List.rev acc
    else begin
      expect st ".";
      let port = ident st in
      let value =
        if accept st "(" then begin
          if accept st ")" then None
          else begin
            let expression = parse_expr st in
            expect st ")";
            Some expression
          end
        end
        else Some (Name port)
      in
      if (not (accept st ",")) && peek_text st 0 <> ")" then
        fail st "expected ',' or ')' in the port list";
      connections ((port, value) :: acc)
    end
  in
  let connections = connections [] in
  expect st ";";
  Instance_item { id = fresh_id (); comments; module_name; instance_name; parameters; connections }

let parse_package st ~file : package_def =
  let comments = (current st).Lexer.comments in
  expect st "package";
  let pname_ = ident st in
  expect st ";";
  let pitems = parse_items st ~until:[ "endpackage" ] in
  expect st "endpackage";
  ignore (parse_label_opt st);
  { pid = fresh_id (); pcomments = comments; pname_; pitems; pfile = file }

let parse_module st ~file : module_def =
  let comments = (current st).Lexer.comments in
  expect st "module";
  let mname = ident st in
  let mparams =
    if accept st "#" then begin
      expect st "(";
      let params = if peek_text st 0 = ")" then [] else parse_params st in
      expect st ")";
      params
    end
    else []
  in
  let mports = if peek_text st 0 = "(" then parse_ports st else [] in
  expect st ";";
  let mitems = parse_items st ~until:[ "endmodule" ] in
  expect st "endmodule";
  ignore (parse_label_opt st);
  { mid = fresh_id (); mcomments = comments; mname; mparams; mports; mitems; mfile = file }

let parse_source ~file source : unit_def list =
  let st = { tokens = Lexer.tokenize source; position = 0 } in
  let rec units acc =
    match peek_text st 0 with
    | "" -> List.rev acc
    | "module" -> units (Module (parse_module st ~file) :: acc)
    | "package" -> units (Package (parse_package st ~file) :: acc)
    | _ -> fail st "expected 'module' or 'package'"
  in
  units []
