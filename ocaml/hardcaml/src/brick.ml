(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds one Matriochki brick as rtl/br_brick.sv wires it: the 32-bit CPU, four bridges, and per
   bridge an eFPGA with its serial client, and the eTPUs that the grid wires to the bridges. The
   CPU's data memory is the four bridge SRAMs. Each block reads the state from the start of the
   clock, and the grants and responses of the bridges are wired back to the clients that are built
   before them. The model is crates/protocol_emulator/src/brick.rs, and docs/brick_model.md
   describes it. *)

open Hardcaml
open Signal

module I = Ports.Brick.I
module O = Ports.Brick.O

(* Holds the bridges of a brick, which are North, East, West and South in that order. *)
let bridges = 4

(* Holds the eTPUs of a brick. *)
let etpus = 4

(* Holds the arbiter client of the CPU on every bridge. *)
let cpu_client = 0

(* Holds the arbiter client of the eFPGA serial client on every bridge. *)
let efpga_client = 3

(* Holds the (bridge, client) of port a and port b of each eTPU, as rtl/br_etpu_grid.sv wires
   them. *)
let etpu_ports =
  [| [| (0, 1); (1, 1) |]; [| (0, 2); (2, 1) |]; [| (3, 1); (1, 2) |]; [| (3, 2); (2, 2) |] |]

(* Holds the (bridge, ext_out bit) that starts each eTPU, and the one that selects its port. Both
   are set by rtl/br_brick.sv (lines 19 to 22 and 120 to 121) and listed in docs/brick_model.md
   section 5.1. docs/architecture.md does not give their bits. *)
let etpu_start = [| (0, 0); (0, 2); (3, 0); (3, 2) |]
let etpu_sel = [| (0, 1); (0, 3); (3, 1); (3, 3) |]

(* Holds the job parameters, which every eTPU shares as the ETPU_* parameters of rtl/br_brick.sv set
   them. Addresses are SRAM words of the bridge that runs the job. *)
type job = { base : int; stream_addr : int; stream_count : int; result_addr : int }

(* Holds the job of rtl/br_brick.sv and of EtpuJob::default in the Rust model. *)
let default_job = { base = 0; stream_addr = 2; stream_count = 2; result_addr = 4 }

(* Holds a client with no request, which every client without a request presents. *)
let idle = { Bridge.valid = gnd; write = gnd; addr = zero 6; wdata = zero 16 }

(* Builds the brick over the inputs [i], with every eTPU running [job]. *)
let create ~job (i : Signal.t I.t) : Signal.t O.t =
  let clock = i.I.clock and clear = i.I.clear in
  let ext_slice b = select i.I.ext_in ((8 * b) + 7) (8 * b) in
  let grant = Array.init bridges (fun _ -> Array.init Bridge.clients (fun _ -> wire 1)) in
  let rsp_valid = Array.init bridges (fun _ -> Array.init Bridge.clients (fun _ -> wire 1)) in
  let rsp_data = Array.init bridges (fun _ -> wire 16) in
  let serial_busy = Array.init bridges (fun _ -> wire 1) in
  let serial_rsp_bit = Array.init bridges (fun _ -> wire 1) in
  let mem_grant = wire 1 and mem_rsp_valid = wire 1 and mem_rsp_data = wire 16 in
  let fabrics =
    Array.init bridges (fun b ->
        Efpga.create ~clock ~clear ~ext_in:(ext_slice b)
          ~int_in:(concat_msb [ serial_rsp_bit.(b); serial_busy.(b) ])
          ~cfg_shift:(bit i.I.cfg_shift b) ~cfg_in:(bit i.I.cfg_in b)
          ~cfg_update:(bit i.I.cfg_update b))
  in
  let serials =
    Array.init bridges (fun b ->
        let fabric = fabrics.(b) in
        Serial.create ~clock ~clear
          ~bit_in:(bit fabric.Efpga.int_out 0)
          ~shift:(bit fabric.Efpga.int_out 1)
          ~go:(bit fabric.Efpga.int_out 2)
          ~granted:grant.(b).(efpga_client)
          ~rsp_valid:rsp_valid.(b).(efpga_client)
          ~rsp_data:rsp_data.(b))
  in
  Array.iteri
    (fun b (s : Serial.t) ->
      serial_busy.(b) <== s.Serial.busy;
      serial_rsp_bit.(b) <== s.Serial.rsp_bit)
    serials;
  let core =
    Pipeline.core ~slices:8 ~memory:true
      {
        Pipeline.clock;
        clear;
        pins_in = i.I.pins_in;
        load_en = i.I.load_en;
        load_addr = i.I.load_addr;
        load_data = i.I.load_data;
        mem_grant;
        mem_rsp_valid;
        mem_rsp_data;
      }
  in
  let {
    Pipeline.pc;
    pins_out;
    halted;
    trap_pc;
    trap_word;
    mem_req;
    mem_write;
    mem_bridge;
    mem_sram_addr;
    mem_wdata;
    ev_out_v;
    ev_out;
    ev_mem_v;
    ev_mem_st;
    ev_mem_addr;
    ev_mem_value;
  } =
    core
  in
  let port_in (bridge, client) =
    {
      Etpu.granted = grant.(bridge).(client);
      rsp_valid = rsp_valid.(bridge).(client);
      rsp_data = rsp_data.(bridge);
    }
  in
  let etpu_job =
    {
      Etpu.base = of_int ~width:6 job.base;
      stream_addr = of_int ~width:6 job.stream_addr;
      stream_count = of_int ~width:6 job.stream_count;
      result_addr = of_int ~width:6 job.result_addr;
    }
  in
  let etpu_out =
    Array.init etpus (fun k ->
        let start_bridge, start_bit = etpu_start.(k) in
        let sel_bridge, sel_bit = etpu_sel.(k) in
        Etpu.create ~clock ~clear
          ~start:(bit fabrics.(start_bridge).Efpga.ext_out start_bit)
          ~sel:(bit fabrics.(sel_bridge).Efpga.ext_out sel_bit)
          ~job:etpu_job
          ~a:(port_in etpu_ports.(k).(0))
          ~b:(port_in etpu_ports.(k).(1)))
  in
  (* The request on arbiter client [client] of bridge [bridge] is that of the eTPU port wired to
     it, or idle when no port is wired there. *)
  let port_request ~bridge ~client =
    let ports = List.concat (List.init etpus (fun k -> [ (k, 0); (k, 1) ])) in
    List.fold_left
      (fun request (k, p) ->
        if etpu_ports.(k).(p) = (bridge, client) then etpu_out.(k).Etpu.requests.(p) else request)
      idle ports
  in
  let cpu_request b =
    {
      Bridge.valid = mem_req &: (mem_bridge ==:. b);
      write = mem_write;
      addr = mem_sram_addr;
      wdata = mem_wdata;
    }
  in
  let bridge =
    Array.init bridges (fun b ->
        Bridge.create ~bridge:b ~clock ~clear
          ~requests:
            [|
              cpu_request b;
              port_request ~bridge:b ~client:1;
              port_request ~bridge:b ~client:2;
              serials.(b).Serial.request;
            |])
  in
  Array.iteri
    (fun b (br : Bridge.t) ->
      Array.iteri (fun c wire_grant -> wire_grant <== br.Bridge.grant.(c)) grant.(b);
      Array.iteri (fun c wire_valid -> wire_valid <== br.Bridge.rsp_valid.(c)) rsp_valid.(b);
      rsp_data.(b) <== br.Bridge.rsp_data)
    bridge;
  let on_bridge per_bridge = mux mem_bridge (List.init bridges per_bridge) in
  mem_grant <== on_bridge (fun b -> grant.(b).(cpu_client));
  mem_rsp_valid <== on_bridge (fun b -> rsp_valid.(b).(cpu_client));
  mem_rsp_data <== on_bridge (fun b -> rsp_data.(b));
  {
    O.pc;
    pins_out;
    halted;
    trap_pc;
    trap_word;
    ev_out_v;
    ev_out;
    ev_mem_v;
    ev_mem_st;
    ev_mem_addr;
    ev_mem_value;
    ext_out = concat_lsb (Array.to_list (Array.map (fun f -> f.Efpga.ext_out) fabrics));
    etpu_busy = concat_lsb (Array.to_list (Array.map (fun e -> e.Etpu.busy) etpu_out));
    etpu_done = concat_lsb (Array.to_list (Array.map (fun e -> e.Etpu.finished) etpu_out));
  }
