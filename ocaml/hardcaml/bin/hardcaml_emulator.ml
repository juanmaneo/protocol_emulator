(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs a program on the Hardcaml netlist. Without --brick the command line is [Cli], which runs the
   8-bit netlist as before. With --brick it is [Brick_cli], which runs one whole brick. *)

open Protocol_emulator

let () =
  let argv = Sys.argv in
  let status =
    if Array.exists (( = ) "--brick") argv then Pe_hardcaml.Brick_cli.main argv
    else Cli.main (Pe_hardcaml.Machine.create ~slices:Cli.slices) argv
  in
  (* Never returns, so bisect cannot record a point for it. The CLI tests check the status. *)
  (exit status [@coverage off])
