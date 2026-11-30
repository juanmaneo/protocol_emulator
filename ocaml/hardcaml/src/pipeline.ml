(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds the five-stage pipeline of docs/isa.md as a Hardcaml netlist. Its structure follows
   rtl/protocol_emulator.sv and its behaviour follows src/cpu.rs, so the three can be compared
   cycle by cycle. Every register updates on the rising clock edge. *)

open Hardcaml
open Signal
open Protocol_emulator

(* Names the input ports, so the netlist can write I.clear rather than Ports.I.clear. *)
module I = Ports.I

(* Names the output ports, so the netlist can write O.pc rather than Ports.O.pc. *)
module O = Ports.O

(* Builds the netlist over [slices] slices. The clear input resets the pipeline and the state,
   while the load port writes instruction memory, which has no reset. *)
let create ~slices (i : Signal.t I.t) : Signal.t O.t =
  let width = Alu.slice_bits * slices in
  let spec = Reg_spec.create ~clear:i.I.clear () ~clock:i.I.clock in
  (* Instruction memory has no reset, so clearing the pipeline does not erase the loaded program. *)
  let imem_spec = Reg_spec.create () ~clock:i.I.clock in
  (* Each state element is a wire first, so next-state logic can refer to the current
     state. The register that drives the wire is built at the end. *)
  let pc = wire 6 in
  let ifid_v = wire 1 and ifid_pc = wire 6 and ifid_word = wire 16 in
  let idex_v = wire 1 and idex_pc = wire 6 and idex_word = wire 16 in
  let exmem_wb_v = wire 1 and exmem_wb_reg = wire 3 and exmem_wb_val = wire width in
  let exmem_out_v = wire 1 and exmem_out = wire 8 in
  let memwb_v = wire 1 and memwb_reg = wire 3 and memwb_val = wire width in
  let regs = Array.init Isa.num_regs (fun _ -> wire width) in
  let q = wire width and zf = wire 1 and cf = wire 1 in
  let dly_busy = wire 1 and dly_left = wire 12 in
  let halted = wire 1 and trap_pc = wire 6 and trap_word = wire 16 in
  let pins_out = wire 8 in
  let imem =
    List.init Isa.imem_words (fun k ->
        reg imem_spec ~enable:(i.I.load_en &: (i.I.load_addr ==:. k)) i.I.load_data)
  in
  (* EX reads the register file after this cycle's WB write, and takes the result in MEM through
     the forward, as docs/isa.md section 4.1 requires. *)
  let rf_wb r = mux2 (memwb_v &: (memwb_reg ==:. r)) memwb_val regs.(r) in
  let operand sel =
    mux2 (exmem_wb_v &: (exmem_wb_reg ==: sel)) exmem_wb_val
      (mux sel (List.init Isa.num_regs rf_wb))
  in
  (* The ALU function reuses bits 14:12, the sub-opcode of a control word. Bit 15 decides which
     of the two a word is, so the two never need the same bits at once. *)
  let field hi lo = select idex_word hi lo in
  let is_ctrl = bit idex_word 15 in
  let sub = field 14 12 in
  let fn = sub in
  let src = field 11 9 and dst = field 8 6 in
  let reg_a = field 5 3 and reg_b = field 2 0 in
  let cond = field 11 9 and jmp_pin = field 8 6 and target = field 5 0 in
  let ctl_reg = field 11 9 and wait_pin = field 10 8 and wait_level = bit idex_word 11 in
  let ldi_imm = field 7 0 and dly_n = field 11 0 in
  let illegal =
    mux2 is_ctrl
      ((sub ==:. 7) |: ((sub ==:. Isa.sub_jmp) &: (cond >=:. Array.length Isa.conds)))
      ((src >:. Array.length Isa.srcs - 1) |: (dst >:. Array.length Isa.dsts - 1))
  in
  let op_a = operand reg_a and op_b = operand reg_b and op_c = operand ctl_reg in
  let zero_w = zero width in
  let alu_r = mux src [ op_a; op_a; zero_w; zero_w; zero_w; zero_w; zero_w; zero_w ] in
  let alu_s = mux src [ q; op_b; q; op_b; op_a; op_a; op_a; op_a ] in
  let carry_in = mux fn [ gnd; cf; vdd; cf; gnd; gnd; gnd; gnd ] in
  let alu_f, alu_cout = Alu.create ~slices ~fn ~r:alu_r ~s:alu_s ~carry_in in
  (* Logic functions leave C alone, so the carry update is gated on this. *)
  let is_arith = fn <=:. 3 in
  (* After a trap nothing advances, so every register keeps the state the trap left. *)
  let live = ~:halted in
  let trap_now = live &: idex_v &: illegal in
  let executes = live &: idex_v &: ~:illegal in
  let alu_go = executes &: ~:is_ctrl in
  let ex_is n = executes &: is_ctrl &: (sub ==:. n) in
  let pins = List.init 8 (bit i.I.pins_in) in
  let pin_hi = mux jmp_pin pins in
  let cond_met = mux cond [ vdd; zf; ~:zf; cf; ~:cf; pin_hi; ~:pin_hi; gnd ] in
  let taken = ex_is Isa.sub_jmp &: cond_met in
  let wait_stall = ex_is Isa.sub_wait &: (mux wait_pin pins <>: wait_level) in
  let dly_cur = mux2 dly_busy dly_left dly_n in
  let dly_exec = ex_is Isa.sub_dly in
  let dly_stall = dly_exec &: (dly_cur <>:. 0) in
  let stall = wait_stall |: dly_stall in
  (* A stall or trap does not move the pipeline. A taken jump moves it but completes nothing,
     so MEM gets a bubble. *)
  let moves = live &: ~:trap_now &: ~:stall in
  let completes = moves &: ~:taken in
  let alu_wb = mux dst [ gnd; gnd; vdd; vdd; vdd; gnd; gnd; gnd ] in
  let wb_v = (alu_go &: alu_wb) |: ex_is Isa.sub_in |: ex_is Isa.sub_ldi in
  let wb_reg = mux2 is_ctrl ctl_reg reg_b in
  let alu_val = mux dst [ alu_f; alu_f; alu_f; srl alu_f 1; sll alu_f 1; alu_f; alu_f; alu_f ] in
  let in_val = uresize i.I.pins_in width in
  let ldi_val = uresize ldi_imm width in
  let wb_val =
    mux2 is_ctrl (mux2 (sub ==:. Isa.sub_in) in_val ldi_val) alu_val
  in
  let out_v = ex_is Isa.sub_out in
  let out_val = uresize op_c 8 in
  let q_alu = mux dst [ alu_f; q; q; srl q 1; sll q 1; q; q; q ] in
  let q_n = mux2 alu_go q_alu q in
  let zf_n = mux2 alu_go (alu_f ==:. 0) zf in
  let cf_n = mux2 (alu_go &: is_arith) alu_cout cf in
  let dly_busy_n = mux2 dly_exec (dly_cur <>:. 0) dly_busy in
  let dly_left_n = mux2 dly_stall (dly_cur -:. 1) dly_left in
  let pc_n = mux2 taken target (pc +:. 1) in
  let fetch = mux pc imem in
  pc <== reg spec ~enable:moves pc_n;
  ifid_v <== reg spec ~enable:moves (~:taken);
  ifid_pc <== reg spec ~enable:moves pc;
  ifid_word <== reg spec ~enable:moves fetch;
  idex_v <== reg spec ~enable:moves (ifid_v &: ~:taken);
  idex_pc <== reg spec ~enable:moves ifid_pc;
  idex_word <== reg spec ~enable:moves ifid_word;
  exmem_wb_v <== reg spec ~enable:live (completes &: wb_v);
  exmem_wb_reg <== reg spec ~enable:live wb_reg;
  exmem_wb_val <== reg spec ~enable:live wb_val;
  exmem_out_v <== reg spec ~enable:live (completes &: out_v);
  exmem_out <== reg spec ~enable:live out_val;
  memwb_v <== reg spec ~enable:live exmem_wb_v;
  memwb_reg <== reg spec ~enable:live exmem_wb_reg;
  memwb_val <== reg spec ~enable:live exmem_wb_val;
  Array.iteri
    (fun r reg_out ->
      reg_out <== reg spec ~enable:(live &: memwb_v &: (memwb_reg ==:. r)) memwb_val)
    regs;
  pins_out <== reg spec ~enable:(live &: exmem_out_v) exmem_out;
  q <== reg spec ~enable:live q_n;
  zf <== reg spec ~enable:live zf_n;
  cf <== reg spec ~enable:live cf_n;
  dly_busy <== reg spec ~enable:live dly_busy_n;
  dly_left <== reg spec ~enable:live dly_left_n;
  halted <== reg spec (halted |: trap_now);
  trap_pc <== reg spec ~enable:trap_now idex_pc;
  trap_word <== reg spec ~enable:trap_now idex_word;
  { O.pc; pins_out; halted; trap_pc; trap_word }
