(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Exercises pre-edge SRAM semantics through the bridge's production request/response API. *)
open Hardcaml
open Testkit

module Bridge = Pe_hardcaml.Bridge

let create () =
  let clock = Signal.input "clock" 1 and clear = Signal.input "clear" 1 in
  let requests = Array.init Bridge.clients (fun client ->
      let input field width = Signal.input (Printf.sprintf "%s_%d" field client) width in
      { Bridge.valid = input "valid" 1; write = input "write" 1;
        addr = input "addr" 6; wdata = input "wdata" 16 }) in
  let bridge = Bridge.create ~clock ~clear ~requests in
  let outputs = Signal.output "rsp_data" bridge.Bridge.rsp_data ::
    List.concat (List.init Bridge.clients (fun client ->
        [ Signal.output (Printf.sprintf "grant_%d" client) bridge.Bridge.grant.(client);
          Signal.output (Printf.sprintf "rsp_valid_%d" client) bridge.Bridge.rsp_valid.(client) ])) in
  let sim = Cyclesim.create (Circuit.create_exn ~name:"bridge_old_state" outputs) in
  Cyclesim.in_port sim "clear" := Bits.vdd;
  Cyclesim.cycle sim;
  Cyclesim.in_port sim "clear" := Bits.gnd;
  sim

let idle sim =
  for client = 0 to Bridge.clients - 1 do
    Cyclesim.in_port sim (Printf.sprintf "valid_%d" client) := Bits.gnd
  done

let request sim ~client ~write ~addr ~data =
  idle sim;
  let set field value = Cyclesim.in_port sim (Printf.sprintf "%s_%d" field client) := value in
  set "valid" Bits.vdd;
  set "write" (Bits.of_bool write);
  set "addr" (Bits.of_int ~width:6 addr);
  set "wdata" (Bits.of_int ~width:16 data);
  Cyclesim.cycle sim

let response sim name ~client ~data =
  for owner = 0 to Bridge.clients - 1 do
    check_int (Printf.sprintf "%s: response owner %d" name owner)
      ~expected:(Bool.to_int (owner = client))
      (Bits.to_int !(Cyclesim.out_port sim (Printf.sprintf "rsp_valid_%d" owner)))
  done;
  check_int (name ^ ": captured response data") ~expected:data
    (Bits.to_int !(Cyclesim.out_port sim "rsp_data"))

let drain sim =
  idle sim;
  Cyclesim.cycle sim;
  Cyclesim.cycle sim

let reads_survive_a_later_overwrite () =
  for reader = 0 to Bridge.clients - 1 do
    for writer = 0 to Bridge.clients - 1 do
      if reader <> writer then
        List.iter (fun addr ->
            let sim = create () in
            let name = Printf.sprintf "reader %d writer %d address %d" reader writer addr in
            request sim ~client:writer ~write:true ~addr ~data:0x1357;
            drain sim;
            request sim ~client:reader ~write:false ~addr ~data:0;
            (* The next grant overwrites the same word on the read's response edge. *)
            request sim ~client:writer ~write:true ~addr ~data:0xCAFE;
            response sim (name ^ ": old read survives overwrite") ~client:reader ~data:0x1357;
            idle sim;
            Cyclesim.cycle sim;
            response sim (name ^ ": write-through response") ~client:writer ~data:0xCAFE;
            request sim ~client:reader ~write:false ~addr ~data:0;
            idle sim;
            Cyclesim.cycle sim;
            response sim (name ^ ": later read sees new word") ~client:reader ~data:0xCAFE)
          [ 0; 31; 63 ]
    done
  done

let write_response_uses_granted_data () =
  let sim = create () in
  request sim ~client:0 ~write:true ~addr:5 ~data:0x2468;
  request sim ~client:1 ~write:true ~addr:5 ~data:0xBEEF;
  response sim "first write is not replaced by the next client's data" ~client:0 ~data:0x2468;
  idle sim;
  Cyclesim.cycle sim;
  response sim "second write follows with its own data" ~client:1 ~data:0xBEEF

let reset_cancels_responses_but_keeps_sram () =
  let sim = create () in
  request sim ~client:0 ~write:true ~addr:63 ~data:0xABCD;
  drain sim;
  request sim ~client:1 ~write:false ~addr:63 ~data:0;
  Cyclesim.in_port sim "clear" := Bits.vdd;
  (* A pending write during clear must neither grant nor alter the retained word. *)
  request sim ~client:2 ~write:true ~addr:63 ~data:0x1234;
  for client = 0 to Bridge.clients - 1 do
    List.iter (fun field ->
        check_int (Printf.sprintf "reset cancels %s for client %d" field client) ~expected:0
          (Bits.to_int !(Cyclesim.out_port sim (Printf.sprintf "%s_%d" field client))))
      [ "grant"; "rsp_valid" ]
  done;
  Cyclesim.in_port sim "clear" := Bits.gnd;
  request sim ~client:1 ~write:false ~addr:63 ~data:0;
  idle sim;
  Cyclesim.cycle sim;
  response sim "reset retains SRAM and rejects the reset-time write" ~client:1 ~data:0xABCD

let () =
  run [
    ("granted read survives later overwrite for all client pairs", reads_survive_a_later_overwrite);
    ("write response captures granted data", write_response_uses_granted_data);
    ("reset cancels responses but keeps SRAM", reset_cancels_responses_but_keeps_sram);
  ]
