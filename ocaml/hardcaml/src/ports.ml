(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Describes the ports of the netlist in [Pipeline]. The functions ppx_hardcaml derives from
   these records are generated code, so this file is compiled without bisect_ppx (see the dune
   file) and is not part of the coverage gate. *)

(* Loading is a port of its own rather than a reset, because instruction memory has no reset
   and must keep the program when the pipeline is cleared. *)
module I = struct
  type 'a t = {
    clock : 'a;
    clear : 'a;
    pins_in : 'a [@bits 8];
    load_en : 'a;
    load_addr : 'a [@bits 6];
    load_data : 'a [@bits 16];
  }
  [@@deriving hardcaml]
end

(* The trap fields latch when the trap fires and then hold, so the message can name the
   trapping instruction once halted is set. *)
module O = struct
  type 'a t = {
    pc : 'a [@bits 6];
    pins_out : 'a [@bits 8];
    halted : 'a;
    trap_pc : 'a [@bits 6];
    trap_word : 'a [@bits 16];
  }
  [@@deriving hardcaml]
end
