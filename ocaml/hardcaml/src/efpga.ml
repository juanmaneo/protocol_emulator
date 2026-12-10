(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds one bridge's eFPGA as rtl/br_efpga.sv does: four LUT4 cells, each with an optional output
   register, and a switch matrix over a 16-line bus. The configuration is a 176-bit scan chain.
   While cfg_shift is high, each edge moves cfg_in into the chain, and cfg_update copies the chain
   into the active configuration. The bit layout is in docs/brick_model.md, section 4.1. *)

open Hardcaml
open Signal

(* Holds the LUT cells of the fabric. *)
let luts = 4

(* Holds the configuration bits of one LUT: 16 truth bits, four 4-bit input selects and the
   register bit. *)
let lut_bits = 33

(* Holds the first input select of a LUT, after its truth table. *)
let select_at = 16

(* Holds the bit of a LUT that chooses its registered output. *)
let registered_at = 32

(* Holds the width of every bus select, which addresses one of 16 bus lines. *)
let select_bits = 4

(* Holds the external and internal outputs, which are routed in that order. *)
let ext_outputs = 8
let int_outputs = 3

(* Holds the first routing field, which comes after the LUTs. *)
let route_base = luts * lut_bits

(* Holds the length of the configuration chain: four LUTs and eleven 4-bit routes. *)
let cfg_bits = route_base + ((ext_outputs + int_outputs) * select_bits)

(* Returns the bus that the switch matrix selects from. Line 0 is zero, lines 1 to 8 are the
   external inputs, lines 9 to 12 the LUT values, lines 13 and 14 the internal inputs, and line 15
   is zero. [int_in] is busy, then rsp_bit. *)
let bus ~ext_in ~int_in ~luts =
  List.concat [ [ gnd ]; List.init 8 (bit ext_in); luts; [ bit int_in 0; bit int_in 1; gnd ] ]

(* Returns the four-bit select field that starts at bit [at] of the configuration. *)
let select_field cfg at = select cfg (at + select_bits - 1) at

(* Returns the output of LUT [lut] on the bus [bus]. Input k is the select of bus line k, and the
   truth table is indexed by in0 + 2 in1 + 4 in2 + 8 in3. *)
let lut_comb ~cfg ~bus lut =
  let base = lut * lut_bits in
  let input k = mux (select_field cfg (base + select_at + (k * select_bits))) bus in
  mux
    (concat_msb [ input 3; input 2; input 1; input 0 ])
    (List.init 16 (fun j -> bit cfg (base + j)))

(* Holds what the fabric drives in one clock: the external outputs, with bit j on ext_out[j], and
   the internal outputs, with bit 0 on bit_in, bit 1 on shift and bit 2 on go. *)
type t = { ext_out : Signal.t; int_out : Signal.t }

(* Builds the fabric. [int_in] carries the serial client's busy and rsp_bit. *)
let create ~clock ~clear ~ext_in ~int_in ~cfg_shift ~cfg_in ~cfg_update =
  let spec = Reg_spec.create ~clear () ~clock in
  (* The chain has no reset, and every bit is shifted in before an update reads it. *)
  let chain = wire cfg_bits in
  let shifted = concat_msb [ select chain (cfg_bits - 2) 0; cfg_in ] in
  chain <== reg (Reg_spec.create () ~clock) ~enable:cfg_shift shifted;
  let cfg = reg spec ~enable:cfg_update chain in
  let lut_regs = Array.init luts (fun _ -> wire 1) in
  (* A LUT input reads a LUT register, never a LUT output, so no configuration makes a
     combinational loop. A routed output reads the output, which takes the combinational value
     unless the LUT is registered. *)
  let inputs = bus ~ext_in ~int_in ~luts:(Array.to_list lut_regs) in
  let comb = List.init luts (lut_comb ~cfg ~bus:inputs) in
  List.iteri (fun lut value -> lut_regs.(lut) <== reg spec value) comb;
  let lut_out =
    List.mapi
      (fun lut value -> mux2 (bit cfg ((lut * lut_bits) + registered_at)) lut_regs.(lut) value)
      comb
  in
  let routed = bus ~ext_in ~int_in ~luts:lut_out in
  let route output = mux (select_field cfg (route_base + (output * select_bits))) routed in
  {
    ext_out = concat_lsb (List.init ext_outputs route);
    int_out = concat_lsb (List.init int_outputs (fun m -> route (ext_outputs + m)));
  }

(* Holds a configuration under construction, with bit 0 first. The brick loads it bit by bit. *)
type config = bool array

(* Returns the all-zero configuration, which drives zero on every output. *)
let empty_config () : config = Array.make cfg_bits false

(* Writes [width] bits of [value] at bit [at] of [config], least significant bit first. *)
let set_field (config : config) at ~width value =
  for bit = 0 to width - 1 do
    config.(at + bit) <- (value lsr bit) land 1 = 1
  done

(* Checks that a bus line exists, as the Rust model does, so an out-of-range line fails here
   rather than selecting a different line. *)
let check_line line =
  if line < 0 || line > (1 lsl select_bits) - 1 then
    (invalid_arg (Printf.sprintf "bus line %d does not exist" line) [@coverage off])

(* Sets LUT [lut] to the truth table [truth], with input k on bus line [inputs.(k)]. The output is
   registered when [registered] is set. *)
let set_lut (config : config) ~lut ~truth ~inputs ~registered =
  if lut < 0 || lut >= luts then
    (invalid_arg (Printf.sprintf "LUT %d is not one of %d" lut luts) [@coverage off]);
  if truth < 0 || truth > 0xFFFF then
    (invalid_arg (Printf.sprintf "truth table %d does not fit in 16 bits" truth) [@coverage off]);
  Array.iter check_line inputs;
  let base = lut * lut_bits in
  set_field config base ~width:select_at truth;
  Array.iteri
    (fun k line -> set_field config (base + select_at + (k * select_bits)) ~width:select_bits line)
    inputs;
  config.(base + registered_at) <- registered

(* Routes bus line [line] to external output [output]. *)
let route_ext (config : config) ~output ~line =
  if output < 0 || output >= ext_outputs then
    (invalid_arg (Printf.sprintf "external output %d is not one of %d" output ext_outputs)
    [@coverage off]);
  check_line line;
  set_field config (route_base + (output * select_bits)) ~width:select_bits line

(* Routes bus line [line] to internal output [output]: 0 drives bit_in, 1 shift and 2 go. *)
let route_int (config : config) ~output ~line =
  if output < 0 || output >= int_outputs then
    (invalid_arg (Printf.sprintf "internal output %d is not one of %d" output int_outputs)
    [@coverage off]);
  check_line line;
  set_field config (route_base + ((ext_outputs + output) * select_bits)) ~width:select_bits line
