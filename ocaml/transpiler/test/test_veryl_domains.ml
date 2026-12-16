(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let contains text fragment =
  let length = String.length fragment in
  let rec search offset =
    offset + length <= String.length text
    && (String.sub text offset length = fragment || search (offset + 1)) in
  search 0

let expect label text fragment =
  if not (contains text fragment) then
    failwith (label ^ ": expected " ^ fragment ^ "\n" ^ text)

let emit label sources =
  match Transpiler.to_veryl sources with
  | Ok files -> files
  | Error message -> failwith (label ^ ": translation should succeed: " ^ message)

let reject label source fragment =
  match Transpiler.to_veryl [label, source] with
  | Error message -> expect label message fragment
  | Ok _ -> failwith (label ^ ": unsupported clock-domain semantics should be rejected")

let independent = {|module independent (
  input logic left_clk, right_clk, left_data, right_data,
  output logic left_out, right_out
);
  logic left_q, right_q;
  always_ff @(posedge left_clk) left_q <= left_data;
  always_ff @(posedge right_clk) right_q <= right_data;
  assign left_out = left_q;
  assign right_out = right_q;
endmodule|}

let leaf = {|module leaf(input logic clk, d, output logic q);
  always_ff @(posedge clk) q <= d;
endmodule|}

let passthrough = {|module passthrough(input logic a, output logic q);
  assign q = a;
endmodule|}

let hierarchy = {|module hierarchy (
  input logic a_clk, b_clk, a_data, b_data, output logic a_out, b_out
);
  wire a_wire = a_data;
  logic b_wire;
  assign b_wire = b_data;
  leaf left(.clk(a_clk), .d(a_wire), .q(a_out));
  leaf right(.clk(b_clk), .d(b_wire), .q(b_out));
endmodule|}

let aliases = {|module aliases(input logic clk, d, output logic q);
  wire second;
  wire first = clk;
  assign second = first;
  always_ff @(posedge second) q <= d;
endmodule|}

let hygiene = {|module hygiene #(
  parameter int sv_domain_left_clk = 1
) (
  input logic left_clk, right_clk, left_data, right_data,
  output logic left_out, right_out
);
  if (1) begin : sv_domain_left_clk_
    always_ff @(posedge left_clk) left_out <= left_data;
  end
  always_ff @(posedge right_clk) right_out <= right_data;
endmodule|}

let orphan = {|module orphan(input logic a_clk, b_clk, d, e, loose,
  output logic q, r, pass);
  always_ff @(posedge a_clk) q <= d;
  always_ff @(posedge b_clk) r <= e;
  assign pass = loose;
endmodule|}

let nested = {|module nested(input logic x_clk, y_clk, x, y, z,
  output logic q, r, s);
  orphan child(.a_clk(x_clk), .b_clk(y_clk), .d(x), .e(y), .loose(z),
    .q(q), .r(r), .pass(s));
endmodule|}

let sequential body =
  "module crossing(input logic a_clk, b_clk, d, e, reset_n, output logic q, r); "
  ^ body ^ " endmodule"

let () =
  let positive_sources = [
    "independent", independent;
    "leaf", leaf;
    "passthrough", passthrough;
    "hierarchy", hierarchy;
    "aliases", aliases;
    "hygiene", hygiene;
    "orphan", orphan;
    "nested", nested;
  ] in
  let files = emit "independent domains and hierarchy" positive_sources in
  let output = List.assoc "independent.veryl" files in
  List.iter (fun (label, fragment) -> expect label output fragment) [
    "left clock", "left_clk: input 'sv_domain_left_clk clock,";
    "right clock", "right_clk: input 'sv_domain_right_clk clock,";
    "left input", "left_data: input 'sv_domain_left_clk logic,";
    "right input", "right_data: input 'sv_domain_right_clk logic,";
    "left register", "var left_q: 'sv_domain_left_clk logic;";
    "right register", "var right_q: 'sv_domain_right_clk logic;";
    "output port", "left_out: output 'sv_domain_left_clk logic,";
    "output net bridge", "var continuous_left_out: 'sv_domain_left_clk tri logic;";
  ];
  let wrapper = List.assoc "hierarchy.veryl" files in
  expect "initialized connected wire bridge" wrapper
    "let continuous_a_wire: 'sv_domain_a_clk tri logic = a_data;";
  expect "connected variable bridge" wrapper
    "var continuous_b_wire: 'sv_domain_b_clk tri logic;";
  expect "grandchild clock propagation" (List.assoc "nested.veryl" files)
    "x: input 'sv_domain_x_clk logic,";
  expect "unclocked interface stays implicit" (List.assoc "orphan.veryl" files)
    "loose: input logic,";
  expect "hygienic label avoids parameter and generate scope"
    (List.assoc "hygiene.veryl" files) "left_clk: input 'sv_domain_left_clk__ clock,";
  let alias = List.assoc "aliases.veryl" files in
  expect "clock aliases share proven identity" alias "var second: 'sv_domain_clk clock;";
  expect "upstream clock alias inference" alias "clk: input 'sv_domain_clk clock,";
  if contains output "unsafe" then failwith "independent domains must never emit unsafe CDC waivers";
  if emit "deterministic generation" positive_sources <> files then
    failwith "domain generation should be deterministic";
  let reverse = emit "definition-order independence" (List.rev positive_sources) in
  List.iter (fun (name, text) ->
    if List.assoc name reverse <> text then failwith (name ^ ": domains should not depend on definition order")) files;
  let single = emit "single-clock compatibility" ["leaf", leaf] in
  if List.assoc "leaf.veryl" single <>
      "module leaf (\n    clk: input clock,\n    d: input logic,\n    q: output logic,\n) {\n    always_ff (clk) {\n        q = d;\n    }\n}\n" then
    failwith "single-clock generated text must remain unchanged";
  List.iter (fun (label, body) ->
    reject label (sequential body) "explicit CDC intent is required") [
    "direct crossing", "always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) r <= q;";
    "conditional alias cannot establish clock identity",
      "if (0) assign b_clk = a_clk; always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) r <= q;";
    "zero-trip alias cannot establish clock identity",
      "for (genvar i = 0; i < 0; i++) begin : maybe assign b_clk = a_clk; end always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) r <= q;";
    "two-flop synchronizer still needs explicit intent",
      "logic meta; always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) begin meta <= q; r <= meta; end";
    "control crossing", "always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) if (q) r <= e;";
    "shared reset",
      "always_ff @(posedge a_clk) if (!reset_n) q <= 0; else q <= d; always_ff @(posedge b_clk) if (!reset_n) r <= 0; else r <= e;";
    "case selector crossing",
      "always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) case(q) 0: r <= e; default: r <= 0; endcase";
    "indexed crossing",
      "logic [1:0] words; always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) r <= words[q];";
    "loop control crossing",
      "always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) for (int i = 0; i < q; i++) r <= e;";
    "combinational control crossing",
      "logic t; always_ff @(posedge a_clk) q <= d; always_comb if(q) t = e; else t = 0; always_ff @(posedge b_clk) r <= t;";
    "whole-signal partial writes stay conservative",
      "logic [1:0] both; always_ff @(posedge a_clk) both[0] <= d; always_ff @(posedge b_clk) both[1] <= e; assign q = both[0]; assign r = both[1];";
  ];
  reject "external clock domains" (sequential
    "always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) r <= e; external_device child(.a(q));")
    "clock domains of external module external_device are not known";
  reject "shadowed signal" (sequential
    "always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) begin logic d; d = e; r <= d; end")
    "does not support shadowed name d";
  reject "undeclared clock"
    "module undeclared(input logic d, output logic q); always_ff @(posedge missing) q <= d; endmodule"
    "clock missing is not a declared signal";
  reject "single-clock child implicit interface" (leaf ^ "\n" ^ sequential
    "leaf left(.clk(a_clk), .d(d), .q(q)); leaf right(.clk(b_clk), .d(q), .q(r));")
    "explicit CDC intent is required";
  reject "combinational child implicit interface" (passthrough ^ "\n" ^ sequential
    "always_ff @(posedge a_clk) q <= d; logic wire_q; passthrough p(.a(q), .q(wire_q)); always_ff @(posedge b_clk) r <= wire_q;")
    "explicit CDC intent is required";
  reject "unclocked child ports still share an implicit domain"
    ("module comb(input logic a, b, output logic x, y); assign x = a; assign y = b; endmodule\n" ^ sequential
      "always_ff @(posedge a_clk) q <= d; always_ff @(posedge b_clk) r <= e; logic x, y; comb p(.a(q), .b(r), .x(x), .y(y));")
    "explicit CDC intent is required";
  (match Array.to_list Sys.argv with
  | [_] -> ()
  | [_; "--emit"; directory] ->
      List.iter (fun (name, text) ->
        let channel = open_out_bin (Filename.concat directory name) in
        Fun.protect ~finally:(fun () -> close_out channel) (fun () -> output_string channel text)) files
  | _ -> failwith "usage: test_veryl_domains.exe [--emit existing-directory]");
  print_endline "PASS: Veryl clock-domain public-entry regressions"
