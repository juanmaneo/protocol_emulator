(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs a program on the Hardcaml netlist. The command line is in [Protocol_emulator.Cli]. *)

open Protocol_emulator

let () =
  let status = Cli.main (Pe_hardcaml.Machine.create ~slices:Cli.slices) Sys.argv in
  (* Never returns, so bisect cannot record a point for it. The CLI tests check the status. *)
  (exit status [@coverage off])
