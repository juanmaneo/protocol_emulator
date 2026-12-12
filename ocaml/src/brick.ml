(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models the proposed Matriochki brick: one 32-bit CPU, one shared 64 x 16 SRAM, one eFPGA and
   one single-client eTPU. This follows crates/protocol_emulator/src/brick.rs, not the superseded
   four-bridge RTL. One [step] is one clock; caches and the physical I/O ring are not modelled. *)

type t = {
  cpu : Brick_cpu.t;
  port : Brick_port.t;
  sram : Brick_bridge.t;
  fabric : Brick_efpga.fabric;
  serial : Brick_efpga.serial;
  mutable config_pins : Brick_efpga.config_pins;
  etpu : Brick_etpu.etpu;
  job : Brick_etpu.job;
  mutable ext_in : int;
  mutable cycles : int;
}

(* Returns a brick at reset. The one eTPU runs [job] when the configured fabric raises ext_out[0]. *)
let create ?(job = Brick_etpu.default_job) () =
  let port = Brick_port.create () in
  {
    cpu = Brick_cpu.create (fun ~write ~addr ~wdata -> Brick_port.access port ~write ~addr ~wdata);
    port;
    sram = Brick_bridge.create ();
    fabric = Brick_efpga.new_fabric ();
    serial = Brick_efpga.new_serial ();
    config_pins = Brick_efpga.no_pins;
    etpu = Brick_etpu.new_etpu ();
    job;
    ext_in = 0;
    cycles = 0;
  }

let load brick words = Brick_cpu.load brick.cpu words
let cpu brick = brick.cpu
let set_pins_in brick pins = Brick_cpu.set_pins_in brick.cpu pins
let pins_out brick = Brick_cpu.pins_out brick.cpu
let pc brick = Brick_cpu.pc brick.cpu
let cycles brick = brick.cycles
let set_ext_in brick value = brick.ext_in <- value

(* The serial client's busy and response bits are status inputs to the fabric. *)
let int_in brick = (Brick_efpga.serial_busy brick.serial, Brick_efpga.serial_rsp_bit brick.serial)

let ext_out brick =
  (Brick_efpga.fabric_outputs brick.fabric ~ext_in:brick.ext_in ~int_in:(int_in brick))
    .Brick_efpga.ext

let etpu_busy brick = Brick_etpu.etpu_busy brick.etpu
let etpu_done brick = brick.etpu.Brick_etpu.finished
let sram brick word = Brick_bridge.word brick.sram word
let set_sram brick word value = Brick_bridge.set_word brick.sram word value

(* The SRAM provides 32 CPU-visible words, with each 32-bit word stored low half first. *)
let word brick addr =
  if addr < 0 || addr >= 32 then 0
  else
    let sram_word = addr lsl 1 in
    let low = Brick_bridge.word brick.sram sram_word in
    let high = Brick_bridge.word brick.sram (sram_word + 1) in
    (high lsl 16) lor low

let set_word brick addr value =
  if addr >= 0 && addr < 32 then begin
    let sram_word = addr lsl 1 in
    Brick_bridge.set_word brick.sram sram_word (value land 0xFFFF);
    Brick_bridge.set_word brick.sram (sram_word + 1) ((value lsr 16) land 0xFFFF)
  end

(* Keeps the first error while every block still advances on each clock. *)
let first_error result step_result = match result with Ok () -> step_result | Error _ -> result

(* Advances one clock. Every block observes the state at the start of the cycle, then the one
   shared arbiter grants at most one of the CPU, eTPU and eFPGA serial requests. *)
let step brick : (unit, Cpu.trap) result =
  let responses = Array.init Brick_bridge.clients (Brick_bridge.response brick.sram) in
  Brick_port.begin_cycle brick.port responses.(0);
  let stepped = Brick_cpu.step brick.cpu in
  let int_in = int_in brick in
  let outputs =
    Brick_efpga.fabric_outputs brick.fabric ~ext_in:brick.ext_in ~int_in
  in
  let requests = Array.make Brick_bridge.clients None in
  requests.(0) <- Brick_port.request brick.port;
  requests.(1) <- Brick_etpu.etpu_port_request brick.etpu;
  requests.(2) <- Brick_efpga.serial_request brick.serial;
  let grant = Brick_bridge.arbitrate brick.sram requests in
  let granted client = match grant with Some (won, _) -> won = client | None -> false in
  Brick_port.grant brick.port (granted 0);
  let etpu_start = outputs.Brick_efpga.ext land 1 <> 0 in
  Brick_etpu.etpu_clock brick.etpu ~start:etpu_start brick.job ~granted:(granted 1)
    ~response:responses.(1);
  Brick_efpga.serial_clock brick.serial ~bit_in:outputs.Brick_efpga.bit_in
    ~shift:outputs.Brick_efpga.shift ~go:outputs.Brick_efpga.go ~granted:(granted 2)
    ~response:responses.(2);
  Brick_efpga.fabric_clock brick.fabric ~ext_in:brick.ext_in ~int_in brick.config_pins;
  Brick_bridge.clock brick.sram grant;
  brick.cycles <- brick.cycles + 1;
  stepped

(* Shifts [config] into the eFPGA, then updates it, which takes [cfg_bits + 1] clocks. The whole
   brick runs during those clocks. Returns the first CPU trap, and loads the configuration either way. *)
let load_config brick (config : Brick_efpga.config) =
  let result = ref (Ok ()) in
  for index = Brick_efpga.cfg_bits - 1 downto 0 do
    brick.config_pins <-
      { Brick_efpga.cfg_shift = true; cfg_bit = config.(index); cfg_update = false };
    result := first_error !result (step brick)
  done;
  brick.config_pins <- { Brick_efpga.cfg_shift = false; cfg_bit = false; cfg_update = true };
  result := first_error !result (step brick);
  brick.config_pins <- Brick_efpga.no_pins;
  !result
