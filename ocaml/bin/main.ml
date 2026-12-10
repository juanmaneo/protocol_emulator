(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Runs a program on the OCaml software model. The command line is in [Cli]. [--brick] runs one
   whole brick instead, and [--events] prints its events, as [Brick_cli] describes. *)

open Protocol_emulator

let () =
  let has flag = Array.exists (String.equal flag) Sys.argv in
  let status =
    if has "--brick" then
      let args =
        List.filter
          (fun arg -> arg <> "--brick" && arg <> "--events")
          (Array.to_list Sys.argv)
      in
      Brick_cli.main ~events:(has "--events") (Array.of_list args)
    else if has "--events" then begin
      prerr_endline "protocol_emulator: --events needs --brick";
      1
    end
    else Cli.main (Cli.software ~slices:Cli.slices) Sys.argv
  in
  (* Never returns, so bisect cannot record a point for it. The CLI tests check the status. *)
  (exit status [@coverage off])
