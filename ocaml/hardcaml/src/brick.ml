(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds the proposed brick: a 32-bit CPU, one shared SRAM, one eFPGA and one single-client eTPU.
   Caches and the physical I/O ring are not modelled here. Every block observes pre-edge values and
   clocks together. *)

open Hardcaml
open Signal

module I = Ports.Brick.I
module O = Ports.Brick.O

let cpu_client = 0
let etpu_client = 1
let efpga_client = 2

type job = { base : int; stream_addr : int; stream_count : int; result_addr : int }

let default_job = { base = 0; stream_addr = 2; stream_count = 2; result_addr = 4 }


let create ~job (i : Signal.t I.t) : Signal.t O.t =
  let clock = i.I.clock and clear = i.I.clear in
  let grant = Array.init Bridge.clients (fun _ -> wire 1) in
  let rsp_valid = Array.init Bridge.clients (fun _ -> wire 1) in
  let rsp_data = wire 16 in
  let serial_busy = wire 1 and serial_rsp_bit = wire 1 in
  let mem_grant = wire 1 and mem_rsp_valid = wire 1 and mem_rsp_data = wire 16 in
  let fabric =
    Efpga.create ~clock ~clear ~ext_in:i.I.ext_in
      ~int_in:(concat_msb [ serial_rsp_bit; serial_busy ])
      ~cfg_shift:i.I.cfg_shift ~cfg_in:i.I.cfg_in ~cfg_update:i.I.cfg_update
  in
  let serial =
    Serial.create ~clock ~clear ~bit_in:(bit fabric.Efpga.int_out 0)
      ~shift:(bit fabric.Efpga.int_out 1) ~go:(bit fabric.Efpga.int_out 2)
      ~granted:grant.(efpga_client) ~rsp_valid:rsp_valid.(efpga_client) ~rsp_data
  in
  serial_busy <== serial.Serial.busy;
  serial_rsp_bit <== serial.Serial.rsp_bit;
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
  let etpu_job =
    {
      Etpu.base = of_int ~width:6 job.base;
      stream_addr = of_int ~width:6 job.stream_addr;
      stream_count = of_int ~width:6 job.stream_count;
      result_addr = of_int ~width:6 job.result_addr;
    }
  in
  let etpu =
    Etpu.create ~clock ~clear ~start:(bit fabric.Efpga.ext_out 0) ~job:etpu_job
      ~input:
        {
          Etpu.granted = grant.(etpu_client);
          rsp_valid = rsp_valid.(etpu_client);
          rsp_data;
        }
  in
  let cpu_request =
    {
      Bridge.valid = core.Pipeline.mem_req;
      write = core.Pipeline.mem_write;
      addr = core.Pipeline.mem_sram_addr;
      wdata = core.Pipeline.mem_wdata;
    }
  in
  let arbiter =
    Bridge.create ~clock ~clear ~requests:[| cpu_request; etpu.Etpu.request; serial.Serial.request |]
  in
  Array.iteri (fun client signal -> signal <== arbiter.Bridge.grant.(client)) grant;
  Array.iteri (fun client signal -> signal <== arbiter.Bridge.rsp_valid.(client)) rsp_valid;
  rsp_data <== arbiter.Bridge.rsp_data;
  mem_grant <== grant.(cpu_client);
  mem_rsp_valid <== rsp_valid.(cpu_client);
  mem_rsp_data <== rsp_data;
  {
    O.pc = core.Pipeline.pc;
    pins_out = core.Pipeline.pins_out;
    halted = core.Pipeline.halted;
    trap_pc = core.Pipeline.trap_pc;
    trap_word = core.Pipeline.trap_word;
    ev_out_v = core.Pipeline.ev_out_v;
    ev_out = core.Pipeline.ev_out;
    ev_mem_v = core.Pipeline.ev_mem_v;
    ev_mem_st = core.Pipeline.ev_mem_st;
    ev_mem_addr = core.Pipeline.ev_mem_addr;
    ev_mem_value = core.Pipeline.ev_mem_value;
    ext_out = fabric.Efpga.ext_out;
    etpu_busy = etpu.Etpu.busy;
    etpu_done = etpu.Etpu.finished;
  }
