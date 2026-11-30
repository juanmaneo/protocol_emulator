(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models the five-stage pipelined CPU: IF, ID, EX, MEM and WB. One [step] is one clock cycle.
   It mirrors src/cpu.rs, and docs/isa.md states the latch and timing rules. *)

open Isa

(* Records where an illegal instruction trapped, so the message can name the address and the
   word. *)
type trap = { trap_pc : int; trap_word : int }

(* The fetch address travels with the word, so a trap in EX can name where the word came from. *)
type fetched = { fetch_pc : int; fetch_word : int }

(* Holds an instruction between ID and EX. A word that failed to decode stays as [Error word],
   so it traps only if it reaches EX. *)
type decoded = { dec_pc : int; dec_instr : (instr, int) result }

(* Splits the result by stage: OUT drives the pins in MEM, and a register write waits for WB. *)
type pending = { wb : (int * int) option; pin_out : int option }

(* Stall and Taken change how the next cycle's latches are filled, so step matches on them. *)
type exec = Done of pending | Stall | Taken of int

(* Describes an instruction that writes neither a register nor the output pins, so a bubble and
   a NOP can share one value. *)
let no_effect = { wb = None; pin_out = None }

(* The mutable fields are the hardware registers, so step updates them in place, as a clock edge
   does. *)
type t = {
  imem : int array;
  mutable pc : int;
  dp : Slice.t;
  mutable z : bool;
  mutable c : bool;
  mutable pins_in : int;
  mutable pins_out : int;
  mutable if_id : fetched option;
  mutable id_ex : decoded option;
  mutable ex_mem : pending option;
  mutable mem_wb : (int * int) option;
  (* Kept across cycles, because a DLY stalls EX for several cycles and needs its count between
     them. *)
  mutable delay_left : int option;
  (* A trapping cycle is not counted, because the trace stops before it. *)
  mutable cycles : int;
  mutable trap : trap option;
}

(* Creates a reset machine of [slices] slices. Instruction memory starts full of NOP, so a
   program shorter than 64 words runs into harmless NOPs. *)
let create slices =
  {
    imem = Array.make imem_words nop_word;
    pc = 0;
    dp = Slice.create slices;
    z = false;
    c = false;
    pins_in = 0;
    pins_out = 0;
    if_id = None;
    id_ex = None;
    ex_mem = None;
    mem_wb = None;
    delay_left = None;
    cycles = 0;
    trap = None;
  }

(* Replaces instruction memory with [words] and fills the rest with NOP. The fill is needed
   because the PC wraps after 63, so the CPU keeps fetching past the last word of the program. *)
let load cpu words =
  let n = Array.length words in
  (* bisect cannot record a point in a raising expression; the test suite checks this path. *)
  if n > imem_words then (invalid_arg "program too long" [@coverage off]);
  Array.fill cpu.imem 0 imem_words nop_word;
  Array.blit words 0 cpu.imem 0 n

(* The caller owns the input pins, so the value holds until the next call. *)
let set_pins_in cpu pins = cpu.pins_in <- pins

(* Reads the latch, not the instruction in MEM, because the pins hold between OUTs. *)
let pins_out cpu = cpu.pins_out

(* The trace reports the next fetch address, which is not the instruction in EX. *)
let pc cpu = cpu.pc

(* Returns the number of completed cycles. *)
let cycles cpu = cpu.cycles

(* Returns register [reg_index] as one word. A write still waiting in the WB latch is not visible
   yet, because the register file changes at the start of the next cycle. *)
let reg cpu reg_index = Slice.read_reg cpu.dp reg_index

(* Returns Q as one word. Q is updated in EX and never forwarded, so it is current as soon as the
   instruction that wrote it leaves EX. *)
let q cpu = Slice.q cpu.dp

(* Returns the (Z, C) pair. Like Q, the flags change in EX and are never forwarded. *)
let flags cpu = (cpu.z, cpu.c)

(* Formats [trap] with the shared trap message, so the text is the same in every model. *)
let string_of_trap { trap_pc; trap_word } = Isa.trap_message ~pc:trap_pc ~word:trap_word

(* WAIT and JMP both sample a pin, so the bit test is written once here. *)
let pin_level cpu pin = (cpu.pins_in lsr pin) land 1 = 1

(* Evaluates a JMP condition against the current flags and input pins. [pin] only matters for the
   two pin conditions. *)
let condition cpu cond pin =
  match cond with
  | Always -> true
  | Zero -> cpu.z
  | Not_zero -> not cpu.z
  | Carry -> cpu.c
  | Not_carry -> not cpu.c
  | Pin_high -> pin_level cpu pin
  | Pin_low -> not (pin_level cpu pin)

(* Reads an operand in EX. The instruction in MEM is forwarded when it writes [reg_index], because
   its result reaches the register file only in its WB cycle, which comes after this one.
   Otherwise the register file is read, and it already holds this cycle's WB write. *)
let operand cpu reg_index ex_mem =
  match ex_mem with
  | Some { wb = Some (r, value); _ } when r = reg_index -> value
  | _ -> Slice.read_reg cpu.dp reg_index

(* Runs an ALU word in EX and returns its register write for MEM and WB. Q, Z and C change here,
   as docs/isa.md section 4.1 requires, so later instructions see them without forwarding. *)
let exec_alu cpu op src dst a b ex_mem =
  let r, s =
    match src with
    | Aq -> (operand cpu a ex_mem, Slice.q cpu.dp)
    | Ab -> (operand cpu a ex_mem, operand cpu b ex_mem)
    | Zq -> (0, Slice.q cpu.dp)
    | Zb -> (0, operand cpu b ex_mem)
    | Za -> (0, operand cpu a ex_mem)
  in
  let carry_in =
    match op with Adc | Sbc -> cpu.c | Sub -> true | Add | And | Or | Xor | Andn -> false
  in
  let out = Slice.alu cpu.dp op r s carry_in in
  let f = out.Slice.f in
  cpu.z <- f = 0;
  Option.iter (fun carry -> cpu.c <- carry) out.Slice.carry;
  (* Shifts Q and F by the same amount, so the two stay aligned for RamShr and RamShl. *)
  let shifted shift =
    Slice.set_q cpu.dp (shift cpu.dp (Slice.q cpu.dp));
    Some (b, shift cpu.dp f)
  in
  let wb =
    match dst with
    | DstNone -> None
    | DstQ ->
        Slice.set_q cpu.dp f;
        None
    | DstRam -> Some (b, f)
    | DstRamShr -> shifted Slice.shift_right
    | DstRamShl -> shifted Slice.shift_left
  in
  { wb; pin_out = None }

(* Executes the instruction in EX and returns how it leaves EX, or the trap if the word is illegal.
   The word is checked here rather than in ID, because an illegal word traps only when it reaches
   EX. *)
let execute cpu decoded ex_mem : (exec, trap) result =
  match decoded.dec_instr with
  | Error word -> Error { trap_pc = decoded.dec_pc; trap_word = word }
  | Ok instr ->
      let mask = Slice.mask cpu.dp in
      Ok
        (match instr with
        | Alu { op; src; dst; a; b } -> Done (exec_alu cpu op src dst a b ex_mem)
        | Jmp { cond; pin; addr } ->
            if condition cpu cond pin then Taken addr else Done no_effect
        | Out { reg } ->
            Done
              { wb = None; pin_out = Some (operand cpu reg ex_mem land 0xFF) }
        | In { reg } ->
            Done
              { wb = Some (reg, cpu.pins_in land mask); pin_out = None }
        | Wait { high; pin } ->
            if pin_level cpu pin = high then Done no_effect else Stall
        | Ldi { reg; imm } ->
            Done { wb = Some (reg, imm land mask); pin_out = None }
        | Dly { cycles = count } ->
            (* A DLY n holds EX for n+1 cycles, so n of them stall and the last one completes.
               delay_left counts the stalls still owed. *)
            let left = Option.value cpu.delay_left ~default:count in
            if left = 0 then begin
              cpu.delay_left <- None;
              Done no_effect
            end
            else begin
              cpu.delay_left <- Some (left - 1);
              Stall
            end
        | Nop -> Done no_effect)

(* Writes the register result waiting in the MEM/WB latch into the register file. WB runs first in
   each cycle, so EX reads this cycle's write from the register file. *)
let drain_mem_wb cpu =
  match cpu.mem_wb with
  | Some (reg_index, value) -> Slice.write_reg cpu.dp reg_index value
  | None -> ()

(* Advances the machine by one clock cycle. Returns the trap when the machine halts, and the same
   trap on every later call. The latches are captured before any stage runs, so EX sees the values
   the hardware sees at the start of the cycle. *)
let step cpu : (unit, trap) result =
  match cpu.trap with
  | Some trap -> Error trap
  | None -> (
      let if_id = cpu.if_id and id_ex = cpu.id_ex and ex_mem = cpu.ex_mem in
      (* WB first, so EX reads the register file with this cycle's write already applied. *)
      drain_mem_wb cpu;
      (* MEM runs before EX, so an OUT in MEM retires even when EX traps on the same cycle, as a
         precise trap requires. *)
      (match ex_mem with
      | Some { pin_out = Some pin; _ } -> cpu.pins_out <- pin
      | Some { pin_out = None; _ } | None -> ());
      cpu.mem_wb <- (match ex_mem with Some p -> p.wb | None -> None);
      (* An empty ID/EX latch is a bubble, so EX does nothing. *)
      let exec =
        match id_ex with
        | None -> Ok (Done no_effect)
        | Some decoded -> execute cpu decoded ex_mem
      in
      match exec with
      | Error trap ->
          (* The instruction in MEM still retires, so every older instruction completes and every
             younger one is discarded. *)
          drain_mem_wb cpu;
          cpu.mem_wb <- None;
          cpu.trap <- Some trap;
          Error trap
      | Ok exec ->
          let next_ex_mem, next_id_ex, next_if_id, next_pc =
            match exec with
            | Done pending ->
                ( Some pending,
                  Option.map
                    (fun f -> { dec_pc = f.fetch_pc; dec_instr = decode f.fetch_word })
                    if_id,
                  Some { fetch_pc = cpu.pc; fetch_word = cpu.imem.(cpu.pc) },
                  (cpu.pc + 1) mod imem_words )
            (* The stalled instruction has not completed, so MEM gets a bubble instead of its
               result. IF and ID hold, so the instructions behind it are neither lost nor run
               twice. *)
            | Stall -> (None, id_ex, if_id, cpu.pc)
            (* A taken jump squashes the two instructions behind it, in ID and IF, and restarts
               fetch at the target. That is the 2-cycle bubble of docs/isa.md section 4.2. *)
            | Taken target -> (None, None, None, target)
          in
          cpu.ex_mem <- next_ex_mem;
          cpu.id_ex <- next_id_ex;
          cpu.if_id <- next_if_id;
          cpu.pc <- next_pc;
          cpu.cycles <- cpu.cycles + 1;
          Ok ())

(* Runs [n] cycles and stops at the first trap, which is returned as the error. *)
let run cpu n : (unit, trap) result =

  let rec go k =
    if k = 0 then Ok ()
    else match step cpu with Error _ as e -> e | Ok () -> go (k - 1)
  in
  go n
