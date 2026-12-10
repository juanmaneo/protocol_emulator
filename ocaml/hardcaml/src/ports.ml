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

(* The ports of one brick (brick.ml). The four bridges are North, East, West and South, and bridge
   b owns external pins 8b to 8b + 7. The configuration pins have one bit per fabric. *)
module Brick = struct
  module I = struct
    type 'a t = {
      clock : 'a;
      clear : 'a;
      pins_in : 'a [@bits 8];
      load_en : 'a;
      load_addr : 'a [@bits 6];
      load_data : 'a [@bits 16];
      ext_in : 'a [@bits 32];
      cfg_shift : 'a [@bits 4];
      cfg_in : 'a [@bits 4];
      cfg_update : 'a [@bits 4];
    }
    [@@deriving hardcaml]
  end

  module O = struct
    type 'a t = {
      pc : 'a [@bits 6];
      pins_out : 'a [@bits 8];
      halted : 'a;
      trap_pc : 'a [@bits 6];
      trap_word : 'a [@bits 16];
      ev_out_v : 'a;
      ev_out : 'a [@bits 8];
      ev_mem_v : 'a;
      ev_mem_st : 'a;
      ev_mem_addr : 'a [@bits 7];
      ev_mem_value : 'a [@bits 32];
      ext_out : 'a [@bits 32];
      etpu_busy : 'a [@bits 4];
      etpu_done : 'a [@bits 4];
    }
    [@@deriving hardcaml]
  end
end
