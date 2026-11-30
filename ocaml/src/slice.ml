(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Models the bit-sliced register file and ALU. It mirrors src/slice.rs, so the two must agree on
   every bit.

   Slice k holds bits 4k..4k+3 of every register and of Q, and has its own 4-bit ALU. The carry
   ripples from slice 0 upwards. *)

(* Four bits is the Am2901 slice width. Every width in the model is a whole number of slices,
   so the datapath is always a multiple of four bits. *)
let slice_bits = 4

(* Caps the slice count at 4. That is a 16-bit datapath, the width of an instruction word, and
   docs/isa.md section 1 allows no more. *)
let max_slices = 4

(* Keeps the low nibble of a slice result. The carry leaves a slice as a separate flag, never as
   a bit of the nibble. *)
let nibble_mask = 0xF

(* The carry is None for the logic functions. None is not the same as Some false, because a
   logic operation leaves C unchanged while an arithmetic one sets it. *)
type alu_out = { f : int; carry : bool option }

(* Stored per slice rather than as whole words, so the model has the same state split as the
   hardware. *)
type t = {
  slices : int;
  (* Indexed by slice first, so each slice owns one row of nibbles, as in the hardware. *)
  ram : int array array;
  (* Split like the registers, so Q takes part in the same slice-to-slice shifts. *)
  q : int array;
}

(* Creates a datapath of [slices] slices with every register and Q zeroed. Raises Invalid_argument
   outside 1..4, because docs/isa.md section 1 allows only that range. *)
let create slices =
  if slices < 1 || slices > max_slices then
    (* bisect cannot record a point in a raising expression; the test suite checks this path. *)
    (invalid_arg
       (Printf.sprintf "slices must be in 1..%d, got %d" max_slices slices)
     [@coverage off]);
  {
    slices;
    ram = Array.init slices (fun _ -> Array.make Isa.num_regs 0);
    q = Array.make slices 0;
  }

(* Returns the datapath width in bits, the limit that [mask] and the shifts work within. *)
let width d = slice_bits * d.slices

(* Returns the mask of the low [width d] bits. IN and LDI values are masked with it, so a narrow
   datapath never keeps bits above its width. *)
let mask d = (1 lsl width d) - 1

(* Returns the part of [value] that slice [k] holds. A register write splits its value with
   this, so no slice ever stores another slice's bits. *)
let nibble value k = (value lsr (slice_bits * k)) land nibble_mask

(* Builds one word from one nibble per slice, where [part k] gives the nibble of slice [k].
   Registers and Q are both read this way, so the word layout is defined in one place. *)
let gather d part =
  let acc = ref 0 in
  for k = 0 to d.slices - 1 do
    acc := !acc lor (part k lsl (slice_bits * k))
  done;
  !acc

(* Reads register [reg] as one word, so callers never see the slice split. *)
let read_reg d reg = gather d (fun k -> d.ram.(k).(reg))

(* Writes [value] to register [reg], splitting it across the slices. Each slice keeps only its own
   nibble, as the hardware does. *)
let write_reg d reg value =
  for k = 0 to d.slices - 1 do
    d.ram.(k).(reg) <- nibble value k
  done

(* Reads Q as one word, so callers never see the slice split, as with [read_reg]. *)
let q d = gather d (fun k -> d.q.(k))

(* Sets Q to [value], splitting it across the slices like a register write. *)
let set_q d value =
  for k = 0 to d.slices - 1 do
    d.q.(k) <- nibble value k
  done

(* Shifts [value] left by one bit within the datapath width. The shift acts on the whole word, so
   a bit crosses slice boundaries as docs/isa.md section 2 requires, and the bit leaving the top is
   dropped. *)
let shift_left d value = (value lsl 1) land mask d

(* Shifts [value] right by one bit. It takes the datapath as well as [shift_left] does, so the CPU
   can pass either shift as the same function type. *)
let shift_right _ value = value lsr 1

(* Computes one 4-bit ALU slice and returns its result nibble and carry out. Logic operations pass
   the carry through, so a slice without arithmetic leaves the chain intact for the slices above
   it. *)
let slice_alu op r s carry_in =
  match op with
  | Isa.Add | Isa.Adc | Isa.Sub | Isa.Sbc ->
      let sum = r + s + (if carry_in then 1 else 0) in
      (sum land nibble_mask, sum > nibble_mask)
  | Isa.And -> (r land s, carry_in)
  | Isa.Or -> (r lor s, carry_in)
  | Isa.Xor -> (r lxor s, carry_in)
  | Isa.Andn -> (r land lnot s land nibble_mask, carry_in)

(* Runs the ALU across every slice and returns the result with its carry out. Subtraction adds the
   inverse of S, so R + ~S + carry_in gives both R - S and R - S - 1 + C without a second adder. *)
let alu d op r s carry_in =
  let s =
    match op with
    | Isa.Sub | Isa.Sbc -> lnot s land mask d
    | Isa.Add | Isa.Adc | Isa.And | Isa.Or | Isa.Xor | Isa.Andn -> s
  in
  let carry = ref carry_in in
  let f = ref 0 in
  for k = 0 to d.slices - 1 do
    let nib, carry_out = slice_alu op (nibble r k) (nibble s k) !carry in
    f := !f lor (nib lsl (slice_bits * k));
    carry := carry_out
  done;
  { f = !f; carry = (if Isa.is_arithmetic op then Some !carry else None) }
