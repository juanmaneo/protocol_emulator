(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let contains text fragment =
  let length = String.length fragment in
  let rec scan offset = offset + length <= String.length text
    && (String.sub text offset length = fragment || scan (offset + 1)) in
  scan 0

let expect label text fragment =
  if not (contains text fragment) then failwith (label ^ ": missing " ^ fragment ^ "\n" ^ text)

let emit source = match Transpiler.to_veryl ["cdc", source] with
  | Ok files -> files
  | Error message -> failwith ("intentional CDC should translate: " ^ message)

let reject label source diagnostic = match Transpiler.to_veryl [label, source] with
  | Error message -> expect label message diagnostic
  | Ok _ -> failwith (label ^ ": invalid or unannotated CDC must reject")

let wrap ?(ports="") body =
  "module checked(input logic a_clk, b_clk, d, e, " ^ ports ^ "output logic q, r); " ^ body
    ^ " always_ff @(posedge a_clk) begin end always_ff @(posedge b_clk) begin end endmodule"

let crossing = "(* veryl_cdc = \"a_clk -> b_clk : src\" *) "
let stages = "logic src; always_ff @(posedge a_clk) src <= d; "

let pair = {|module cdc_pair (
  input logic a_clk, b_clk, d,
  (* veryl_shared_sync_reset *) input logic rst_n,
  output logic q
);
  logic source_q, meta_q, sink_q;
  always_ff @(posedge a_clk) begin
    if (!rst_n) source_q <= 0;
    else source_q <= d;
  end
  always_ff @(posedge b_clk) begin
    if (!rst_n) begin meta_q <= 0; sink_q <= 0; end
    else begin
      (* veryl_cdc = "a_clk -> b_clk : source_q" *)
      meta_q <= source_q;
      sink_q <= meta_q;
    end
  end
  assign q = rst_n && sink_q;
endmodule|}

let leaf = {|module reset_leaf(input logic clk, rst_n, d, output logic q);
  always_ff @(posedge clk) if (!rst_n) q <= 0; else q <= d;
endmodule|}

let hierarchy = {|module reset_hierarchy(input logic a_clk, b_clk, d, e,
  (* veryl_shared_sync_reset *) input logic rst_n, output logic q, r, s);
  reset_leaf left(.clk(a_clk), .rst_n(rst_n), .d(d), .q(q));
  reset_leaf right(.clk(b_clk), .rst_n(rst_n), .d(e), .q(r));
  reset_leaf mirror(.clk(a_clk), .rst_n(rst_n), .d(d), .q(s));
endmodule|}

let signed = {|module signed_cross(input logic a_clk, b_clk,
  input logic signed [7:0] value, output logic signed [15:0] q);
  localparam int WIDTH = 8;
  logic signed [WIDTH-1:0] source_q;
  logic sink_ready;
  always_ff @(posedge b_clk) sink_ready <= 1'b1;
  always_ff @(posedge a_clk) source_q <= value;
  (* veryl_cdc = "a_clk -> b_clk : source_q" *)
  assign q = sink_ready ? source_q : 8'sh00;
endmodule|}

let single = {|module single_shared(input logic clk, d,
  (* veryl_shared_sync_reset *) input logic rst_n, output logic q);
  always_ff @(posedge clk) if(!rst_n) q <= 0; else q <= d;
endmodule|}

let hygiene = {|module cdc_hygiene(input logic a_clk, b_clk, d, output logic q);
  logic source_q, active_q;
  if(1) begin : cdc_source_q_sv_domain_b_clk end
  always_ff @(posedge a_clk) source_q <= d;
  always_ff @(posedge b_clk) active_q <= 1;
  (* veryl_cdc = "a_clk -> b_clk : source_q" *)
  assign q = active_q && source_q;
endmodule|}

let cast_localparam = {|module cdc_cast_localparam(input logic a_clk, b_clk, d, output logic [7:0] q);
  localparam int W = 8;
  logic [W-1:0] source_q;
  always_ff @(posedge a_clk) source_q <= W'(d);
  always_ff @(posedge b_clk) begin
    (* veryl_cdc = "a_clk -> b_clk : source_q" *)
    q <= source_q;
  end
endmodule|}

let cast_chain = {|module cdc_cast_chain(input logic a_clk, b_clk,
  input logic signed [3:0] d, output logic signed [7:0] q,
  output logic signed [8:0] r);
  localparam int W = 8;
  logic signed [W-1:0] source_q;
  always_ff @(posedge a_clk) source_q <= W'(d);
  localparam int NEXT = W + 1;
  logic signed [NEXT-1:0] next_q;
  always_ff @(posedge a_clk) next_q <= NEXT'(d);
  always_ff @(posedge b_clk) begin
    (* veryl_cdc = "a_clk -> b_clk : source_q" *)
    q <= source_q;
    (* veryl_cdc = "a_clk -> b_clk : next_q" *)
    r <= next_q;
  end
endmodule|}

let fixtures = [
  "cdc_pair", pair; "reset_leaf", leaf; "reset_hierarchy", hierarchy;
  "signed_cross", signed; "single_shared", single; "cdc_hygiene", hygiene;
  "cdc_cast_localparam", cast_localparam; "cdc_cast_chain", cast_chain;
]

let expect_before label text first second =
  let position fragment =
    let length = String.length fragment in
    let rec scan offset =
      if offset + length > String.length text then failwith (label ^ ": missing " ^ fragment)
      else if String.sub text offset length = fragment then offset else scan (offset + 1) in
    scan 0 in
  if position first >= position second then failwith (label ^ ": declaration order changed\n" ^ text)

let count text fragment =
  let length = String.length fragment in
  let rec scan offset total =
    if offset + length > String.length text then total
    else if String.sub text offset length = fragment then scan (offset + length) (total + 1)
    else scan (offset + 1) total in
  scan 0 0

let () =
  let sources = String.concat "\n" (List.map snd fixtures) in
  let files = emit sources in
  let text = List.assoc "cdc_pair.veryl" files in
  List.iter (fun (label, fragment) -> expect label text fragment) [
    "source clock remains separate", "a_clk: input 'sv_domain_a_clk clock,";
    "destination clock remains separate", "b_clk: input 'sv_domain_b_clk clock,";
    "shared reset remains implicit", "rst_n: input logic,";
    "only annotated source read is redirected", "meta_q = cdc_source_q_sv_domain_b_clk;";
    "unannotated second synchronizer stage is not waived", "sink_q = meta_q;";
    "ordinary reset predicate uses local copy", "if !cdc_rst_n_sv_domain_b_clk";
    "reset gating uses local copy", "cdc_rst_n_sv_domain_b_clk && sink_q";
    "narrow continuous source transfer", "unsafe (cdc) {\n        let cdc_source_q_sv_domain_b_clk: 'sv_domain_b_clk tri logic = source_q;\n    }";
  ];
  if count text "unsafe (cdc)" <> 3 then failwith "pair: expected one data and exactly two reset transfer waivers";
  if contains text "unsafe (cdc) {\n        always_ff" then failwith "whole clocked processes must never be waived";
  let parent = List.assoc "reset_hierarchy.veryl" files in
  expect "single-clock child reset gets a noncollapsing source-domain copy" parent "rst_n: $unsigned(cdc_rst_n_sv_domain_a_clk)";
  expect "second child reset gets a noncollapsing destination-domain copy" parent "rst_n: $unsigned(cdc_rst_n_sv_domain_b_clk)";
  if count parent "rst_n: $unsigned(cdc_rst_n_sv_domain_a_clk)" <> 2 then
    failwith "shared reset fanout must isolate each child variable input";
  expect "single-clock shared contract has explicit domain" (List.assoc "single_shared.veryl" files)
    "clk: input 'sv_domain_clk clock,";
  let signed_text = List.assoc "signed_cross.veryl" files in
  expect "source localparam remains before bridge" signed_text "const WIDTH: i32 = 8;";
  expect "signed bridge is explicitly typed" signed_text "let cdc_source_q_sv_domain_b_clk: 'sv_domain_b_clk tri signed logic<WIDTH> = source_q;";
  expect "CDC bridge avoids authored generate label" (List.assoc "cdc_hygiene.veryl" files)
    "let cdc_source_q_sv_domain_b_clk_:";
  let cast_text = List.assoc "cdc_cast_localparam.veryl" files in
  expect_before "CDC cast width is declared before its alias" cast_text
    "const W: i32 = 8;" "type cast_W = logic<W>;";
  expect_before "CDC cast alias is declared before use" cast_text
    "type cast_W = logic<W>;" "source_q = ((d) as cast_W);";
  let chained_text = List.assoc "cdc_cast_chain.veryl" files in
  List.iter (fun (constant, alias, use) ->
    expect_before "signed CDC cast width precedes alias" chained_text constant alias;
    expect_before "signed CDC cast alias precedes use" chained_text alias use;
    if count chained_text alias <> 1 then failwith "CDC cast alias must be emitted exactly once") [
    "const W: i32 = 8;", "type cast_signed_W = signed logic<W>;", "source_q = ((d) as cast_signed_W);";
    "const NEXT: i32 = (W + 1);", "type cast_signed_NEXT = signed logic<NEXT>;", "next_q = ((d) as cast_signed_NEXT);";
  ];
  if emit sources <> files then
    failwith "CDC bridge naming and order must be deterministic";
  (match Transpiler.to_spade ["cdc", pair] with
  | Error message -> expect "Spade does not silently discard semantic metadata" message "explicit CDC intent is not supported by Spade"
  | Ok _ -> failwith "Spade must reject unsupported CDC metadata");
  List.iter (fun (label, source, message) -> reject label source message) [
    "unannotated data", wrap (stages ^ "always_ff @(posedge b_clk) q <= src;"), "explicit CDC intent is required";
    "listed source does not waive another read", wrap (stages ^ "logic other; always_ff @(posedge a_clk) other <= e; always_ff @(posedge b_clk) begin " ^ crossing ^ "q <= src ^ other; end"), "explicit CDC intent is required";
    "annotation is local to one assignment", wrap (stages ^ "always_ff @(posedge b_clk) begin " ^ crossing ^ "q <= src; r <= src; end"), "explicit CDC intent is required";
    "annotation does not waive condition", wrap (stages ^ "always_ff @(posedge b_clk) if(src) begin " ^ crossing ^ "q <= src; end"), "explicit CDC intent is required";
    "annotation does not waive lvalue index", wrap (stages ^ "logic [1:0] words; always_ff @(posedge b_clk) begin " ^ crossing ^ "words[src] <= src; q <= words[0]; end"), "must be a non-clock, non-reset signal read on the RHS";
    "source not on RHS", wrap (stages ^ "always_ff @(posedge b_clk) begin " ^ crossing ^ "q <= e; end"), "must be a non-clock, non-reset signal read on the RHS";
    "unknown source clock", wrap (stages ^ "(* veryl_cdc = \"no_clk -> b_clk : src\" *) assign q = src;"), "names unknown clock no_clk";
    "same-domain annotation", wrap (stages ^ "(* veryl_cdc = \"a_clk -> a_clk : src\" *) assign q = src;"), "must cross distinct clocks";
    "wrong enclosing clock", wrap (stages ^ "always_ff @(posedge b_clk) begin (* veryl_cdc = \"b_clk -> a_clk : src\" *) q <= src; end"), "does not match enclosing clock";
    "wrong source domain", wrap (stages ^ "logic sink; always_ff @(posedge b_clk) sink <= e; (* veryl_cdc = \"b_clk -> a_clk : src\" *) assign q=src;"), "explicit CDC intent is required";
    "cannot waive clock data", wrap ("(* veryl_cdc = \"a_clk -> b_clk : a_clk\" *) assign q=a_clk; always_ff @(posedge a_clk) r<=d; always_ff @(posedge b_clk) begin end"), "must be a non-clock, non-reset signal read on the RHS";
    "cannot drive clock", wrap (stages ^ "(* veryl_cdc = \"a_clk -> b_clk : src\" *) assign b_clk=src; always_ff @(posedge b_clk) q<=e;"), "cannot drive a clock";
    "unknown attribute", wrap "(* veryl_cdc_typo *) assign q=d;", "unsupported source attribute";
    "missing attribute string", wrap "(* veryl_cdc = 1 *) assign q=d;", "requires a string";
    "malformed attribute", wrap "(* veryl_cdc = \"a_clk => b_clk\" *) assign q=d;", "invalid veryl_cdc syntax";
    "duplicate source", wrap "(* veryl_cdc = \"a_clk -> b_clk : d, d\" *) assign q=d;", "invalid veryl_cdc syntax";
    "attribute on process", wrap "(* veryl_cdc = \"a_clk -> b_clk : d\" *) always_ff @(posedge b_clk) q<=d;", "only valid on an assignment";
    "attribute on block", wrap "always_ff @(posedge b_clk) begin (* veryl_cdc = \"a_clk -> b_clk : d\" *) begin q<=d; end end", "only valid on an assignment";
    "reset attribute on assignment", wrap "(* veryl_shared_sync_reset *) assign q=d;", "only valid on an input port";
    "crossing attribute on port", wrap ~ports:"(* veryl_cdc = \"a_clk -> b_clk : d\" *) input logic extra, " "assign q=d;", "only valid on an assignment";
    "unannotated shared reset", wrap ~ports:"input logic rst_n, " "always_ff @(posedge a_clk) if(!rst_n) q<=0; else q<=d; always_ff @(posedge b_clk) if(!rst_n) r<=0; else r<=e;", "explicit CDC intent is required";
    "reset used as data", wrap ~ports:"(* veryl_shared_sync_reset *) input logic rst_n, " "always_ff @(posedge a_clk) q<=rst_n;", "used as data";
    "reset used as clock", wrap ~ports:"(* veryl_shared_sync_reset *) input logic rst_n, " "always_ff @(posedge rst_n) q<=d;", "used as data";
    "unused reset contract", wrap ~ports:"(* veryl_shared_sync_reset *) input logic rst_n, " "always_ff @(posedge a_clk) q<=d;", "has no reset predicate use";
    "vector reset contract", wrap ~ports:"(* veryl_shared_sync_reset *) input logic [1:0] rst_n, " "always_ff @(posedge a_clk) if(!rst_n) q<=d;", "must be an unsigned scalar input";
    "output reset contract", wrap ~ports:"(* veryl_shared_sync_reset *) output logic rst_n, " "always_ff @(posedge a_clk) if(!rst_n) q<=d;", "must be an unsigned scalar input";
    "shared reset cannot replace explicit data metadata", wrap ~ports:"(* veryl_shared_sync_reset *) input logic rst_n, " (stages ^ "always_ff @(posedge b_clk) if(!rst_n) q<=0; else q<=src;"), "explicit CDC intent is required";
    "reset hidden as child data", "module bad(input logic clk, x, output logic q); always_ff @(posedge clk) q<=x; endmodule\n" ^ wrap ~ports:"(* veryl_shared_sync_reset *) input logic rst_n, " "bad c(.clk(a_clk), .x(rst_n), .q(q));", "used as data";
    "external reset forwarding", wrap ~ports:"(* veryl_shared_sync_reset *) input logic rst_n, " "foreign c(.clk(a_clk), .reset(rst_n), .q(q));", "cannot validate shared reset through external module";
    "procedural local source unsupported", wrap "always_ff @(posedge a_clk) begin logic local; local<=d; end always_ff @(posedge b_clk) begin (* veryl_cdc = \"a_clk -> b_clk : local\" *) q<=local; end", "must be a non-clock, non-reset signal read on the RHS";
    "unpacked source unsupported", wrap "logic source[2]; always_ff @(posedge a_clk) source[0]<=d; (* veryl_cdc = \"a_clk -> b_clk : source\" *) assign q=source[0]; always_ff @(posedge b_clk) r<=e;", "CDC crossing of unpacked array source is not supported";
  ];
  (match Array.to_list Sys.argv with
  | [_] -> ()
  | [_; ("--emit" | "--emit-sv" as mode); directory] ->
      let outputs = if mode = "--emit" then files
        else List.map (fun (name, source) -> name ^ ".sv", source ^ "\n") fixtures in
      List.iter (fun (name, contents) ->
        let channel = open_out_bin (Filename.concat directory name) in
        Fun.protect ~finally:(fun () -> close_out channel) (fun () -> output_string channel contents)) outputs
  | _ -> failwith "usage: test_veryl_cdc.exe [--emit|--emit-sv existing-directory]");
  print_endline "PASS: explicit CDC intent public-entry regressions"
