(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

type expression =
  | Literal of string
  | Name of string
  | Unary of string * expression
  | Binary of string * expression * expression
  | Conditional of expression * expression * expression
  | Concatenation of expression list
  | Select of expression * expression
  | Part_select of expression * expression * string * expression

type direction = Input | Output | Inout

type port = {
  port_direction : direction;
  port_name : string;
  port_width : int;
  port_signed : bool;
}

type signal = {
  signal_name : string;
  signal_width : int;
  signal_signed : bool;
}

type assignment = { destination : string; value : expression }

type module_ = {
  module_name : string;
  ports : port list;
  signals : signal list;
  assignments : assignment list;
}
