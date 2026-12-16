(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Value/control flow constrains domain equality; it does not establish clock identity.
   Only direct continuous clock aliases can justify merging clock identities. *)
open Ast

exception Error of string

let fail fmt = Printf.ksprintf (fun message -> raise (Error message)) fmt

type graph = {
  parents : (string, string) Hashtbl.t;
  names : (string, unit) Hashtbl.t;
  aliases : (string, string) Hashtbl.t;
  resets : (string, unit) Hashtbl.t;
  crossing_sources : (string, unit) Hashtbl.t;
  mutable shadowed : string option;
}

let rec root parents name =
  let parent = Hashtbl.find parents name in
  if parent = name then name
  else begin
    let result = root parents parent in
    Hashtbl.replace parents name result;
    result
  end

let join parents names =
  match List.filter (Hashtbl.mem parents) names with
  | [] -> false
  | first :: rest ->
      List.fold_left (fun changed name ->
        let left = root parents first and right = root parents name in
        if left = right then changed
        else begin
          Hashtbl.replace parents (max left right) (min left right);
          true
        end) false rest

let rec references = function
  | Name name -> [name]
  | Number _ | String_lit _ -> []
  | Unary (_, value) | Cast (Cast_signed, value) | Cast (Cast_unsigned, value) -> references value
  | Binary (_, left, right) | Index (left, right) -> references left @ references right
  | Part (value, high, low) | Indexed (value, high, _, low)
  | Conditional (value, high, low) -> references value @ references high @ references low
  | Concat values | Call (_, values) -> List.concat_map references values
  | Replicate (count, values) -> references count @ List.concat_map references values
  | Cast (Cast_size size, value) -> references size @ references value

let plain_name = function
  | Name name -> Some name
  | Number _ | String_lit _ | Unary _ | Binary _ | Index _ | Part _ | Indexed _
  | Conditional _ | Concat _ | Call _ | Replicate _ | Cast _ -> None

let add_name graph name =
  if Hashtbl.mem graph.names name then graph.shadowed <- Some name;
  Hashtbl.replace graph.names name ()

let add_signal graph name =
  add_name graph name;
  Hashtbl.replace graph.parents name name

let collect_decl graph (decl : decl) =
  (match decl.kind with
  | Var | Wire -> add_signal graph decl.name
  | Param | Local_param | Genvar | Typedef -> add_name graph decl.name);
  match decl.dtype with
  | Some { base = Enum (_, members); _ } ->
      List.iter (fun member -> add_name graph member.member_name) members
  | Some { base = Logic | Bit | Integer | Named _ | Implicit; _ } | None -> ()

let rec collect_stmt graph = function
  | Block { label; decls; body } ->
      Option.iter (add_name graph) label;
      List.iter (collect_decl graph) decls;
      List.iter (collect_stmt graph) body
  | If (_, yes, no) -> List.iter (collect_stmt graph) (yes @ no)
  | Case (_, arms) -> List.iter (fun (_, body) -> List.iter (collect_stmt graph) body) arms
  | For { var; body; _ } -> add_name graph var; List.iter (collect_stmt graph) body
  | Assign _ | System_stmt _ | Null_stmt | Comment_stmt _ -> ()

let rec collect_item graph = function
  | Decl_item decl -> collect_decl graph decl
  | Always_ff_item { body; _ } | Always_comb_item { body; _ } -> List.iter (collect_stmt graph) body
  | Instance_item { instance_name; _ } -> add_name graph instance_name
  | Generate_for_item { label; genvar; body; _ } ->
      Option.iter (add_name graph) label;
      add_name graph genvar;
      List.iter (collect_item graph) body
  | Generate_block_item { label; body; _ } ->
      Option.iter (add_name graph) label;
      List.iter (collect_item graph) body
  | Generate_if_item { then_branch; else_branch; _ } ->
      let branch value =
        Option.iter (add_name graph) value.branch_label;
        List.iter (collect_item graph) value.branch_body in
      branch then_branch;
      Option.iter branch else_branch
  | Assign_item _ | System_item _ -> ()

let rec iter_items visit items =
  List.iter (fun item ->
    visit item;
    match item with
    | Generate_for_item { body; _ } | Generate_block_item { body; _ } -> iter_items visit body
    | Generate_if_item { then_branch; else_branch; _ } ->
        iter_items visit then_branch.branch_body;
        Option.iter (fun branch -> iter_items visit branch.branch_body) else_branch
    | Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _
    | Instance_item _ | System_item _ -> ()) items

let scalar_input (port : port) =
  port.direction = Input && not port.ptype.dsigned && port.ptype.packed = []
  && match port.ptype.base with
     | Logic | Bit | Implicit -> true
     | Integer | Named _ | Enum _ -> false

(* A shared reset contract applies only to scalar input predicates and forwarding to
   another proven reset input. It must not turn a general shared data bus into a waiver. *)
let validate_shared_resets (modules : module_def list) =
  let definitions = Hashtbl.create 16 and checked = Hashtbl.create 16 in
  List.iter (fun definition -> Hashtbl.add definitions definition.mname definition) modules;
  let rec validate stack definition name =
    let key = definition.mname, name in
    if List.mem key stack then fail "module %s: recursive shared-reset forwarding is unsupported" definition.mname;
    if not (Hashtbl.mem checked key) then begin
      let port = List.find_opt (fun port -> port.pname = name) definition.mports in
      if not (Option.fold ~none:false ~some:scalar_input port) then
        fail "module %s: shared synchronous reset %s must be an unsigned scalar input" definition.mname name;
      let used = ref false in
      let invalid () = fail "module %s: shared synchronous reset %s is used as data, not a reset predicate"
        definition.mname name in
      let rec expression predicate value =
        match value with
        | Name signal when signal = name -> if predicate then used := true else invalid ()
        | Name _ | Number _ | String_lit _ -> ()
        | Unary ("!", inner) -> expression predicate inner
        | Binary (("&&" | "||"), left, right) -> expression true left; expression true right
        | Conditional (condition, yes, no) -> expression true condition; expression false yes; expression false no
        | Unary (_, inner) | Cast (Cast_signed, inner) | Cast (Cast_unsigned, inner) -> expression false inner
        | Binary (_, left, right) | Index (left, right) -> expression false left; expression false right
        | Part (base, high, low) | Indexed (base, high, _, low) ->
            List.iter (expression false) [base; high; low]
        | Concat values | Call (_, values) -> List.iter (expression false) values
        | Replicate (count, values) -> List.iter (expression false) (count :: values)
        | Cast (Cast_size size, inner) -> expression false size; expression false inner in
      let assignment lhs rhs =
        if List.mem name (references lhs) then invalid ();
        expression false rhs in
      let rec statement = function
        | Assign { lhs; rhs; _ } -> assignment lhs rhs
        | If (condition, yes, no) -> expression true condition; List.iter statement (yes @ no)
        | Case (condition, arms) ->
            expression false condition;
            List.iter (fun (labels, body) ->
              Option.iter (List.iter (expression false)) labels; List.iter statement body) arms
        | For { start; condition; step = (left, right); body; _ } ->
            List.iter (expression false) [start; condition; left; right]; List.iter statement body
        | Block { decls; body; _ } ->
            List.iter (fun decl -> Option.iter (expression false) decl.init) decls; List.iter statement body
        | System_stmt (_, values) -> List.iter (expression false) values
        | Null_stmt | Comment_stmt _ -> () in
      iter_items (function
        | Assign_item { lhs; rhs; _ } -> assignment lhs rhs
        | Decl_item decl -> Option.iter (expression false) decl.init
        | Always_ff_item { clock; body; _ } -> if clock = name then invalid (); List.iter statement body
        | Always_comb_item { body; _ } -> List.iter statement body
        | Instance_item { module_name; connections; parameters; _ } ->
            List.iter (fun (_, value) -> expression false value) parameters;
            List.iter (fun (formal, actual) -> Option.iter (fun value ->
              if List.mem name (references value) then begin
                if plain_name value <> Some name then invalid ();
                match Hashtbl.find_opt definitions module_name with
                | None -> fail "module %s: cannot validate shared reset through external module %s"
                    definition.mname module_name
                | Some child -> validate (key :: stack) child formal; used := true
              end) actual) connections
        | Generate_for_item { start; condition; step = (left, right); _ } ->
            List.iter (expression false) [start; condition; left; right]
        | Generate_if_item { condition; _ } -> expression false condition
        | Generate_block_item _ -> ()
        | System_item { arguments; _ } -> List.iter (expression false) arguments) definition.mitems;
      if not !used then fail "module %s: shared synchronous reset %s has no reset predicate use" definition.mname name;
      Hashtbl.add checked key ()
    end in
  List.iter (fun definition -> List.iter (fun port ->
    if port.shared_sync_reset then validate [] definition port.pname) definition.mports) modules

let infer ~rename ~unit_names (modules : module_def list) clocks =
  validate_shared_resets modules;
  let graphs = Hashtbl.create 32 in
  List.iter (fun (definition : module_def) ->
    let graph = { parents = Hashtbl.create 32; names = Hashtbl.create 32;
                  aliases = Hashtbl.create 4; resets = Hashtbl.create 4;
                  crossing_sources = Hashtbl.create 16; shadowed = None } in
    List.iter (collect_decl graph) definition.mparams;
    List.iter (fun port ->
      add_signal graph port.pname;
      Hashtbl.add graph.crossing_sources port.pname ();
      if port.shared_sync_reset then Hashtbl.add graph.resets port.pname ()) definition.mports;
    List.iter (collect_item graph) definition.mitems;
    iter_items (function
      | Decl_item decl -> (match decl.kind with
          | Var | Wire -> Hashtbl.replace graph.crossing_sources decl.name ()
          | Param | Local_param | Genvar | Typedef -> ())
      | Assign_item _ | Always_ff_item _ | Always_comb_item _ | Instance_item _
      | Generate_for_item _ | Generate_if_item _ | Generate_block_item _ | System_item _ -> ()) definition.mitems;
    let module_clocks = Hashtbl.find clocks definition.mname in
    Hashtbl.iter (fun name () ->
      if not (Hashtbl.mem graph.parents name) then
        fail "module %s: clock %s is not a declared signal" definition.mname name;
      Hashtbl.add graph.aliases name name) module_clocks;
    let alias left right =
      Option.iter (fun name -> ignore (join graph.aliases [left; name])) (plain_name right) in
    let rec clock_aliases items =
      List.iter (function
        | Assign_item { lhs; rhs; cdc; _ } ->
                    if Option.is_none cdc then Option.iter (fun name -> alias name rhs) (plain_name lhs)
        | Decl_item decl ->
            (match decl.kind with
            | Wire -> Option.iter (alias decl.name) decl.init
            | Var | Param | Local_param | Genvar | Typedef -> ())
        | Generate_block_item { body; _ } -> clock_aliases body
        (* Parameter-controlled branches and loops may not instantiate the alias.
           Inspect their value-flow constraints, but never assume clock identity. *)
        | Always_ff_item _ | Always_comb_item _ | Instance_item _ | Generate_for_item _
        | Generate_if_item _ | System_item _ -> ()) items in
    clock_aliases definition.mitems;
    Hashtbl.iter (fun name _ -> ignore (join graph.parents [name; root graph.aliases name])) graph.aliases;
    (* Unannotated ports are a fixed implicit domain in Veryl, not inferred variables.
       Preserve existing single-clock text and model that interface constraint in parents. *)
    if Hashtbl.length module_clocks <= 1 then
      ignore (join graph.parents (List.filter_map (fun port ->
        if port.shared_sync_reset then None else Some port.pname) definition.mports
        @ Hashtbl.fold (fun name () rest -> name :: rest) module_clocks []));
    Hashtbl.add graphs definition.mname graph) modules;
  let propagate () =
    let changed = ref true in
    while !changed do
      changed := false;
      List.iter (fun (definition : module_def) ->
        let graph = Hashtbl.find graphs definition.mname in
        let connect names =
          let ordinary = List.filter (fun name -> not (Hashtbl.mem graph.resets name)) names in
          if join graph.parents ordinary then changed := true in
        let assignment clock controls lhs rhs cdc =
          let values = references rhs in
          let retained = match cdc with
            | None -> values
            | Some intent ->
                List.iter (fun name -> if not (Hashtbl.mem graph.aliases name) then
                  fail "module %s: CDC metadata names unknown clock %s" definition.mname name)
                  [intent.from_clock; intent.to_clock];
                if root graph.aliases intent.from_clock = root graph.aliases intent.to_clock then
                  fail "module %s: CDC metadata must cross distinct clocks" definition.mname;
                Option.iter (fun current ->
                  if root graph.aliases current <> root graph.aliases intent.to_clock then
                    fail "module %s: CDC destination clock %s does not match enclosing clock %s"
                      definition.mname intent.to_clock current) clock;
                if List.exists (Hashtbl.mem graph.aliases) (references lhs) then
                  fail "module %s: CDC metadata cannot drive a clock" definition.mname;
                List.iter (fun signal ->
                  if not (Hashtbl.mem graph.crossing_sources signal) || Hashtbl.mem graph.aliases signal
                     || Hashtbl.mem graph.resets signal || not (List.mem signal values)
                     || List.mem signal (references lhs) then
                    fail "module %s: CDC source %s must be a non-clock, non-reset signal read on the RHS"
                      definition.mname signal;
                  connect [signal; intent.from_clock]) intent.signals;
                connect [intent.to_clock];
                intent.to_clock :: List.filter (fun signal -> not (List.mem signal intent.signals)) values in
          connect (controls @ references lhs @ retained) in
        let rec statement clock controls = function
          | Assign { lhs; rhs; cdc; _ } -> assignment clock controls lhs rhs cdc
          | If (condition, yes, no) -> List.iter (statement clock (references condition @ controls)) (yes @ no)
          | Case (value, arms) ->
              List.iter (fun (labels, body) ->
                let selectors = Option.fold ~none:[] ~some:(List.concat_map references) labels in
                List.iter (statement clock (references value @ selectors @ controls)) body) arms
          | For { start; condition; step = (_, value); body; _ } ->
              List.iter (statement clock (references start @ references condition @ references value @ controls)) body
          | Block { decls; body; _ } ->
              List.iter (fun decl -> Option.iter (fun value ->
                connect (decl.name :: controls @ references value)) decl.init) decls;
              List.iter (statement clock controls) body
          | System_stmt _ | Null_stmt | Comment_stmt _ -> () in
        iter_items (function
          | Decl_item decl ->
              (match decl.kind with
              | Wire -> Option.iter (fun value -> connect (decl.name :: references value)) decl.init
              | Var | Param | Local_param | Genvar | Typedef -> ())
          | Assign_item { lhs; rhs; cdc; _ } -> assignment None [] lhs rhs cdc
          | Always_ff_item { clock; body; _ } -> List.iter (statement (Some clock) [clock]) body
          | Always_comb_item { body; _ } -> List.iter (statement None []) body
          | Instance_item { module_name; connections; _ } ->
              (match Hashtbl.find_opt graphs module_name with
              | None -> ()
              | Some child ->
                  let groups = Hashtbl.create 8 in
                  List.iter (fun (port, value) ->
                    if Hashtbl.mem child.parents port then
                      Option.iter (fun expr ->
                        let key = root child.parents port in
                        let existing = Option.value (Hashtbl.find_opt groups key) ~default:[] in
                        Hashtbl.replace groups key (references expr @ existing)) value) connections;
                  Hashtbl.iter (fun _ names -> connect names) groups)
          | Generate_for_item _ | Generate_if_item _ | Generate_block_item _ | System_item _ -> ())
          definition.mitems) modules
    done in
  propagate ();
  (* Unanchored multi-clock ports still share Veryl's implicit domain. Wait until child
     constraints have converged, so independent ports are not prematurely joined. *)
  List.iter (fun (definition : module_def) ->
    let module_clocks = Hashtbl.find clocks definition.mname in
    if Hashtbl.length module_clocks > 1 || module_has_cdc definition then begin
      let graph = Hashtbl.find graphs definition.mname in
      let anchors = Hashtbl.create 4 in
      Hashtbl.iter (fun name () -> Hashtbl.replace anchors (root graph.parents name) ()) module_clocks;
      let orphan_ports = List.filter (fun port -> not port.shared_sync_reset
          && not (Hashtbl.mem anchors (root graph.parents port.pname))) definition.mports in
      ignore (join graph.parents (List.map (fun port -> port.pname) orphan_ports))
    end) modules;
  propagate ();
  let result = Hashtbl.create 32 in
  List.iter (fun (definition : module_def) ->
    let graph = Hashtbl.find graphs definition.mname in
    let domains = Hashtbl.create 16 in
    let module_clocks = Hashtbl.find clocks definition.mname in
    if Hashtbl.length module_clocks > 1 || module_has_cdc definition then begin
      Option.iter (fun name -> fail "module %s: clock-domain inference does not support shadowed name %s"
        definition.mname name) graph.shadowed;
      iter_items (function
        | Instance_item { module_name; _ } ->
            if not (Hashtbl.mem graphs module_name) then
              fail "module %s: clock domains of external module %s are not known" definition.mname module_name
        | Decl_item _ | Assign_item _ | Always_ff_item _ | Always_comb_item _
        | Generate_for_item _ | Generate_if_item _ | Generate_block_item _ | System_item _ -> ()) definition.mitems;
      let groups = Hashtbl.create 4 in
      Hashtbl.iter (fun clock () ->
        let key = root graph.parents clock in
        let existing = Option.value (Hashtbl.find_opt groups key) ~default:[] in
        Hashtbl.replace groups key (clock :: existing)) module_clocks;
      let occupied = Hashtbl.create 32 in
      Hashtbl.iter (fun name () -> Hashtbl.replace occupied (rename name) ()) graph.names;
      (* Module/package names share the target's identifier namespace. *)
      List.iter (fun name -> Hashtbl.replace occupied (rename name) ()) unit_names;
      let ordered = Hashtbl.fold (fun key names rest -> (key, List.sort String.compare names) :: rest) groups []
        |> List.sort compare in
      List.iter (fun (key, names) ->
        let identities = List.map (root graph.aliases) names |> List.sort_uniq String.compare in
        if List.length identities > 1 then
          fail "module %s: clock-domain inference would merge clocks %s; explicit CDC intent is required"
            definition.mname (String.concat ", " names);
        let stem = "sv_domain_" ^ rename (List.hd names) in
        let rec fresh candidate = if Hashtbl.mem occupied candidate then fresh (candidate ^ "_") else candidate in
        let domain = fresh stem in
        Hashtbl.add occupied domain ();
        Hashtbl.iter (fun name _ -> if root graph.parents name = key then Hashtbl.add domains name domain)
          graph.parents) ordered
    end;
    Hashtbl.add result definition.mname domains) modules;
  result
