(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* One elaborated module: every name is the name the output uses, every expression has a width
   the elaborator has already checked, and the statements are in dependency order. Register
   outputs are dependency roots: reads of them always mean the old state, not the next value. *)

(* Scalar signals use [Bool] for one bit and [Uint n] for wider vectors. Internal literals may
   also use [Uint 1] for concat/index operands, or [Uint 0] to index a one-word Spade array. *)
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
  | Add
  | Subtract
  | Multiply
  | Shift_left
  | Less
  | Less_equal
  | Greater
  | Greater_equal
  | Equal
  | Not_equal

type expr =
  | Lit of ty * int  (** A literal; a [Bool] literal is 0 or 1. *)
  | Ref of string
  | Unop of unop * expr
  | Binop of binop * expr * expr
  | Mux of expr * expr * expr  (** [Mux (condition, when_true, when_false)] *)
  | Concat of expr * expr  (** The first operand holds the high bits. *)
  | Truncate of int * expr  (** Keep the low bits of a uint, at a checked smaller width. *)
  | Index of string * expr  (** A word of an internal register array. *)
  | Array of expr list  (** Register-array next state, in increasing index order. *)

type let_def = {
  let_comments : string list;
  let_name : string;
  let_ty : ty;
  let_length : int option;  (** Element type and length for a combinational word array. *)
  let_value : expr;
}

type inst_def = {
  inst_comments : string list;
  inst_results : (string option * ty) list;  (** One per output of the entity; [None] drops it. *)
  inst_entity : string;
  inst_args : (string * expr) list;  (** Named arguments, in the entity's port order. *)
}

type reg_def = {
  reg_comments : string list;
  reg_name : string;
  reg_clock : string;
  reg_ty : ty;  (** Scalar type, or the element type when [reg_length] is present. *)
  reg_length : int option;
  reg_value : expr;
}

type stmt =
  | Let of let_def
  | Let_inst of inst_def
  | Reg of reg_def

type arg = {
  arg_name : string;
  arg_ty : ty;
  arg_comments : string list;
}

type modul = {
  mod_name : string;
  mod_clocks : string list;
  mod_comments : string list;
  mod_inputs : arg list;
  mod_outputs : arg list;
  mod_body : stmt list;
  mod_dependencies : (string * string list) list;
  mod_forward : bool;
}
