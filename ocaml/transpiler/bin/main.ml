(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let usage () =
  Printf.eprintf
    "usage: sv-transpile parse <input.sv>...\n\
    \       sv-transpile veryl <out_dir> <input.sv>...\n\
    \       sv-transpile spade [--ihp-sram] <out_dir> <input.sv>...\n";
  2

let read_file path =
  let channel = open_in_bin path in
  Fun.protect
    ~finally:(fun () -> close_in channel)
    (fun () -> really_input_string channel (in_channel_length channel))

let write_file path text =
  let channel = open_out_bin path in
  Fun.protect ~finally:(fun () -> close_out channel) (fun () -> output_string channel text)

let describe = function
  | Ast.Module module_def ->
      Printf.sprintf "module %s (%d ports, %d items)" module_def.Ast.mname
        (List.length module_def.Ast.mports) (List.length module_def.Ast.mitems)
  | Ast.Package package_def ->
      Printf.sprintf "package %s (%d items)" package_def.Ast.pname_
        (List.length package_def.Ast.pitems)

let parse_command paths =
  List.fold_left
    (fun status path ->
      try
        match
          Transpiler.parse
            ~file:(Filename.remove_extension (Filename.basename path))
            (read_file path)
        with
        | Ok units ->
            List.iter (fun unit -> print_endline (path ^ ": " ^ describe unit)) units;
            status
        | Error message ->
            prerr_endline message;
            1
      with Sys_error message ->
        prerr_endline ("sv-transpile: " ^ message);
        1)
    0 paths

(* Runs one back end on the sources and writes each file it returns into out_dir. *)
let generate_command transpile out_dir paths =
  try
    let sources =
      List.map
        (fun path -> (Filename.remove_extension (Filename.basename path), read_file path))
        paths
    in
    match transpile sources with
    | Error message ->
        prerr_endline message;
        1
    | Ok files ->
        List.iter
          (fun (name, text) -> write_file (Filename.concat out_dir name) text)
          files;
        0
  with Sys_error message ->
    prerr_endline ("sv-transpile: " ^ message);
    1

let main arguments =
  match arguments with
  | _ :: "parse" :: (_ :: _ as paths) -> parse_command paths
  | _ :: "veryl" :: out_dir :: (_ :: _ as paths) ->
      generate_command Transpiler.to_veryl out_dir paths
  | _ :: "spade" :: "--ihp-sram" :: out_dir :: (_ :: _ as paths) ->
      generate_command (Transpiler.to_spade ~ihp_sram:true) out_dir paths
  | _ :: "spade" :: out_dir :: (_ :: _ as paths) ->
      generate_command (Transpiler.to_spade ~ihp_sram:false) out_dir paths
  | _ -> usage ()

let () = exit (main (Array.to_list Sys.argv))
