(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models one bridge's eFPGA, as rtl/br_efpga.sv and rtl/br_efpga_client.sv do: four LUT4 cells,
   each with an optional output register, a switch matrix over a 16-line bus, a 176-bit scan
   chain, and the serial client that turns two fabric outputs into requests on arbiter client 3.
   The bit layout is in docs/brick_model.md section 4.1. *)

let luts = 4
let lut_bits = 33
let select_at = 16
let registered_at = 32
let select_bits = 4
let bus_lines = 16
let ext_outputs = 8
let int_outputs = 3
let route_base = luts * lut_bits
let cfg_bits = route_base + ((ext_outputs + int_outputs) * select_bits)

(* Line 0 and line 15 are zero, lines 1 to 8 are the external inputs, lines 9 to 12 the LUT
   values, and lines 13 and 14 the serial client's busy and rsp_bit. *)
let bus ext_in (busy, rsp_bit) lut_values =
  Array.init bus_lines (fun line ->
      if line >= 1 && line <= 8 then (ext_in lsr (line - 1)) land 1 = 1
      else if line >= 9 && line <= 12 then lut_values.(line - 9)
      else if line = 13 then busy
      else if line = 14 then rsp_bit
      else false)

let field bits at =
  List.fold_left
    (fun value bit -> if bits.(at + bit) then value lor (1 lsl bit) else value)
    0
    (List.init select_bits Fun.id)

(* The output of LUT [lut] is the truth-table bit that its four selected inputs address, with
   input k at weight 2^k. *)
let lut_comb bits lut bus =
  let base = lut * lut_bits in
  let index = ref 0 in
  for input = 0 to 3 do
    let line = field bits (base + select_at + (input * select_bits)) in
    if bus.(line) then index := !index lor (1 lsl input)
  done;
  bits.(base + !index)

type config = bool array

let new_config () : config = Array.make cfg_bits false

let set_field (config : config) at line =
  if line < 0 || line >= bus_lines then
    (invalid_arg (Printf.sprintf "bus line %d does not exist" line) [@coverage off]);
  for bit = 0 to select_bits - 1 do
    config.(at + bit) <- (line lsr bit) land 1 = 1
  done

let config_lut (config : config) lut ~truth ~inputs ~registered =
  if lut < 0 || lut >= luts then
    (invalid_arg (Printf.sprintf "LUT %d is not one of %d" lut luts) [@coverage off]);
  let base = lut * lut_bits in
  for bit = 0 to select_at - 1 do
    config.(base + bit) <- (truth lsr bit) land 1 = 1
  done;
  Array.iteri
    (fun input line -> set_field config (base + select_at + (input * select_bits)) line)
    inputs;
  config.(base + registered_at) <- registered

let config_route_ext (config : config) output line =
  if output < 0 || output >= ext_outputs then
    (invalid_arg (Printf.sprintf "external output %d is not one of %d" output ext_outputs)
    [@coverage off]);
  set_field config (route_base + (output * select_bits)) line

let config_route_int (config : config) output line =
  if output < 0 || output >= int_outputs then
    (invalid_arg (Printf.sprintf "internal output %d is not one of %d" output int_outputs)
    [@coverage off]);
  set_field config (route_base + ((ext_outputs + output) * select_bits)) line

(* What the fabric drives in one clock: the external outputs, and the serial client's bit_in,
   shift and go. *)
type outputs = { ext : int; bit_in : bool; shift : bool; go : bool }

(* The scan-chain pins: shift the chain by one bit, and copy the chain into the configuration. *)
type config_pins = { cfg_shift : bool; cfg_bit : bool; cfg_update : bool }

let no_pins = { cfg_shift = false; cfg_bit = false; cfg_update = false }

type fabric = { chain : bool array; cfg : config; lut_reg : bool array }

let new_fabric () =
  { chain = new_config (); cfg = new_config (); lut_reg = Array.make luts false }

(* LUT inputs take the registered LUT values, so no configuration makes a combinational loop. *)
let fabric_outputs f ~ext_in ~int_in =
  let inputs = bus ext_in int_in f.lut_reg in
  let lut_out =
    Array.init luts (fun lut ->
        if f.cfg.(lut * lut_bits + registered_at) then f.lut_reg.(lut)
        else lut_comb f.cfg lut inputs)
  in
  let routed = bus ext_in int_in lut_out in
  let route output = routed.(field f.cfg (route_base + (output * select_bits))) in
  let ext = ref 0 in
  for output = 0 to ext_outputs - 1 do
    if route output then ext := !ext lor (1 lsl output)
  done;
  {
    ext = !ext;
    bit_in = route ext_outputs;
    shift = route (ext_outputs + 1);
    go = route (ext_outputs + 2);
  }

(* The LUT registers take this clock's LUT values. An update copies the chain as it was before
   this edge, and a shift moves the chain up by one bit. *)
let fabric_clock f ~ext_in ~int_in pins =
  let inputs = bus ext_in int_in f.lut_reg in
  let next_lut = Array.init luts (fun lut -> lut_comb f.cfg lut inputs) in
  if pins.cfg_update then Array.blit f.chain 0 f.cfg 0 cfg_bits;
  if pins.cfg_shift then begin
    Array.blit f.chain 0 f.chain 1 (cfg_bits - 1);
    f.chain.(0) <- pins.cfg_bit
  end;
  Array.blit next_lut 0 f.lut_reg 0 luts

type phase = Idle | Issue | Await

(* Holds the serial client's command, which is 23 bits: write, a 6-bit address and 16 bits of
   data. The response register shifts out MSB first. *)
type serial = { mutable phase : phase; mutable last_go : bool; mutable cmd : int; mutable rsp : int }

let cmd_mask = (1 lsl 23) - 1
let new_serial () = { phase = Idle; last_go = false; cmd = 0; rsp = 0 }
let serial_busy s = s.phase <> Idle
let serial_rsp_bit s = s.rsp land 0x8000 <> 0

let serial_request s =
  match s.phase with
  | Issue ->
      Some
        {
          Brick_bridge.write = (s.cmd lsr 22) land 1 = 1;
          addr = (s.cmd lsr 16) land 0x3F;
          wdata = s.cmd land 0xFFFF;
        }
  | Idle | Await -> None

(* While idle, each shift takes [bit_in] into the command and moves the response left by one. A
   rising [go] starts the command, and shifts and [go] edges are ignored while busy. *)
let serial_clock s ~bit_in ~shift ~go ~granted ~response =
  let go_edge = go && not s.last_go in
  s.last_go <- go;
  match s.phase with
  | Idle ->
      if shift then begin
        s.cmd <- ((s.cmd lsl 1) lor (if bit_in then 1 else 0)) land cmd_mask;
        s.rsp <- (s.rsp lsl 1) land 0xFFFF
      end;
      if go_edge then s.phase <- Issue
  | Issue -> if granted then s.phase <- Await
  | Await -> (
      match response with
      | Some word ->
          s.rsp <- word;
          s.phase <- Idle
      | None -> ())
