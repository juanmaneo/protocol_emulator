(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Surface syntax of the SystemVerilog subset the RTL uses. Nothing here is resolved: names,
   widths and parameters are settled by Elab. Every item and declaration has an [id], so the
   elaborator can emit its comments once even when generate loops repeat it. *)

type expr =
  | Number of string
  | String_lit of string
  | Name of string  (** An identifier, or [pkg::name]. *)
  | Index of expr * expr  (** [base[index]]; chained for multi-dimensional selects. *)
  | Part of expr * expr * expr  (** [base[msb:lsb]]. *)
  | Indexed of expr * expr * bool * expr
      (** [base[start +: width]] when the bool is true, [base[start -: width]] otherwise. *)
  | Unary of string * expr
  | Binary of string * expr * expr
  | Conditional of expr * expr * expr
  | Concat of expr list
  | Replicate of expr * expr list
  | Cast of cast * expr
  | Call of string * expr list  (** System functions such as [$clog2]. *)

and cast =
  | Cast_size of expr  (** [N'(x)] *)
  | Cast_signed  (** [signed'(x)] *)
  | Cast_unsigned  (** [unsigned'(x)] *)

type dim =
  | Range of expr * expr  (** [[msb:lsb]] *)
  | Count of expr  (** [[n]], an unpacked array size. *)

type member = {
  member_name : string;
  member_value : expr option;
}

type base_type =
  | Logic
  | Bit
  | Integer
  | Named of string  (** A typedef, possibly [pkg::name]. *)
  | Enum of data_type * member list
  | Implicit  (** No base keyword, as in [input [3:0] x] or [signed x]. *)

and data_type = {
  base : base_type;
  dsigned : bool;
  packed : dim list;
}

type decl_kind =
  | Wire
  | Var
  | Param
  | Local_param
  | Genvar
  | Typedef

type decl = {
  id : int;
  comments : string list;
  kind : decl_kind;
  dtype : data_type option;
  name : string;
  unpacked : dim list;
  init : expr option;
}

type cdc_crossing = {
  from_clock : string;
  to_clock : string;
  signals : string list;
}

type stmt =
  | Assign of {
      lhs : expr;
      rhs : expr;
      nonblocking : bool;
      cdc : cdc_crossing option;
    }
  | If of expr * stmt list * stmt list
  | Case of expr * (expr list option * stmt list) list  (** [None] is the default item. *)
  | For of {
      var : string;
      start : expr;
      condition : expr;
      step : expr * expr;  (** The step as an assignment: lhs, rhs. *)
      body : stmt list;
    }
  | Block of {
      label : string option;
      decls : decl list;
      body : stmt list;
    }
  | System_stmt of string * expr list
  | Null_stmt
  | Comment_stmt of string list  (** The comments written before a statement. *)

type system_task =
  | Elaboration_task of string
  | Initial_fatal

type item =
  | Decl_item of decl
  | Assign_item of {
      id : int;
      comments : string list;
      lhs : expr;
      rhs : expr;
      cdc : cdc_crossing option;
    }
  | Always_ff_item of {
      id : int;
      comments : string list;
      clock : string;
      body : stmt list;
    }
  | Always_comb_item of {
      id : int;
      comments : string list;
      body : stmt list;
    }
  | Instance_item of {
      id : int;
      comments : string list;
      module_name : string;
      instance_name : string;
      parameters : (string * expr) list;
      connections : (string * expr option) list;  (** [None] for [.port()]. *)
    }
  | Generate_for_item of {
      id : int;
      comments : string list;
      label : string option;
      genvar : string;
      start : expr;
      condition : expr;
      step : expr * expr;
      body : item list;
    }
  | Generate_if_item of {
      id : int;
      comments : string list;
      condition : expr;
      then_branch : branch;
      else_branch : branch option;
    }
  | Generate_block_item of {
      id : int;
      comments : string list;
      label : string option;
      body : item list;
    }
  | System_item of {
      id : int;
      comments : string list;
      task : system_task;
      arguments : expr list;
    }

and branch = {
  branch_label : string option;
  branch_body : item list;
}

type direction =
  | Input
  | Output
  | Inout

type port = {
  port_id : int;
  port_comments : string list;
  direction : direction;
  ptype : data_type;
  pname : string;
  shared_sync_reset : bool;
  default_value : expr option;
}

type module_def = {
  mid : int;
  mcomments : string list;
  mname : string;
  mparams : decl list;
  mports : port list;
  mitems : item list;
  mfile : string;  (** The source file stem, which names the emitted file. *)
}

type package_def = {
  pid : int;
  pcomments : string list;
  pname_ : string;
  pitems : item list;
  pfile : string;
}

type unit_def =
  | Module of module_def
  | Package of package_def

let rec stmt_has_cdc = function
  | Assign { cdc; _ } -> Option.is_some cdc
  | If (_, yes, no) -> List.exists stmt_has_cdc (yes @ no)
  | Case (_, arms) -> List.exists (fun (_, body) -> List.exists stmt_has_cdc body) arms
  | Block { body; _ } | For { body; _ } -> List.exists stmt_has_cdc body
  | System_stmt _ | Null_stmt | Comment_stmt _ -> false

let rec item_has_cdc = function
  | Assign_item { cdc; _ } -> Option.is_some cdc
  | Always_ff_item { body; _ } | Always_comb_item { body; _ } -> List.exists stmt_has_cdc body
  | Generate_for_item { body; _ } | Generate_block_item { body; _ } -> List.exists item_has_cdc body
  | Generate_if_item { then_branch; else_branch; _ } ->
      List.exists item_has_cdc then_branch.branch_body
      || Option.fold ~none:false ~some:(fun branch -> List.exists item_has_cdc branch.branch_body) else_branch
  | Decl_item _ | Instance_item _ | System_item _ -> false

let module_has_cdc definition =
  List.exists (fun port -> port.shared_sync_reset) definition.mports
  || List.exists item_has_cdc definition.mitems
