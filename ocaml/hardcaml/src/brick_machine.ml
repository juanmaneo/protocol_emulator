(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs the [Brick] netlist in a cycle simulator. Each [step] is one rising clock edge. The event
   outputs are registered, so after a step they describe the clock that just ran. The shared SRAM
   is read and written through the simulator, as in the Rust model. *)

open Hardcaml

module Sim = Cyclesim.With_interface (Ports.Brick.I) (Ports.Brick.O)

type t = {
  sim : Sim.t;
  inputs : Bits.t ref Ports.Brick.I.t;
  outputs : Bits.t ref Ports.Brick.O.t;
}

type access = { store : bool; addr : int; value : int }

let create ?(job = Brick.default_job) () =
  let sim = Sim.create ~config:Cyclesim.Config.trace_all (Brick.create ~job) in
  { sim; inputs = Cyclesim.inputs sim; outputs = Cyclesim.outputs sim }

let step t = Cyclesim.cycle t.sim

let settle t =
  Cyclesim.cycle_before_clock_edge t.sim;
  Cyclesim.cycle_after_clock_edge t.sim

let load t words =
  let inputs = t.inputs in
  inputs.Ports.Brick.I.load_en := Bits.vdd;
  inputs.Ports.Brick.I.clear := Bits.vdd;
  for addr = 0 to Protocol_emulator.Isa.imem_words - 1 do
    let word = if addr < Array.length words then words.(addr) else Protocol_emulator.Isa.nop_word in
    inputs.Ports.Brick.I.load_addr := Bits.of_int ~width:Protocol_emulator.Isa.pc_bits addr;
    inputs.Ports.Brick.I.load_data := Bits.of_int ~width:16 word;
    step t
  done;
  inputs.Ports.Brick.I.load_en := Bits.gnd;
  inputs.Ports.Brick.I.clear := Bits.gnd

let load_config t (bits : bool array) =
  let inputs = t.inputs in
  let drive ~shift ~bit ~update =
    inputs.Ports.Brick.I.cfg_shift := Bits.of_bool shift;
    inputs.Ports.Brick.I.cfg_in := Bits.of_bool bit;
    inputs.Ports.Brick.I.cfg_update := Bits.of_bool update
  in
  for n = Efpga.cfg_bits - 1 downto 0 do
    drive ~shift:true ~bit:bits.(n) ~update:false;
    step t
  done;
  drive ~shift:false ~bit:false ~update:true;
  step t;
  drive ~shift:false ~bit:false ~update:false

let set_pins_in t pins = t.inputs.Ports.Brick.I.pins_in := Bits.of_int ~width:8 pins

let set_ext_in t value =
  t.inputs.Ports.Brick.I.ext_in := Bits.of_int ~width:8 value;
  settle t

let pc t = Bits.to_int !(t.outputs.Ports.Brick.O.pc)
let pins_out t = Bits.to_int !(t.outputs.Ports.Brick.O.pins_out)
let halted t = Bits.to_bool !(t.outputs.Ports.Brick.O.halted)

let trap t =
  ( Bits.to_int !(t.outputs.Ports.Brick.O.trap_pc),
    Bits.to_int !(t.outputs.Ports.Brick.O.trap_word) )

let out_event t =
  if Bits.to_bool !(t.outputs.Ports.Brick.O.ev_out_v) then
    Some (Bits.to_int !(t.outputs.Ports.Brick.O.ev_out))
  else None

let access_event t =
  if Bits.to_bool !(t.outputs.Ports.Brick.O.ev_mem_v) then
    Some
      {
        store = Bits.to_bool !(t.outputs.Ports.Brick.O.ev_mem_st);
        addr = Bits.to_int !(t.outputs.Ports.Brick.O.ev_mem_addr);
        value = Bits.to_int !(t.outputs.Ports.Brick.O.ev_mem_value);
      }
  else None

let ext_out t = Bits.to_int !(t.outputs.Ports.Brick.O.ext_out)
let etpu_busy t = Bits.to_bool !(t.outputs.Ports.Brick.O.etpu_busy)
let etpu_done t = Bits.to_bool !(t.outputs.Ports.Brick.O.etpu_done)

let sram_memory t = Option.get (Cyclesim.lookup_mem_by_name t.sim (Bridge.sram_name ()))
let sram t ~word = Cyclesim.Memory.to_int (sram_memory t) ~address:word

let set_sram t ~word value =
  Cyclesim.Memory.of_bits (sram_memory t) ~address:word (Bits.of_int ~width:16 value)
