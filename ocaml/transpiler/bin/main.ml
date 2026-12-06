(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let usage () =
  Printf.eprintf "usage: sv-transpile <veryl|spade> <input.sv> <output>\n";
  2

let read_file path =
  let channel = open_in_bin path in
  Fun.protect
    ~finally:(fun () -> close_in channel)
    (fun () -> really_input_string channel (in_channel_length channel))

let write_file path content =
  let channel = open_out_bin path in
  Fun.protect
    ~finally:(fun () -> close_out channel)
    (fun () -> output_string channel content)

let main arguments =
  match arguments with
  | [ _program; target_name; input_path; output_path ] ->
      let target =
        match target_name with
        | "veryl" -> Some Transpiler.Veryl
        | "spade" -> Some Transpiler.Spade
        | _ -> None
      in
      (match target with
      | None -> usage ()
      | Some target ->
          (try
             let source = read_file input_path in
             match Transpiler.transpile target source with
             | Ok result ->
                 write_file output_path result;
                 0
             | Error error ->
                 Printf.eprintf "%s: %s\n" input_path (Transpiler.format_error error);
                 1
           with Sys_error message ->
             Printf.eprintf "sv-transpile: %s\n" message;
             1))
  | _ -> usage ()

let () = exit (main (Array.to_list Sys.argv))
