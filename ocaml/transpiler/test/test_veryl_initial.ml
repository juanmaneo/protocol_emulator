(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let contains text fragment =
  let length = String.length fragment in
  let rec search offset =
    offset + length <= String.length text
    && (String.sub text offset length = fragment || search (offset + 1))
  in
  search 0

let expect label text fragment =
  if not (contains text fragment) then
    failwith (label ^ ": output should contain " ^ fragment ^ "\n" ^ text)

let source body = "module guard(input logic a, output logic y); " ^ body ^ " endmodule"

let emit input =
  match Transpiler.to_veryl [ ("guard", input) ] with
  | Ok [ (_, text) ] -> text
  | Ok _ -> failwith "guard: expected one generated file"
  | Error message -> failwith ("guard: translation should succeed: " ^ message)

let reject label input fragment =
  match Transpiler.to_veryl [ ("guard", input) ] with
  | Error message -> expect label message fragment
  | Ok _ -> failwith (label ^ ": unsupported initial semantics should be rejected")

let reject_spade label input fragment =
  match Transpiler.to_spade [ ("guard", input) ] with
  | Error message -> expect label message fragment
  | Ok _ -> failwith (label ^ ": Spade must reject unsupported initial behavior")

let () =
  List.iter (fun severity ->
    let call = "initial $fatal(" ^ severity ^ ", \"invalid width\");" in
    expect ("literal severity " ^ severity) (emit (source call)) call)
    [ "0"; "1"; "2" ];
  let generated = emit {|module guard #(parameter bit ENABLE = 1'b0)
    (input logic a, output logic y);
    if (ENABLE) begin : invalid
      // A parameter override must still activate this time-zero guard.
      initial $fatal(1, "invalid width");
      assign y = 1'b0;
    end else begin : wrapper
      if (1) begin : valid
        assign y = a;
      end else begin : unused
        initial $fatal(2, "dead branch");
      end
    end
  endmodule|} in
  List.iter (fun (label, fragment) -> expect label generated fragment)
    [ "parameter condition is not specialized away", "if ENABLE :invalid {";
      "time-zero guard remains procedural", "initial $fatal(1, \"invalid width\");";
      "named else scope survives", "} else :wrapper {";
      "nested scope survives", "if 1 :valid {";
      "dead branch survives for target elaboration", "} else :unused {";
      "dead branch guard survives", "initial $fatal(2, \"dead branch\");";
      "guard comment survives", "// A parameter override must still activate this time-zero guard." ];
  List.iter (fun (label, body, diagnostic) -> reject label (source body) diagnostic)
    [ "assignment", "initial y = a;", "only initial $fatal";
      "procedural block", "initial begin $fatal(1, \"bad\"); end", "only initial $fatal";
      "delay", "initial #1 $fatal(1, \"bad\");", "only initial $fatal";
      "other task", "initial $error(\"bad\");", "only initial $fatal";
      "bare fatal is not time-zero fatal", "$fatal(1, \"bad\");", "system task $fatal";
      "severity outside standard range", "initial $fatal(3, \"bad\");", "literal severity 0, 1 or 2";
      "severity name", "initial $fatal(a, \"bad\");", "literal severity 0, 1 or 2";
      "severity expression", "initial $fatal(1+0, \"bad\");", "literal severity 0, 1 or 2";
      "message name", "initial $fatal(1, a);", "one string literal message";
      "missing message", "initial $fatal(1);", "one string literal message";
      "format arguments", "initial $fatal(1, \"%d\", a);", "one string literal message";
      "embed delimiter", "initial $fatal(1, \"}}}\");", "ends an embed";
      "unsupported dead initial", "if (0) initial y = a; assign y = a;", "only initial $fatal" ];
  List.iter (fun (label, body) ->
    reject_spade label (source body) "only initial $fatal")
    [ "Spade initial assignment", "initial y = a;";
      "Spade initial block", "initial begin $fatal(1, \"bad\"); end";
      "Spade initial delay", "initial #1 $fatal(1, \"bad\");";
      "Spade unknown initial task", "initial $display(\"bad\");";
      "Spade unsupported inactive initial", "if (0) initial y = a; assign y = a;" ];
  List.iter (fun (label, body) ->
    reject_spade label (source body) "system tasks in a module body are not supported yet")
    [ "Spade active time-zero task", "initial $fatal(1, \"bad\"); assign y = a;";
      "Spade selected generate task",
        "if (1) begin : selected initial $fatal(1, \"bad\"); end assign y = a;";
      "Spade selected else task",
        "if (0) assign y = a; else begin : selected initial $fatal(1, \"bad\"); end";
      "Spade explicit-scope task",
        "begin : selected initial $fatal(1, \"bad\"); end assign y = a;";
      "Spade elaboration task still rejected", "$error(\"bad\"); assign y = a;" ];
  reject_spade "Spade initial task in generate loop"
    (source "for (genvar i = 0; i < 1; i++) begin : selected initial $fatal(1, \"bad\"); end assign y = a;")
    "generate loop bodies must contain only always_ff processes";
  (match Transpiler.to_spade [ ("guard", source
      "if (0) initial $fatal(1, \"dead\"); assign y = a;") ] with
   | Ok _ -> ()
   | Error message -> failwith ("Spade must discard a constant inactive guard: " ^ message));
  print_endline "PASS: Veryl initial guard public-entry tests"
