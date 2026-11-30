(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs the [Pipeline] netlist in a cycle simulator, as the command line drives it. Each [step] is
   one rising clock edge. *)

open Hardcaml
open Protocol_emulator

(* The functor gives the ports typed fields, so a misspelled port name fails to compile. *)
module Sim = Cyclesim.With_interface (Pipeline.I) (Pipeline.O)

(* Creates a netlist machine of [slices] slices. It fills the [Cli.machine] record that the
   software model also fills, so the command line runs either model without change. *)
let create ~slices () : Cli.machine =
  let sim = Sim.create (Pipeline.create ~slices) in
  let inputs = Cyclesim.inputs sim and outputs = Cyclesim.outputs sim in
  (* Advances one clock edge and returns the trap message once the netlist has halted, so the
     command line reports a trap the same way the software model does. *)
  let step () =
    Cyclesim.cycle sim;
    let open Pipeline.O in
    if Bits.to_bool !(outputs.halted) then
      Error
        (Isa.trap_message
           ~pc:(Bits.to_int !(outputs.trap_pc))
           ~word:(Bits.to_int !(outputs.trap_word)))
    else Ok ()
  in
  (* Writes [words] into instruction memory, padded with NOP, one word per cycle through the load
     port. Clear is held high during the load, so the pipeline stays idle while memory fills. *)
  let load words =
    let open Pipeline.I in
    inputs.load_en := Bits.vdd;
    inputs.clear := Bits.vdd;
    for addr = 0 to Isa.imem_words - 1 do
      let word = if addr < Array.length words then words.(addr) else Isa.nop_word in
      inputs.load_addr := Bits.of_int ~width:Isa.pc_bits addr;
      inputs.load_data := Bits.of_int ~width:16 word;
      Cyclesim.cycle sim
    done;
    inputs.load_en := Bits.gnd;
    inputs.clear := Bits.gnd
  in
  (* The caller owns the pins, so the level holds until the next call, as in the software model. *)
  let set_pins_in pins =
    let open Pipeline.I in
    inputs.pins_in := Bits.of_int ~width:8 pins
  in
  (* Both read the netlist outputs rather than a copy kept here, so the trace shows what the
     hardware drives. *)
  let pc () =
    let open Pipeline.O in
    Bits.to_int !(outputs.pc)
  in
  let pins_out () =
    let open Pipeline.O in
    Bits.to_int !(outputs.pins_out)
  in
  {
    Cli.load;
    Cli.set_pins_in;
    Cli.step;
    Cli.pc;
    Cli.pins_out;
  }
