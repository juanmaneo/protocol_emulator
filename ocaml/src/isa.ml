(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models the instruction set of docs/isa.md. It mirrors src/isa.rs, so an encoding change
   must be made in both models at once. *)

(* The program counter is 6 bits. The JMP address field is also 6 bits, so a longer program
   would change the encoding, not only the memory size. *)
let pc_bits = 6

(* Derived from [pc_bits], so the memory size and the program counter cannot disagree. *)
let imem_words = 1 lsl pc_bits

(* The RAM write address shares the 3-bit B field, so 8 is the most registers the encoding
   can name. *)
let num_regs = 8

(* Encodes NOP. Instruction memory starts full of it, so a word that was never loaded does
   nothing. *)
let nop_word = 0xE000

(* Selects the control class in bit 15, so the decoder splits ALU words from control words
   with one bit test. *)
let ctrl_bit = 0x8000

(* Sub-opcodes of the control words, in bits 14:12. Their values are the encoding, so each
   must match the table in docs/isa.md section 3.2. *)
let sub_jmp = 0
let sub_out = 1
let sub_in = 2
let sub_wait = 3
let sub_ldi = 4
let sub_dly = 5
let sub_nop = 6

(* Returns the control word with sub-opcode [sub] and every other field zero. Each control
   encoder starts from this value, so it only adds its own fields. *)
let ctrl sub = ctrl_bit lor (sub lsl 12)

type alu_op = Add | Adc | Sub | Sbc | And | Or | Xor | Andn

(* Lists the ALU functions in encoding order. The decoder indexes this table with the function
   field, so its order is part of the encoding. *)
let alu_ops = [| Add; Adc; Sub; Sbc; And; Or; Xor; Andn |]

(* Checks whether [op] sets C. The logic functions leave C alone, so only these four use the
   carry. *)
let is_arithmetic = function
  | Add | Adc | Sub | Sbc -> true
  | And | Or | Xor | Andn -> false

type src = Aq | Ab | Zq | Zb | Za

(* Lists the operand sources in encoding order. Codes 5 to 7 are not listed, so the decoder
   rejects them as illegal. *)
let srcs = [| Aq; Ab; Zq; Zb; Za |]

type dst = DstQ | DstNone | DstRam | DstRamShr | DstRamShl

(* Lists the destinations in encoding order. Codes 5 to 7 are not listed, so the decoder
   rejects them as illegal. *)
let dsts = [| DstQ; DstNone; DstRam; DstRamShr; DstRamShl |]

type cond = Always | Zero | Not_zero | Carry | Not_carry | Pin_high | Pin_low

(* Lists the JMP conditions in encoding order. Code 7 is not listed, so the decoder rejects it. *)
let conds = [| Always; Zero; Not_zero; Carry; Not_carry; Pin_high; Pin_low |]

(* Each constructor carries exactly the fields of its encoding in docs/isa.md section 3, so a
   value cannot hold a field its instruction does not use. *)
type instr =
  | Alu of { op : alu_op; src : src; dst : dst; a : int; b : int }
  | Jmp of { cond : cond; pin : int; addr : int }
  | Out of { reg : int }
  | In of { reg : int }
  | Wait of { high : bool; pin : int }
  | Ldi of { reg : int; imm : int }
  | Dly of { cycles : int }
  | Nop

(* Returns the field code of [x], its position in [table]. The decoder indexes the same tables,
   so the encoder and the decoder cannot disagree. Every constructor is listed, so the lookup
   cannot fail. *)
let code_of table x = Option.get (Array.find_index (( = ) x) table)

(* Computed once at startup, so [encode] does not search a table for every instruction. *)
let alu_code = code_of alu_ops
let src_code = code_of srcs
let dst_code = code_of dsts
let cond_code = code_of conds

(* Formats the message printed for a trap. Every model calls this one function, so the stderr
   text matches byte for byte across models. *)
let trap_message ~pc ~word = Printf.sprintf "illegal instruction 0x%04X at pc 0x%02X" word pc

(* Returns [value] unchanged if it fits in [bits] bits, and raises Invalid_argument otherwise.
   A value that does not fit would be truncated silently, which encodes a different instruction
   without any error. *)
let field value bits =
  if value < 0 || value >= 1 lsl bits then
    (* bisect cannot record a point in a raising expression; `rejects` tests this path. *)
    (invalid_arg (Printf.sprintf "%d does not fit in %d bits" value bits) [@coverage off]);
  value

(* Encodes [instr] as its 16-bit word. Each field passes through [field] first, so an
   out-of-range operand raises instead of corrupting a neighbouring field. *)
let encode = function
  | Alu { op; src; dst; a; b } ->
      (alu_code op lsl 12)
      lor (src_code src lsl 9)
      lor (dst_code dst lsl 6)
      lor (field a 3 lsl 3)
      lor field b 3
  | Jmp { cond; pin; addr } ->
      ctrl sub_jmp
      lor (cond_code cond lsl 9)
      lor (field pin 3 lsl 6)
      lor field addr 6
  | Out { reg } -> ctrl sub_out lor (field reg 3 lsl 9)
  | In { reg } -> ctrl sub_in lor (field reg 3 lsl 9)
  | Wait { high; pin } ->
      ctrl sub_wait lor ((if high then 1 else 0) lsl 11) lor (field pin 3 lsl 8)
  | Ldi { reg; imm } -> ctrl sub_ldi lor (field reg 3 lsl 9) lor field imm 8
  | Dly { cycles } -> ctrl sub_dly lor field cycles 12
  | Nop -> ctrl sub_nop

(* Decodes a 16-bit word. An illegal word returns [Error word] rather than raising, because the
   CPU traps only when the word reaches EX. A word squashed by a taken jump never traps. *)
let decode word : (instr, int) result =
  (* Every field the decoder reads is 3 bits wide, so one mask serves every position. *)
  let bits shift = (word lsr shift) land 7 in
  (* Codes past the end of a table (5 to 7 for src and dst, 7 for cond) are illegal. The error
     carries the whole word because the trap message prints it. *)
  let lookup table index =
    if index < Array.length table then Ok table.(index) else Error word
  in
  let ( let* ) = Result.bind in
  if word land ctrl_bit = 0 then begin
    let* src = lookup srcs (bits 9) in
    let* dst = lookup dsts (bits 6) in
    Ok (Alu { op = alu_ops.(bits 12); src; dst; a = bits 3; b = bits 0 })
  end
  else
    match bits 12 with
    | 0 ->
        let* cond = lookup conds (bits 9) in
        Ok (Jmp { cond; pin = bits 6; addr = word land 0x3F })
    | 1 -> Ok (Out { reg = bits 9 })
    | 2 -> Ok (In { reg = bits 9 })
    | 3 -> Ok (Wait { high = word land 0x800 <> 0; pin = bits 8 })
    | 4 -> Ok (Ldi { reg = bits 9; imm = word land 0xFF })
    | 5 -> Ok (Dly { cycles = word land 0xFFF })
    | 6 -> Ok Nop
    (* Sub-opcode 7 is load or store in the Rust model (docs/isa.md section 3.3). These models
       have no data memory, so they reject it here and cli.ml refuses such programs. *)
    | _ -> Error word
