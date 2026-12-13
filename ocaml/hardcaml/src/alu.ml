(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds the bit-sliced ALU of docs/isa.md section 3.1 as a netlist. Each 4-bit slice has its
   own ALU, and the carry ripples from slice 0 upwards, as in systemverilog/rtl/pe_alu_slice.sv. *)

open Hardcaml
open Signal

(* Four bits per slice is the Am2901 slice width, so each hex digit has its own ALU. *)
let slice_bits = 4

(* Builds the ALU over [slices] slices. [fn] is the 3-bit function field, [r] and [s] are the
   W-bit operands, and [carry_in] enters slice 0. Returns the W-bit result and the carry out of
   the top slice. The carry only matters for the arithmetic functions. *)
let create ~slices ~fn ~r ~s ~carry_in =
  (* Functions 2 and 3 subtract by adding the inverse of S, so they share the adder of ADD. *)
  let s = mux2 ((fn ==:. 2) |: (fn ==:. 3)) (~:s) s in
  let nibble x k = select x ((slice_bits * k) + slice_bits - 1) (slice_bits * k) in
  let nibbles, carry_out =
    List.fold_left
      (fun (nibbles, carry) k ->
        let r = nibble r k and s = nibble s k in
        (* The sum needs a fifth bit, because it is the carry into the next slice. *)
        let sum = uresize r 5 +: uresize s 5 +: uresize carry 5 in
        let arith = select sum 3 0 in
        let nib = mux fn [ arith; arith; arith; arith; r &: s; r |: s; r ^: s; r &: ~:s ] in
        (nibbles @ [ nib ], bit sum 4))
      ([], carry_in)
      (List.init slices Fun.id)
  in
  (concat_lsb nibbles, carry_out)
