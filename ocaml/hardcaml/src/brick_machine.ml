(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs the [Brick] netlist in a cycle simulator. Each [step] is one rising clock edge. The event
   outputs are registered, so after a step they describe the clock that just ran. The bridge SRAMs
   are read and written through the simulator, as the Rust model's set_sram and sram are, so the
   netlist has no test-only ports. *)

open Hardcaml

(* The functor gives the ports typed fields, so a misspelled port name fails to compile. *)
module Sim = Cyclesim.With_interface (Ports.Brick.I) (Ports.Brick.O)

(* Holds the simulator with its ports. [outputs] holds the values after the last clock edge or
   settle. *)
type t = {
  sim : Sim.t;
  inputs : Bits.t ref Ports.Brick.I.t;
  outputs : Bits.t ref Ports.Brick.O.t;
}

(* Holds one data-memory event of a clock: a load or a store of [value] at CPU address [addr]. *)
type access = { store : bool; addr : int; value : int }

(* Returns a brick at reset, whose eTPUs run [job]. Its SRAM starts at zero. The SRAMs are found by
   name, and the simulator looks up only traced signals. The brick names no internal signal but the
   SRAMs, so tracing the named signals costs little. *)
let create ?(job = Brick.default_job) () =
  let sim = Sim.create ~config:Cyclesim.Config.trace_all (Brick.create ~job) in
  { sim; inputs = Cyclesim.inputs sim; outputs = Cyclesim.outputs sim }

(* Advances one clock edge. *)
let step t = Cyclesim.cycle t.sim

(* Settles the outputs for the inputs that are set now, without a clock edge. The state does not
   change: the before phase copies the inputs and latches the values that the next edge takes. *)
let settle t =
  Cyclesim.cycle_before_clock_edge t.sim;
  Cyclesim.cycle_after_clock_edge t.sim

(* Writes [words] into instruction memory, padded with NOP, one word per clock through the load
   port. Clear is held high during the load, which resets the brick's state except the SRAM. *)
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

(* Shifts [bits] into the eFPGA of bridge [bridge], most significant bit first, then updates its
   configuration. The brick runs during these clocks, as the RTL's clock does, so a loaded program
   keeps running. The chain takes one bit per clock, and the update takes one more. *)
let load_config t ~bridge (bits : bool array) =
  let inputs = t.inputs in
  let drive ~shift ~bit ~update =
    let on flag = Bits.of_int ~width:4 (Bool.to_int flag lsl bridge) in
    inputs.Ports.Brick.I.cfg_shift := on shift;
    inputs.Ports.Brick.I.cfg_in := on bit;
    inputs.Ports.Brick.I.cfg_update := on update
  in
  for n = Efpga.cfg_bits - 1 downto 0 do
    drive ~shift:true ~bit:bits.(n) ~update:false;
    step t
  done;
  drive ~shift:false ~bit:false ~update:true;
  step t;
  drive ~shift:false ~bit:false ~update:false

(* The caller owns the pins, so the level holds until the next call, as in the software model. *)
let set_pins_in t pins = t.inputs.Ports.Brick.I.pins_in := Bits.of_int ~width:8 pins

(* Sets the external inputs of bridge [bridge], with bit j on ext_in[j]. The other bridges keep
   their inputs. The outputs settle at once, so ext_out shows the change without a clock, as the
   Rust model's ext_out does. *)
let set_ext_in t ~bridge value =
  let shift = 8 * bridge in
  let old = Bits.to_int !(t.inputs.Ports.Brick.I.ext_in) in
  let kept = old land lnot (0xFF lsl shift) in
  let word = kept lor ((value land 0xFF) lsl shift) in
  t.inputs.Ports.Brick.I.ext_in := Bits.of_int ~width:32 word;
  settle t

(* Returns the CPU's pc and pins, read after the step, so the trace shows what the netlist
   drives. *)
let pc t = Bits.to_int !(t.outputs.Ports.Brick.O.pc)
let pins_out t = Bits.to_int !(t.outputs.Ports.Brick.O.pins_out)

(* Returns whether the CPU has trapped, and the trapping pc and word once it has. *)
let halted t = Bits.to_bool !(t.outputs.Ports.Brick.O.halted)

let trap t =
  ( Bits.to_int !(t.outputs.Ports.Brick.O.trap_pc),
    Bits.to_int !(t.outputs.Ports.Brick.O.trap_word) )

(* Returns the pins that OUT drove in the clock that just ran, if any. *)
let out_event t =
  if Bits.to_bool !(t.outputs.Ports.Brick.O.ev_out_v) then
    Some (Bits.to_int !(t.outputs.Ports.Brick.O.ev_out))
  else None

(* Returns the data-memory access that completed in the clock that just ran, if any. *)
let access_event t =
  if Bits.to_bool !(t.outputs.Ports.Brick.O.ev_mem_v) then
    Some
      {
        store = Bits.to_bool !(t.outputs.Ports.Brick.O.ev_mem_st);
        addr = Bits.to_int !(t.outputs.Ports.Brick.O.ev_mem_addr);
        value = Bits.to_int !(t.outputs.Ports.Brick.O.ev_mem_value);
      }
  else None

(* Returns the external output of bridge [bridge]. It follows the fabric state and the external
   inputs, so it can change between clocks. *)
let ext_out t ~bridge = (Bits.to_int !(t.outputs.Ports.Brick.O.ext_out) lsr (8 * bridge)) land 0xFF

(* Returns whether eTPU [k] is busy, and whether its done pulse is high, in this clock. *)
let etpu_busy t k = (Bits.to_int !(t.outputs.Ports.Brick.O.etpu_busy) lsr k) land 1 = 1
let etpu_done t k = (Bits.to_int !(t.outputs.Ports.Brick.O.etpu_done) lsr k) land 1 = 1

(* Returns the SRAM of bridge [bridge], found by the name that [Bridge] gives it. *)
let sram_memory t ~bridge = Option.get (Cyclesim.lookup_mem_by_name t.sim (Bridge.sram_name bridge))

(* Returns word [word] of the SRAM of bridge [bridge], without an access. *)
let sram t ~bridge ~word = Cyclesim.Memory.to_int (sram_memory t ~bridge) ~address:word

(* Sets word [word] of the SRAM of bridge [bridge], without an access, so a test can preload it. *)
let set_sram t ~bridge ~word value =
  Cyclesim.Memory.of_bits (sram_memory t ~bridge) ~address:word (Bits.of_int ~width:16 value)
