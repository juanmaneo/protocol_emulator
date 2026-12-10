(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* One elaborated module: every name is the name the output uses, every expression has a width
   the elaborator has already checked, and the statements are in dependency order. The emitters
   print this form and check nothing themselves. *)

(* [Bool] is one bit. [Uint n] is a vector of [n >= 2] bits, so a one-bit value is always [Bool]. *)
type ty =
  | Bool
  | Uint of int

type unop =
  | Bit_not  (** Bitwise not of a vector. *)
  | Logic_not  (** Not of a bool. *)

type binop =
  | Bit_and
  | Bit_or
  | Bit_xor
  | Logic_and
  | Logic_or
  | Shift_right
  | Equal
  | Not_equal

type expr =
  | Lit of ty * int  (** A literal; a [Bool] literal is 0 or 1. *)
  | Ref of string
  | Unop of unop * expr
  | Binop of binop * expr * expr
  | Mux of expr * expr * expr  (** [Mux (condition, when_true, when_false)] *)
  | Concat of expr * expr  (** The first operand holds the high bits. *)

type let_def = {
  let_comments : string list;
  let_name : string;
  let_ty : ty;
  let_value : expr;
}

type inst_def = {
  inst_comments : string list;
  inst_results : (string option * ty) list;  (** One per output of the entity; [None] drops it. *)
  inst_entity : string;
  inst_args : (string * expr) list;  (** Named arguments, in the entity's port order. *)
}

type stmt =
  | Let of let_def
  | Let_inst of inst_def

type arg = {
  arg_name : string;
  arg_ty : ty;
  arg_comments : string list;
}

type modul = {
  mod_name : string;
  mod_comments : string list;
  mod_inputs : arg list;
  mod_outputs : arg list;
  mod_body : stmt list;
}
