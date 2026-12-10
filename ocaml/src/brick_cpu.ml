(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models the brick's CPU: the five-stage pipeline of cpu.ml over a 32-bit datapath, with the load
   and store words of sub-opcode 7 served through an access function. It mirrors src/cpu.rs as
   Cpu<8, M> does. cpu.ml has four slices and no data memory, so the brick keeps this pipeline
   rather than change cpu.ml. *)

open Isa

let word_mask = 0xFFFF_FFFF

type access = Load of { addr : int; value : int } | Store of { addr : int; value : int }

(* Serves one data-memory access. It returns [None] while the access is pending, which stalls EX. *)
type memory = write:bool -> addr:int -> wdata:int -> int option

(* A load or store word, which is sub-opcode 7 and has no [Isa.instr] constructor. *)
type op = Core of instr | Mem of { store : bool; reg : int; addr : int }

(* Decodes LD and ST here, because [Isa.decode] rejects sub-opcode 7. Every other word goes to
   [Isa.decode]. *)
let decode_word word : (op, int) result =
  if word land 0xF000 <> 0xF000 then Result.map (fun instr -> Core instr) (decode word)
  else if word land 0x0080 <> 0 then Error word
  else Ok (Mem { store = word land 0x0800 <> 0; reg = (word lsr 8) land 7; addr = word land 0x7F })

type fetched = { fetch_pc : int; fetch_word : int }
type decoded = { dec_pc : int; dec_op : (op, int) result }
type pending = { wb : (int * int) option; pin_out : int option }
type exec = Done of pending | Stall | Taken of int

let no_effect = { wb = None; pin_out = None }

type t = {
  imem : int array;
  mutable pc : int;
  regs : int array;
  mutable q : int;
  mutable z : bool;
  mutable c : bool;
  mutable pins_in : int;
  mutable pins_out : int;
  mutable if_id : fetched option;
  mutable id_ex : decoded option;
  mutable ex_mem : pending option;
  mutable mem_wb : (int * int) option;
  mutable delay_left : int option;
  mutable cycles : int;
  mutable trap : Cpu.trap option;
  mutable last_access : access option;
  mutable last_out : int option;
  memory : memory;
}

let create memory =
  {
    imem = Array.make imem_words nop_word;
    pc = 0;
    regs = Array.make num_regs 0;
    q = 0;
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
    last_access = None;
    last_out = None;
    memory;
  }

(* Replaces instruction memory with [words] and fills the rest with NOP. *)
let load cpu words =
  let n = Array.length words in
  if n > imem_words then (invalid_arg "program too long" [@coverage off]);
  Array.fill cpu.imem 0 imem_words nop_word;
  Array.blit words 0 cpu.imem 0 n

let set_pins_in cpu pins = cpu.pins_in <- pins
let pins_out cpu = cpu.pins_out
let pc cpu = cpu.pc
let cycles cpu = cpu.cycles
let reg cpu reg_index = cpu.regs.(reg_index)
let q cpu = cpu.q
let flags cpu = (cpu.z, cpu.c)
let last_access cpu = cpu.last_access
let last_out cpu = cpu.last_out
let pin_level cpu pin = (cpu.pins_in lsr pin) land 1 = 1

let condition cpu cond pin =
  match cond with
  | Always -> true
  | Zero -> cpu.z
  | Not_zero -> not cpu.z
  | Carry -> cpu.c
  | Not_carry -> not cpu.c
  | Pin_high -> pin_level cpu pin
  | Pin_low -> not (pin_level cpu pin)

(* Reads an operand in EX. The instruction in MEM is forwarded when it writes [reg_index]. *)
let operand cpu reg_index ex_mem =
  match ex_mem with
  | Some { wb = Some (r, value); _ } when r = reg_index -> value
  | _ -> cpu.regs.(reg_index)

let shift_left value = (value lsl 1) land word_mask
let shift_right value = value lsr 1

(* Returns the result and the carry out of one ALU operation. Subtraction adds the inverse of [s]
   with the carry in, so R + ~S + carry_in gives R - S and R - S - 1 + C. The carry is [None] for
   the logic functions, which leave C unchanged. *)
let alu op r s carry_in =
  let s = match op with Sub | Sbc -> lnot s land word_mask | Add | Adc | And | Or | Xor | Andn -> s in
  match op with
  | Add | Adc | Sub | Sbc ->
      let sum = r + s + (if carry_in then 1 else 0) in
      (sum land word_mask, Some (sum > word_mask))
  | And -> (r land s, None)
  | Or -> (r lor s, None)
  | Xor -> (r lxor s, None)
  | Andn -> (r land lnot s land word_mask, None)

(* Runs an ALU word in EX and returns its register write for MEM and WB. Q, Z and C change here, as
   docs/isa.md section 4.1 requires. *)
let exec_alu cpu op src dst a b ex_mem =
  let r, s =
    match src with
    | Aq -> (operand cpu a ex_mem, cpu.q)
    | Ab -> (operand cpu a ex_mem, operand cpu b ex_mem)
    | Zq -> (0, cpu.q)
    | Zb -> (0, operand cpu b ex_mem)
    | Za -> (0, operand cpu a ex_mem)
  in
  let carry_in =
    match op with Adc | Sbc -> cpu.c | Sub -> true | Add | And | Or | Xor | Andn -> false
  in
  let f, out_carry = alu op r s carry_in in
  cpu.z <- f = 0;
  Option.iter (fun carry -> cpu.c <- carry) out_carry;
  (* Shifts Q and F by the same amount, so the two stay aligned for RamShr and RamShl. *)
  let shifted shift =
    let old_q = cpu.q in
    cpu.q <- shift old_q;
    Some (b, shift f)
  in
  let wb =
    match dst with
    | DstNone -> None
    | DstQ ->
        cpu.q <- f;
        None
    | DstRam -> Some (b, f)
    | DstRamShr -> shifted shift_right
    | DstRamShl -> shifted shift_left
  in
  { wb; pin_out = None }

let execute_core cpu instr ex_mem =
  match instr with
  | Alu { op; src; dst; a; b } -> Done (exec_alu cpu op src dst a b ex_mem)
  | Jmp { cond; pin; addr } -> if condition cpu cond pin then Taken addr else Done no_effect
  | Out { reg } -> Done { wb = None; pin_out = Some (operand cpu reg ex_mem land 0xFF) }
  | In { reg } -> Done { wb = Some (reg, cpu.pins_in land word_mask); pin_out = None }
  | Wait { high; pin } -> if pin_level cpu pin = high then Done no_effect else Stall
  | Ldi { reg; imm } -> Done { wb = Some (reg, imm land word_mask); pin_out = None }
  | Dly { cycles = count } ->
      let left = Option.value cpu.delay_left ~default:count in
      if left = 0 then begin
        cpu.delay_left <- None;
        Done no_effect
      end
      else begin
        cpu.delay_left <- Some (left - 1);
        Stall
      end
  | Nop -> Done no_effect

(* Serves one access in EX. The instruction stalls until the memory completes it, and a completed
   load writes its register now, as the RTL's load does. *)
let execute_mem cpu ~store ~reg ~addr ex_mem =
  if store then begin
    let value = operand cpu reg ex_mem in
    match cpu.memory ~write:true ~addr ~wdata:value with
    | Some _ ->
        cpu.last_access <- Some (Store { addr; value });
        Done no_effect
    | None -> Stall
  end
  else
    match cpu.memory ~write:false ~addr ~wdata:0 with
    | Some value ->
        cpu.last_access <- Some (Load { addr; value });
        (* An older write to the same register is dropped, so it cannot land after this load. *)
        (match cpu.mem_wb with Some (older, _) when older = reg -> cpu.mem_wb <- None | _ -> ());
        cpu.regs.(reg) <- value land word_mask;
        Done no_effect
    | None -> Stall

let execute cpu decoded ex_mem : (exec, Cpu.trap) result =
  match decoded.dec_op with
  | Error word -> Error { Cpu.trap_pc = decoded.dec_pc; trap_word = word }
  | Ok (Core instr) -> Ok (execute_core cpu instr ex_mem)
  | Ok (Mem { store; reg; addr }) -> Ok (execute_mem cpu ~store ~reg ~addr ex_mem)

let drain_mem_wb cpu =
  match cpu.mem_wb with Some (reg_index, value) -> cpu.regs.(reg_index) <- value | None -> ()

(* Advances the machine by one clock. The latches are captured before any stage runs, so EX sees
   the values the hardware sees at the start of the cycle. *)
let step cpu : (unit, Cpu.trap) result =
  cpu.last_access <- None;
  cpu.last_out <- None;
  match cpu.trap with
  | Some trap -> Error trap
  | None -> (
      let if_id = cpu.if_id and id_ex = cpu.id_ex and ex_mem = cpu.ex_mem in
      drain_mem_wb cpu;
      (match ex_mem with
      | Some { pin_out = Some pin; _ } ->
          cpu.pins_out <- pin;
          cpu.last_out <- Some pin
      | Some { pin_out = None; _ } | None -> ());
      cpu.mem_wb <- (match ex_mem with Some p -> p.wb | None -> None);
      let exec =
        match id_ex with
        | None -> Ok (Done no_effect)
        | Some decoded -> execute cpu decoded ex_mem
      in
      match exec with
      | Error trap ->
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
                    (fun f -> { dec_pc = f.fetch_pc; dec_op = decode_word f.fetch_word })
                    if_id,
                  Some { fetch_pc = cpu.pc; fetch_word = cpu.imem.(cpu.pc) },
                  (cpu.pc + 1) mod imem_words )
            | Stall -> (None, id_ex, if_id, cpu.pc)
            | Taken target -> (None, None, None, target)
          in
          cpu.ex_mem <- next_ex_mem;
          cpu.id_ex <- next_id_ex;
          cpu.if_id <- next_if_id;
          cpu.pc <- next_pc;
          cpu.cycles <- cpu.cycles + 1;
          Ok ())
