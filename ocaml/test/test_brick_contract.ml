(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Protocol_emulator
open Isa
open Testkit

let mem_word ~store reg addr = 0xF000 lor (if store then 0x0800 else 0) lor (reg lsl 8) lor addr

let steps brick count =
  for _ = 1 to count do
    match Brick.step brick with
    | Ok () -> ()
    | Error trap -> fail "unexpected brick trap" (Cpu.string_of_trap trap)
  done

let brick_with program =
  let brick = Brick.create () in
  Brick.load brick (Array.map encode program);
  brick

(* Compute the ISA result arithmetically, independently of the nibble/brick ALUs. *)
let expected_alu op r s carry =
  match op with
  | Add | Adc ->
      let total = r + s + (if op = Adc && carry then 1 else 0) in
      (total land 0xFFFFFFFF, total > 0xFFFFFFFF)
  | Sub | Sbc ->
      let difference = r - s - (if op = Sbc && not carry then 1 else 0) in
      (difference land 0xFFFFFFFF, difference >= 0)
  | And -> (r land s, carry)
  | Or -> (r lor s, carry)
  | Xor -> (r lxor s, carry)
  | Andn -> (r land (0xFFFFFFFF lxor s), carry)

let alu_instructions () =
  let cases =
    [ (0xFFFFFFFF, 1, 0x80000001, false); (0, 0, 0, true);
      (0xCAFE1234, 0xFFFF000F, 0x7FFFFFFF, true) ]
  in
  List.iter
    (fun (a_value, b_value, q_value, carry) ->
      Array.iter
        (fun op ->
          Array.iter
            (fun src ->
              Array.iter
                (fun dst ->
                  let brick = Brick.create () in
                  Brick.set_word brick 0 a_value;
                  Brick.set_word brick 1 b_value;
                  Brick.set_word brick 2 q_value;
                  Brick.load brick
                    [| mem_word ~store:false 1 0; mem_word ~store:false 2 1;
                       mem_word ~store:false 3 2;
                       encode (Alu { op = Or; src = Za; dst = DstQ; a = 3; b = 0 });
                       encode (Alu { op = (if carry then Sub else Add); src = Zb;
                                     dst = DstNone; a = 0; b = 0 });
                       encode (Alu { op; src; dst; a = 1; b = 2 }) |];
                  steps brick 48;
                  let r, s =
                    match src with
                    | Aq -> (a_value, q_value)
                    | Ab -> (a_value, b_value)
                    | Zq -> (0, q_value)
                    | Zb -> (0, b_value)
                    | Za -> (0, a_value)
                  in
                  let f, expected_carry = expected_alu op r s carry in
                  let expected_reg, expected_q =
                    match dst with
                    | DstNone -> (b_value, q_value)
                    | DstQ -> (b_value, f)
                    | DstRam -> (f, q_value)
                    | DstRamShr -> (f / 2, q_value / 2)
                    | DstRamShl -> ((f * 2) land 0xFFFFFFFF, (q_value * 2) land 0xFFFFFFFF)
                  in
                  let label = Printf.sprintf "brick ALU word %04X A=%08X B=%08X Q=%08X C=%b"
                      (encode (Alu { op; src; dst; a = 1; b = 2 })) a_value b_value q_value carry in
                  let cpu = Brick.cpu brick in
                  check_int (label ^ ": register destination") ~expected:expected_reg (Brick_cpu.reg cpu 2);
                  check_int (label ^ ": Q destination") ~expected:expected_q (Brick_cpu.q cpu);
                  check (label ^ ": unshifted Z and arithmetic/preserved C")
                    (Brick_cpu.flags cpu = (f = 0, expected_carry));
                  check_int (label ^ ": source register preserved") ~expected:a_value (Brick_cpu.reg cpu 1);
                  check_int (label ^ ": CPU clock count includes memory stalls") ~expected:48
                    (Brick_cpu.cycles cpu))
                dsts)
            srcs)
        alu_ops)
    cases

let forwarding () =
  let brick = brick_with
      [| Ldi { reg = 1; imm = 5 };
         Alu { op = Add; src = Ab; dst = DstRam; a = 1; b = 1 };
         Out { reg = 1 } |] in
  steps brick 8;
  check_int "back-to-back LDI/ALU/OUT forwards each MEM result" ~expected:10 (Brick.pins_out brick)

let conditional_jumps () =
  let cases =
    [ (Always, 0, true); (Zero, 0, true); (Zero, 1, false);
      (Not_zero, 1, true); (Not_zero, 0, false);
      (Carry, 0xFFFFFFFF, true); (Carry, 1, false);
      (Not_carry, 1, true); (Not_carry, 0xFFFFFFFF, false);
      (Pin_high, 8, true); (Pin_high, 0, false);
      (Pin_low, 0, true); (Pin_low, 8, false) ]
  in
  List.iter
    (fun (cond, pins, taken) ->
      let brick = brick_with
          [| In { reg = 1 };
             Alu { op = Add; src = Ab; dst = DstNone; a = 1; b = 1 };
             Jmp { cond; pin = 3; addr = 6 };
             Ldi { reg = 2; imm = 0x22 }; Out { reg = 2 };
             Jmp { cond = Always; pin = 0; addr = 8 };
             Ldi { reg = 2; imm = 0x11 }; Out { reg = 2 };
             Jmp { cond = Always; pin = 0; addr = 8 } |] in
      Brick.set_pins_in brick pins;
      steps brick 32;
      check_int (Printf.sprintf "branch %04X pins=%08X selects expected path"
                   (encode (Jmp { cond; pin = 3; addr = 6 })) pins)
        ~expected:(if taken then 0x11 else 0x22) (Brick.pins_out brick))
    cases

let waits_and_delays () =
  List.iter
    (fun high ->
      let brick = brick_with
          [| Wait { high; pin = 2 }; In { reg = 2 }; Out { reg = 2 };
             Dly { cycles = 2 }; Ldi { reg = 3; imm = 9 } |] in
      Brick.set_pins_in brick (if high then 0 else 4);
      steps brick 8;
      check_int "WAIT retains the fetch PC while its pin does not match" ~expected:2 (Brick.pc brick);
      check_int "WAIT prevents younger IN/OUT" ~expected:0 (Brick.pins_out brick);
      let matching_pins = if high then 0x1000000A5 else 0x1000000A1 in
      Brick.set_pins_in brick matching_pins;
      steps brick 12;
      check_int "IN masks to 32 bits after WAIT releases" ~expected:(matching_pins land 0xFFFFFFFF)
        (Brick_cpu.reg (Brick.cpu brick) 2);
      check_int "OUT masks IN to the low byte" ~expected:(matching_pins land 0xFF) (Brick.pins_out brick);
      check_int "DLY resumes its younger instruction after its countdown" ~expected:9
        (Brick_cpu.reg (Brick.cpu brick) 3))
    [ true; false ];
  let brick = brick_with [| Dly { cycles = 0 }; Ldi { reg = 1; imm = 7 } |] in
  steps brick 6;
  check_int "DLY 0 completes without an extra stall" ~expected:7 (Brick_cpu.reg (Brick.cpu brick) 1)

let immediate_memory_load_priority () =
  (* Brick_cpu's production memory boundary also permits a zero-wait implementation. *)
  let reads = ref [] in
  let cpu = Brick_cpu.create (fun ~write ~addr ~wdata ->
      check "load does not become a write" (not write);
      check_int "read bus data is zero" ~expected:0 wdata;
      reads := addr :: !reads;
      Some 0x12345678) in
  Brick_cpu.load cpu [| encode (Ldi { reg = 1; imm = 7 }); mem_word ~store:false 1 3;
                       encode (Out { reg = 1 }) |];
  for _ = 1 to 8 do
    check "zero-wait memory program does not trap" (Brick_cpu.step cpu = Ok ())
  done;
  check "one read completes without being repeated" (!reads = [ 3 ]);
  check_int "load wins over an older in-flight write to the same register" ~expected:0x12345678
    (Brick_cpu.reg cpu 1);
  check_int "OUT observes the completed load rather than the older LDI" ~expected:0x78
    (Brick_cpu.pins_out cpu)

let trap_retirement () =
  List.iter
    (fun illegal ->
      let brick = Brick.create () in
      Brick.load brick [| encode (Ldi { reg = 1; imm = 6 }); encode (Out { reg = 1 });
                          encode (Ldi { reg = 3; imm = 9 }); illegal |];
      steps brick 5;
      let expected_trap = Error Cpu.{ trap_pc = 3; trap_word = illegal } in
      check "illegal core/reserved memory instruction returns its fetched PC and word"
        (Brick.step brick = expected_trap);
      check_int "older OUT retires before a trap" ~expected:6 (Brick.pins_out brick);
      check_int "older register write retires before a trap" ~expected:9 (Brick_cpu.reg (Brick.cpu brick) 3);
      let stopped_pc = Brick.pc brick and stopped_cycles = Brick_cpu.cycles (Brick.cpu brick) in
      check "halted CPU repeats the same typed trap" (Brick.step brick = expected_trap);
      check_int "halted CPU does not fetch" ~expected:stopped_pc (Brick.pc brick);
      check_int "halted CPU does not count another successful cycle" ~expected:stopped_cycles
        (Brick_cpu.cycles (Brick.cpu brick)))
    [ 0x8E00; 0xF080; 0xF880 ];
  rejects "brick rejects an oversized program" (fun () ->
      Brick.load (Brick.create ()) (Array.make 65 nop_word))

let invalid_word_addresses () =
  let brick = Brick.create () in
  Brick.set_word brick 0 0xDEADBEEF;
  List.iter
    (fun addr ->
      Brick.set_word brick addr 0x12345678;
      check_int "invalid word address reads zero" ~expected:0 (Brick.word brick addr))
    [ -1; 32; max_int ];
  check_int "invalid writes do not alias the first SRAM word" ~expected:0xDEADBEEF (Brick.word brick 0)

let configuration_errors () =
  let config = Brick_efpga.new_config () in
  List.iter
    (fun lut -> rejects "invalid LUT index" (fun () ->
         Brick_efpga.config_lut config lut ~truth:0 ~inputs:[| 0; 0; 0; 0 |] ~registered:false))
    [ -1; 4 ];
  List.iter
    (fun output -> rejects "invalid external output index" (fun () ->
         Brick_efpga.config_route_ext config output 0))
    [ -1; 8 ];
  List.iter
    (fun output -> rejects "invalid internal output index" (fun () ->
         Brick_efpga.config_route_int config output 0))
    [ -1; 3 ];
  List.iter
    (fun line ->
      rejects "invalid external source line" (fun () -> Brick_efpga.config_route_ext config 0 line);
      rejects "invalid internal source line" (fun () -> Brick_efpga.config_route_int config 0 line);
      rejects "invalid LUT source line" (fun () ->
          Brick_efpga.config_lut config 0 ~truth:0 ~inputs:[| line; 0; 0; 0 |] ~registered:false))
    [ -1; 16 ]

let serial_sram () =
  let brick = Brick.create () in
  let config = Brick_efpga.new_config () in
  Brick_efpga.config_route_ext config 1 13;
  Brick_efpga.config_route_ext config 2 14;
  Brick_efpga.config_route_int config 0 1;
  Brick_efpga.config_route_int config 1 2;
  Brick_efpga.config_route_int config 2 3;
  check "serial configuration loads" (Brick.load_config brick config = Ok ());
  let drive value = Brick.set_ext_in brick value; steps brick 1 in
  let busy () = Brick.ext_out brick land 2 <> 0 in
  let command ~write addr data =
    let word = (if write then 1 lsl 22 else 0) lor (addr lsl 16) lor data in
    for bit = 22 downto 0 do
      drive (2 lor ((word lsr bit) land 1))
    done;
    drive 4;
    check "GO starts one serial transaction" (busy ());
    (* Changing all command pins while busy must not change the accepted request. *)
    drive 7;
    check "serial request waits for its SRAM response" (busy ());
    for _ = 1 to 8 do drive 4 done;
    check "serial response completes even when GO remains high" (not (busy ()));
    let response = ref 0 in
    for _ = 1 to 16 do
      response := (!response lsl 1) lor ((Brick.ext_out brick lsr 2) land 1);
      drive 2
    done;
    !response
  in
  Brick.set_sram brick 63 0x1234;
  check_int "serial write response is the committed word" ~expected:0xBEEF
    (command ~write:true 63 0xBEEF);
  check_int "23-bit serial write reaches SRAM word 63" ~expected:0xBEEF (Brick.sram brick 63);
  check_int "serial read returns the SRAM word MSB first" ~expected:0xBEEF
    (command ~write:false 63 0x1234);
  check_int "serial read does not overwrite SRAM" ~expected:0xBEEF (Brick.sram brick 63)

let zero_length_job_after_trap () =
  let job = Brick_etpu.{ base = 63; stream_addr = 61; stream_count = 64; result_addr = 62 } in
  let brick = Brick.create ~job () in
  Brick.load brick [| 0x8E00 |];
  let config = Brick_efpga.new_config () in
  Brick_efpga.config_route_ext config 0 1;
  let expected_trap = Error Cpu.{ trap_pc = 0; trap_word = 0x8E00 } in
  check "configuration returns the first CPU trap" (Brick.load_config brick config = expected_trap);
  check_int "configuration still clocks all 176 bits and the update after trap" ~expected:177
    (Brick.cycles brick);
  Brick.set_sram brick 63 0x0101;
  Brick.set_sram brick 0 0x0202;
  Brick.set_sram brick 61 0x0101;
  List.iter (fun addr -> Brick.set_sram brick addr 0xFFFF) [ 62; 1 ];
  Brick.set_ext_in brick 1;
  check_int "configuration activates despite the CPU trap" ~expected:1 (Brick.ext_out brick);
  let pulses = ref 0 and active = ref false in
  for _ = 1 to 64 do
    check "peripherals advance while the original typed CPU trap is retained"
      (Brick.step brick = expected_trap);
    if Brick.etpu_busy brick then active := true;
    if Brick.etpu_done brick then incr pulses
  done;
  check "zero-count job still executes its load/read/writeback protocol" !active;
  check_int "held start produces exactly one completion" ~expected:1 !pulses;
  List.iter (fun addr -> check_int "masked zero-count job writes zero, wrapping at word 63"
                           ~expected:0 (Brick.sram brick addr)) [ 62; 63; 0; 1 ];
  check_int "zero-count job preserves the unused stream word" ~expected:0x0101 (Brick.sram brick 61)

let repeated_grants_while_waiting () =
  let port = Brick_port.create () in
  let access () = Brick_port.access port ~write:false ~addr:31 ~wdata:0 in
  Brick_port.begin_cycle port None;
  check "read starts pending" (access () = None);
  check "low half is requested first"
    (Brick_port.request port = Some Brick_bridge.{ write = false; addr = 62; wdata = 0 });
  Brick_port.grant port true;
  Brick_port.grant port true;
  Brick_port.begin_cycle port None;
  check "repeated low grant cannot manufacture a response" (access () = None);
  check "waiting for a response issues no new request" (Brick_port.request port = None);
  Brick_port.begin_cycle port (Some 0x5678);
  check "low response waits for the high half" (access () = None);
  check "high half uses the next SRAM word"
    (Brick_port.request port = Some Brick_bridge.{ write = false; addr = 63; wdata = 0 });
  Brick_port.grant port false;
  Brick_port.begin_cycle port None;
  check "ungranted high request remains pending" (access () = None);
  check "ungranted high request is retried unchanged"
    (Brick_port.request port = Some Brick_bridge.{ write = false; addr = 63; wdata = 0 });
  Brick_port.grant port true;
  Brick_port.grant port true;
  Brick_port.begin_cycle port None;
  check "repeated high grant still waits for the response" (access () = None);
  Brick_port.begin_cycle port (Some 0x1234);
  check "only the actual high response completes the little-endian word" (access () = Some 0x12345678)

let () = run
    [ ("32-bit brick ALU sources, destinations and flags", alu_instructions);
      ("brick pipeline forwarding", forwarding);
      ("brick conditional jump outcomes", conditional_jumps);
      ("brick WAIT, IN, OUT and DLY timing", waits_and_delays);
      ("zero-wait memory load writeback priority", immediate_memory_load_priority);
      ("typed precise CPU traps and retirement", trap_retirement);
      ("invalid CPU word addresses do not alias", invalid_word_addresses);
      ("public fabric configuration rejects invalid fields", configuration_errors);
      ("serial fabric SRAM read/write and busy protocol", serial_sram);
      ("zero-count eTPU completes despite a halted CPU", zero_length_job_after_trap);
      ("CPU SRAM adapter tolerates repeated grants", repeated_grants_while_waiting) ]
