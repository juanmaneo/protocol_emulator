(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models one brick, wired as rtl/br_brick.sv wires it: a 32-bit CPU whose data memory is the four
   bridge SRAMs, four eTPUs and four eFPGAs. One [step] is one clock. It mirrors
   crates/protocol_emulator/src/brick.rs. The model has no caches, so its values and events match
   the RTL, but its LD and ST cycle counts do not. *)

let bridge_count = 4
let etpu_count = 4
let cpu_client = 0
let efpga_client = 3

(* The bridge and arbiter client of the two ports of each eTPU, port a first. *)
let etpu_ports =
  [| [| (0, 1); (1, 1) |]; [| (0, 2); (2, 1) |]; [| (3, 1); (1, 2) |]; [| (3, 2); (2, 2) |] |]

(* The ext_out bit that starts each eTPU, and the bit that selects its port, as (bridge, bit). *)
let etpu_start = [| (0, 0); (0, 2); (3, 0); (3, 2) |]
let etpu_sel = [| (0, 1); (0, 3); (3, 1); (3, 3) |]

type t = {
  cpu : Brick_cpu.t;
  port : Brick_port.t;
  srams : Brick_bridge.t array;
  fabrics : Brick_efpga.fabric array;
  serials : Brick_efpga.serial array;
  config_pins : Brick_efpga.config_pins array;
  etpus : Brick_etpu.etpu array;
  job : Brick_etpu.job;
  ext_in : int array;
  mutable cycles : int;
}

(* Returns a brick at reset whose eTPUs all run [job]. *)
let create ?(job = Brick_etpu.default_job) () =
  let port = Brick_port.create () in
  {
    cpu =
      Brick_cpu.create (fun ~write ~addr ~wdata -> Brick_port.access port ~write ~addr ~wdata);
    port;
    srams = Array.init bridge_count (fun _ -> Brick_bridge.create ());
    fabrics = Array.init bridge_count (fun _ -> Brick_efpga.new_fabric ());
    serials = Array.init bridge_count (fun _ -> Brick_efpga.new_serial ());
    config_pins = Array.make bridge_count Brick_efpga.no_pins;
    etpus = Array.init etpu_count (fun _ -> Brick_etpu.new_etpu ());
    job;
    ext_in = Array.make bridge_count 0;
    cycles = 0;
  }

let load brick words = Brick_cpu.load brick.cpu words
let cpu brick = brick.cpu
let set_pins_in brick pins = Brick_cpu.set_pins_in brick.cpu pins
let pins_out brick = Brick_cpu.pins_out brick.cpu
let pc brick = Brick_cpu.pc brick.cpu
let cycles brick = brick.cycles
let set_ext_in brick bridge value = brick.ext_in.(bridge) <- value

(* The serial client's busy and rsp_bit, which are the fabric's status inputs. *)
let int_in brick bridge =
  let serial = brick.serials.(bridge) in
  (Brick_efpga.serial_busy serial, Brick_efpga.serial_rsp_bit serial)

let ext_bit (outputs : Brick_efpga.outputs array) (bridge, bit) =
  (outputs.(bridge).Brick_efpga.ext lsr bit) land 1 = 1

let ext_out brick bridge =
  (Brick_efpga.fabric_outputs brick.fabrics.(bridge) ~ext_in:brick.ext_in.(bridge)
     ~int_in:(int_in brick bridge))
    .Brick_efpga.ext

let etpu_busy brick k = Brick_etpu.etpu_busy brick.etpus.(k)
let etpu_done brick k = brick.etpus.(k).Brick_etpu.finished
let sram brick bridge word = Brick_bridge.word brick.srams.(bridge) word
let set_sram brick bridge word value = Brick_bridge.set_word brick.srams.(bridge) word value

(* Returns the bridge that holds CPU word [addr] and the SRAM word of its low half. The high half is
   the next SRAM word. *)
let locate addr = (addr lsr 5, (addr land 31) lsl 1)

let word brick addr =
  let bridge, sram_word = locate addr in
  let low = Brick_bridge.word brick.srams.(bridge) sram_word in
  let high = Brick_bridge.word brick.srams.(bridge) (sram_word + 1) in
  (high lsl 16) lor low

let set_word brick addr value =
  let bridge, sram_word = locate addr in
  Brick_bridge.set_word brick.srams.(bridge) sram_word (value land 0xFFFF);
  Brick_bridge.set_word brick.srams.(bridge) (sram_word + 1) ((value lsr 16) land 0xFFFF)

(* Keeps the first error, as [Result.and] does, while every step still runs. *)
let first_error result step_result =
  match result with Ok () -> step_result | Error _ -> result

(* Advances the brick by one clock. Every block reads its inputs before any block clocks, so each
   sees the state from the start of the cycle. The CPU runs first, because its request in this
   cycle is what the arbiters grant. *)
let step brick : (unit, Cpu.trap) result =
  let responses =
    Array.init bridge_count (fun b ->
        Array.init Brick_bridge.clients (fun c -> Brick_bridge.response brick.srams.(b) c))
  in
  Brick_port.begin_cycle brick.port (Array.map (fun per_client -> per_client.(cpu_client)) responses);
  let stepped = Brick_cpu.step brick.cpu in
  let cpu_request = Brick_port.request brick.port in
  let int_ins = Array.init bridge_count (int_in brick) in
  let outputs =
    Array.init bridge_count (fun b ->
        Brick_efpga.fabric_outputs brick.fabrics.(b) ~ext_in:brick.ext_in.(b)
          ~int_in:int_ins.(b))
  in
  let requests = Array.init bridge_count (fun _ -> Array.make Brick_bridge.clients None) in
  Option.iter (fun (bridge, request) -> requests.(bridge).(cpu_client) <- Some request) cpu_request;
  Array.iteri
    (fun k ports ->
      Array.iteri
        (fun port (bridge, client) ->
          requests.(bridge).(client) <- Brick_etpu.etpu_port_request brick.etpus.(k) port)
        ports)
    etpu_ports;
  Array.iteri
    (fun bridge serial -> requests.(bridge).(efpga_client) <- Brick_efpga.serial_request serial)
    brick.serials;
  let grants =
    Array.init bridge_count (fun b -> Brick_bridge.arbitrate brick.srams.(b) requests.(b))
  in
  let granted bridge client =
    match grants.(bridge) with Some (won, _) -> won = client | None -> false
  in
  Brick_port.grant brick.port
    (match cpu_request with Some (bridge, _) -> granted bridge cpu_client | None -> false);
  Array.iteri
    (fun k etpu ->
      let ports = etpu_ports.(k) in
      Brick_etpu.etpu_clock etpu ~start:(ext_bit outputs etpu_start.(k))
        ~sel:(ext_bit outputs etpu_sel.(k)) brick.job
        ~granted:(Array.map (fun (bridge, client) -> granted bridge client) ports)
        ~responses:(Array.map (fun (bridge, client) -> responses.(bridge).(client)) ports))
    brick.etpus;
  Array.iteri
    (fun bridge serial ->
      let out = outputs.(bridge) in
      Brick_efpga.serial_clock serial ~bit_in:out.Brick_efpga.bit_in
        ~shift:out.Brick_efpga.shift ~go:out.Brick_efpga.go
        ~granted:(granted bridge efpga_client)
        ~response:responses.(bridge).(efpga_client))
    brick.serials;
  Array.iteri
    (fun bridge fabric ->
      Brick_efpga.fabric_clock fabric ~ext_in:brick.ext_in.(bridge) ~int_in:int_ins.(bridge)
        brick.config_pins.(bridge))
    brick.fabrics;
  Array.iteri (fun bridge sram -> Brick_bridge.clock sram grants.(bridge)) brick.srams;
  brick.cycles <- brick.cycles + 1;
  stepped

(* Shifts [config] into the fabric of [bridge], then updates it, which takes [cfg_bits + 1]
   clocks. The whole brick runs during those clocks. Returns the first trap, and the configuration
   loads either way. *)
let load_config brick bridge (config : Brick_efpga.config) =
  let result = ref (Ok ()) in
  for index = Brick_efpga.cfg_bits - 1 downto 0 do
    brick.config_pins.(bridge) <-
      { Brick_efpga.cfg_shift = true; cfg_bit = config.(index); cfg_update = false };
    result := first_error !result (step brick)
  done;
  brick.config_pins.(bridge) <-
    { Brick_efpga.cfg_shift = false; cfg_bit = false; cfg_update = true };
  result := first_error !result (step brick);
  brick.config_pins.(bridge) <- Brick_efpga.no_pins;
  !result
