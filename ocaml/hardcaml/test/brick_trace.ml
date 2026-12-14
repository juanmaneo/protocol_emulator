(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Replays the canonical RTL bench's edge+1 trace through the public brick netlist.
   Links have no Hardcaml port. Inactive RTL lanes must be zero, not ignored. *)
open Hardcaml

module I = Pe_hardcaml.Ports.Brick.I
module O = Pe_hardcaml.Ports.Brick.O
module Sim = Cyclesim.With_interface (I) (O)
module Isa = Protocol_emulator.Isa
module Efpga = Pe_hardcaml.Efpga

let fields =
  [| ("cycle", 0); ("rst_n", 1); ("pins_in", 8); ("imem_we", 1);
     ("imem_addr", 6); ("imem_data", 16); ("ext_in", 32); ("cfg_shift", 4);
     ("cfg_in", 4); ("cfg_update", 4); ("pins_out", 8); ("pc", 6);
     ("trap", 1); ("trap_pc", 6); ("trap_word", 16); ("links", 8);
     ("ext_out", 32); ("etpu_busy", 4); ("etpu_done", 4) |]

let refuse message = failwith message
let split text = String.split_on_char ' ' text |> List.filter (( <> ) "") |> Array.of_list

let validate_row cycle text =
  let row = split text in
  if Array.length row <> Array.length fields then
    refuse (Printf.sprintf "cycle %d: expected 19 fields, got %d" cycle (Array.length row));
  if row.(0) <> string_of_int cycle then
    refuse (Printf.sprintf "cycle %d: noncontiguous cycle %S" cycle row.(0));
  Array.iteri
    (fun index (name, width) ->
      if index > 0 then begin
        let value = row.(index) in
        if String.length value <> width then
          refuse (Printf.sprintf "cycle %d field %s: expected width %d" cycle name width);
        if not (String.for_all (function '0' | '1' | 'x' | 'z' -> true | _ -> false) value) then
          refuse (Printf.sprintf "cycle %d field %s: invalid bits %S" cycle name value)
      end)
    fields;
  row

let known cycle row index =
  let value = row.(index) in
  if not (String.for_all (function '0' | '1' -> true | _ -> false) value) then
    refuse (Printf.sprintf "cycle %d field %s: RTL unknown %s (two-state replay refused)"
              cycle (fst fields.(index)) value);
  Bits.of_int ~width:(String.length value) (int_of_string ("0b" ^ value))

let lane_zero cycle row index low_width =
  let value = known cycle row index in
  if Bits.to_int value lsr low_width <> 0 then
    refuse (Printf.sprintf "cycle %d field %s: inactive RTL lanes are nonzero"
              cycle (fst fields.(index)));
  Bits.select value (low_width - 1) 0

let replay ~stress path =
  let sim = Sim.create ~config:Cyclesim.Config.trace_all
      (Pe_hardcaml.Brick.create ~job:Pe_hardcaml.Brick.default_job) in
  let inputs = Cyclesim.inputs sim and outputs = Cyclesim.outputs sim in
  let done_cycles = ref 0 and busy_cycles = ref 0 and serial_cycles = ref 0 in
  let trapped = ref false and pin_changes = ref 0 and last_pins = ref 0 in
  In_channel.with_open_text path (fun channel ->
      let rec loop cycle =
        match input_line channel with
        | exception End_of_file -> refuse (Printf.sprintf "cycle %d: missing END marker" cycle)
        | "END" ->
            if cycle = 1 then refuse "empty trace";
            if In_channel.input_line channel <> None then refuse "data after END marker";
            if stress then begin
              if !done_cycles < 8 || !busy_cycles = 0 || !serial_cycles = 0
                 || not !trapped || !pin_changes < 2 then
                refuse (Printf.sprintf "insufficient stress activity: done=%d busy=%d serial=%d trap=%b outputs=%d"
                          !done_cycles !busy_cycles !serial_cycles !trapped !pin_changes);
              Printf.printf "ACTIVITY done=%d busy=%d serial=%d trap=%b outputs=%d\n"
                !done_cycles !busy_cycles !serial_cycles !trapped !pin_changes
            end;
            Printf.printf "PASS replay %s: %d cycles, 8 public fields per cycle\n" path (cycle - 1)
        | text ->
            let row = validate_row cycle text in
            inputs.I.clear := Bits.(~: (known cycle row 1));
            inputs.I.pins_in := known cycle row 2;
            inputs.I.load_en := known cycle row 3;
            inputs.I.load_addr := known cycle row 4;
            inputs.I.load_data := known cycle row 5;
            inputs.I.ext_in := lane_zero cycle row 6 8;
            inputs.I.cfg_shift := lane_zero cycle row 7 1;
            inputs.I.cfg_in := lane_zero cycle row 8 1;
            inputs.I.cfg_update := lane_zero cycle row 9 1;
            Cyclesim.cycle sim;
            let compare index actual =
              let expected = known cycle row index in
              let got = Bits.uresize !actual (snd fields.(index)) in
              if not (Bits.equal expected got) then
                refuse (Printf.sprintf "cycle %d field %s: RTL=%s Hardcaml=%s"
                          cycle (fst fields.(index)) row.(index) (Bits.to_bstr got))
            in
            compare 10 outputs.O.pins_out;
            compare 11 outputs.O.pc;
            compare 12 outputs.O.halted;
            compare 13 outputs.O.trap_pc;
            compare 14 outputs.O.trap_word;
            compare 16 outputs.O.ext_out;
            compare 17 outputs.O.etpu_busy;
            compare 18 outputs.O.etpu_done;
            if Bits.to_bool !(outputs.O.etpu_done) then incr done_cycles;
            if Bits.to_bool !(outputs.O.etpu_busy) then incr busy_cycles;
            if Bits.to_int !(outputs.O.ext_out) land 4 <> 0 then incr serial_cycles;
            if Bits.to_bool !(outputs.O.halted) then trapped := true;
            let pins = Bits.to_int !(outputs.O.pins_out) in
            if pins <> !last_pins then incr pin_changes;
            last_pins := pins;
            loop (cycle + 1)
      in
      loop 1)

(* Each seed initializes every register and every SRAM word subsequently read.
   The RTL SRAM is deliberately not zero-filled to match the two-state model. *)
let stimulus seed path =
  let random = Random.State.make [| seed |] in
  let draw limit = Random.State.int random limit in
  let pick values = values.(draw (Array.length values)) in
  let program = Array.make Isa.imem_words Isa.nop_word in
  for reg = 0 to 7 do
    program.(reg) <- Isa.encode (Isa.Ldi { reg; imm = 1 + draw 255 });
    program.(8 + reg) <- 0xF800 lor (reg lsl 8) lor reg
  done;
  for addr = 16 to 62 do
    let reg = draw 8 in
    program.(addr) <-
      match draw 5 with
      | 0 -> 0xF000 lor (reg lsl 8) lor (draw 8)
      | 1 -> 0xF800 lor (reg lsl 8) lor (draw 8)
      | 2 -> Isa.encode (Isa.Out { reg })
      | 3 -> Isa.encode (Isa.In { reg })
      | _ -> Isa.encode (Isa.Alu { op = pick Isa.alu_ops; src = pick Isa.srcs;
                                  dst = pick Isa.dsts; a = reg; b = draw 8 })
  done;
  program.(60) <- 0xF97F;
  program.(61) <- 0xF120;
  program.(62) <- Isa.encode (Isa.Out { reg = 1 });
  program.(63) <- Isa.encode (Isa.Jmp { cond = Isa.Always; pin = 0; addr = 16 });
  let config = Efpga.empty_config () in
  Efpga.route_ext config ~output:0 ~line:4;
  Efpga.route_ext config ~output:1 ~line:14;
  Efpga.route_ext config ~output:2 ~line:13;
  Efpga.route_int config ~output:0 ~line:1;
  Efpga.route_int config ~output:1 ~line:2;
  Efpga.route_int config ~output:2 ~line:3;
  Efpga.set_lut config ~lut:0 ~truth:0x6666 ~inputs:[| 5; 6; 0; 0 |] ~registered:true;
  Efpga.route_ext config ~output:7 ~line:9;
  Out_channel.with_open_text path (fun channel ->
      let emit ?(reset = false) ?(load = false) ?(addr = 0) ?(word = 0)
          ?(ext = 0) ?(shift = false) ?(bit = false) ?(update = false) () =
        let values = [ (Bool.to_int (not reset), 1); (draw 256, 8);
                       (Bool.to_int load, 1); (addr, 6); (word, 16); (ext, 32);
                       (Bool.to_int shift, 4); (Bool.to_int bit, 4);
                       (Bool.to_int update, 4) ] in
        output_string channel
          (String.concat " " (List.map (fun (value, width) ->
               Bits.to_bstr (Bits.of_int ~width value)) values) ^ "\n")
      in
      let clocks ?(ext = 0) count = for _ = 1 to count do emit ~ext () done in
      let load words =
        for addr = 0 to 63 do
          let word = if addr < Array.length words then words.(addr) else Isa.nop_word in
          emit ~reset:true ~load:true ~addr ~word ()
        done
      in
      let configure () =
        for index = Efpga.cfg_bits - 1 downto 0 do
          emit ~shift:true ~bit:config.(index) ()
        done;
        emit ~update:true ()
      in
      emit ~reset:true (); emit ~reset:true ();
      load program;
      clocks 400;
      configure ();
      for command = 0 to 7 do
        let write = command mod 2 = 0 in
        let address = command / 2 in
        let data = 0x9000 lor draw 0x1000 in
        let serial = (Bool.to_int write lsl 22) lor (address lsl 16) lor data in
        for bit = 22 downto 0 do emit ~ext:(2 lor ((serial lsr bit) land 1)) () done;
        (* Start all three clients together, then hold start high past completion. *)
        emit ~ext:12 ();
        clocks ~ext:8 80;
        for _ = 1 to 16 do emit ~ext:10 () done;
        clocks 3
      done;
      (* Reset must preserve SRAM, while a trap must not freeze the fabric. *)
      load [| 0xF100; Isa.encode (Isa.Out { reg = 1 }); 0x8002 |];
      clocks 40;
      load [| 0x8E00 |];
      clocks 8;
      configure ();
      clocks ~ext:0x10 4;
      clocks ~ext:0x20 4;
      clocks ~ext:0x30 4;
      (* Writing the current fetch address must execute its old instruction once,
         then the new instruction after the jump refetches it. *)
      load [| Isa.encode (Isa.Ldi { reg = 1; imm = 0x11 });
              Isa.encode (Isa.Out { reg = 1 });
              Isa.encode (Isa.Jmp { cond = Isa.Always; pin = 0; addr = 0 }) |];
      emit ~load:true ~addr:0 ~word:(Isa.encode (Isa.Ldi { reg = 1; imm = 0x22 })) ();
      clocks 9;
      (* Initialize through the CPU, then align a serial read grant one edge before
         the CPU overwrites its address. The serial response must retain 0x0057;
         the following CPU load must output 0xCA. *)
      load [| Isa.encode (Isa.Ldi { reg = 1; imm = 0x57 }); 0xF900; 0x8002 |];
      clocks 20;
      load [| Isa.encode (Isa.Ldi { reg = 1; imm = 0xCA });
              Isa.encode (Isa.Dly { cycles = 197 }); 0xF900; 0xF200;
              Isa.encode (Isa.Out { reg = 2 }); 0x8005 |];
      configure ();
      for _ = 1 to 23 do emit ~ext:2 () done;
      emit ~ext:4 ();
      clocks 3;
      for _ = 1 to 16 do emit ~ext:2 () done);
  Printf.printf "PASS stimulus seed=%d %s\n" seed path

let () =
  try
    match Array.to_list Sys.argv with
    | [ _; "replay"; path ] -> replay ~stress:false path
    | [ _; "stress"; path ] -> replay ~stress:true path
    | [ _; "stimulus"; seed; path ] -> stimulus (int_of_string seed) path
    | _ -> refuse "usage: brick_trace (replay TRACE | stress TRACE | stimulus SEED OUTPUT)"
  with
  | Failure message | Sys_error message | Invalid_argument message ->
      Printf.eprintf "brick_trace: %s\n%!" message;
      exit 1
