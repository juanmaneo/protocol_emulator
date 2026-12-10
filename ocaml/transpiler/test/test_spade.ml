(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* Golden checks for the Spade emitter. Each expected text is what the emitter writes for its source,
   read against the SystemVerilog it came from. The Spade compiler and the co-simulation in
   scripts/test_spade_alu.sh check the same pe_alu_slice text against the RTL. *)

open Sv_transpiler

let failures = ref 0

let check name condition =
  if not condition then begin
    incr failures;
    Printf.printf "FAIL: %s\n" name
  end

let check_equal name expected actual =
  if expected <> actual then begin
    incr failures;
    Printf.printf "FAIL: %s\n--- expected:\n%s\n--- actual:\n%s\n" name expected actual
  end

let contains text piece =
  let length = String.length piece in
  let rec search index =
    index + length <= String.length text && (String.sub text index length = piece || search (index + 1))
  in
  search 0

(* The emitted files, or one pseudo-file that holds the error. *)
let emit sources =
  match Transpiler.to_spade sources with Ok files -> files | Error message -> [ ("error", message) ]

let error_of sources =
  match Transpiler.to_spade sources with Ok _ -> "no error" | Error message -> message

let file_text files name =
  match List.assoc_opt name files with Some text -> text | None -> "no file " ^ name

let pkg_source =
  {|package pe_pkg;
  localparam logic [2:0] ALU_AND = 3'd4;
  localparam logic [2:0] ALU_OR = 3'd5;
  localparam logic [2:0] ALU_XOR = 3'd6;
endpackage
|}

let carry_hop_source =
  {|// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// cout = g | (p & cin) for one slice. Kept as a module of its own, so it maps to one AND-OR cell.
/* verilator lint_off DECLFILENAME */
module pe_carry_hop (
    input  logic g,
    input  logic p,
    input  logic cin,
    output logic cout
);
  assign cout = g | (p & cin);
endmodule
/* verilator lint_on DECLFILENAME */
|}

let carry_hop_expected =
  {|// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// cout = g | (p & cin) for one slice. Kept as a module of its own, so it maps to one AND-OR cell.
entity pe_carry_hop(
    g: bool,
    p: bool,
    cin: bool,
) -> bool {
    let cout: bool = (g || (p && cin));
    cout
}
|}

let alu_source =
  {|// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One 4-bit slice of the datapath ALU. Slices are chained through `cin` and `cout`, so
// the carry ripples from slice 0 upwards. Logic operations pass `cin` through to `cout`;
// only the top slice's carry is used, and only by arithmetic operations.
//
// The carry is written from generate and propagate terms of the operands, not as `r + s + cin`.
// `cout` is one pe_carry_hop of those terms and `cin`, so `cin` crosses one AND-OR gate per slice.
// The hop is a module of its own because synthesis otherwise shares the internal carries with
// `cout` and builds a ripple of several gates per slice, which sets the clock period.
module pe_alu_slice (
    input  logic [2:0] fn,
    input  logic [3:0] r,
    input  logic [3:0] s,
    input  logic       cin,
    output logic [3:0] f,
    output logic       cout
);

  logic [3:0] s_inv;
  logic [3:0] g;
  logic [3:0] p;
  logic [3:0] c;
  logic [3:0] f_arith;
  logic [3:0] f_logic;
  logic       group_g;
  logic       group_p;

  // Subtraction is R + ~S + carry_in: fn 2 (SUB) and 3 (SBC).
  assign s_inv   = s ^ {4{fn[1] & ~fn[2]}};
  assign g       = r & s_inv;
  assign p       = r ^ s_inv;

  // c[i] is the carry into bit i; cin is the last term of each.
  assign c[0]    = cin;
  assign c[1]    = g[0] | (p[0] & cin);
  assign c[2]    = g[1] | (p[1] & g[0]) | (p[1] & p[0] & cin);
  assign c[3]    = g[2] | (p[2] & g[1]) | (p[2] & p[1] & g[0]) | (p[2] & p[1] & p[0] & cin);
  assign f_arith = p ^ c;

  // A logic operation (fn 4..7) passes the carry through: it generates nothing and propagates.
  assign group_g = !fn[2] && (g[3] | (p[3] & g[2]) | (p[3] & p[2] & g[1]) | (p[3] & p[2] & p[1] & g[0]));
  assign group_p = fn[2] || (&p);
  pe_carry_hop u_hop (
      .g   (group_g),
      .p   (group_p),
      .cin,
      .cout
  );

  assign f_logic = (fn == pe_pkg::ALU_AND) ? (r & s)
                 : (fn == pe_pkg::ALU_OR)  ? (r | s)
                 : (fn == pe_pkg::ALU_XOR) ? (r ^ s)
                 :                   (r & ~s);

  // fn 0..3 are the adder operations; fn 4..7 are logic operations.
  assign f = fn[2] ? f_logic : f_arith;
endmodule

// cout = g | (p & cin) for one slice. Kept as a module of its own, so it maps to one AND-OR cell.
/* verilator lint_off DECLFILENAME */
module pe_carry_hop (
    input  logic g,
    input  logic p,
    input  logic cin,
    output logic cout
);
  assign cout = g | (p & cin);
endmodule
/* verilator lint_on DECLFILENAME */
|}

let alu_expected =
  {|// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One 4-bit slice of the datapath ALU. Slices are chained through `cin` and `cout`, so
// the carry ripples from slice 0 upwards. Logic operations pass `cin` through to `cout`;
// only the top slice's carry is used, and only by arithmetic operations.
//
// The carry is written from generate and propagate terms of the operands, not as `r + s + cin`.
// `cout` is one pe_carry_hop of those terms and `cin`, so `cin` crosses one AND-OR gate per slice.
// The hop is a module of its own because synthesis otherwise shares the internal carries with
// `cout` and builds a ripple of several gates per slice, which sets the clock period.
entity pe_alu_slice(
    alu_fn: uint<3>,
    r: uint<4>,
    s: uint<4>,
    cin: bool,
) -> (uint<4>, bool) {
    // Subtraction is R + ~S + carry_in: fn 2 (SUB) and 3 (SBC).
    let s_inv: uint<4> = (s ^ (if ((((alu_fn >> 1u3) & 1u3) != 0u3) && (!(((alu_fn >> 2u3) & 1u3) != 0u3))) { 15u4 } else { 0u4 }));
    let g: uint<4> = (r & s_inv);
    let p: uint<4> = (r ^ s_inv);

    // c[i] is the carry into bit i; cin is the last term of each.
    let c_1: bool = ((((g >> 0u4) & 1u4) != 0u4) || ((((p >> 0u4) & 1u4) != 0u4) && cin));
    let c_2: bool = (((((g >> 1u4) & 1u4) != 0u4) || ((((p >> 1u4) & 1u4) != 0u4) && (((g >> 0u4) & 1u4) != 0u4))) || (((((p >> 1u4) & 1u4) != 0u4) && (((p >> 0u4) & 1u4) != 0u4)) && cin));
    let c_3: bool = ((((((g >> 2u4) & 1u4) != 0u4) || ((((p >> 2u4) & 1u4) != 0u4) && (((g >> 1u4) & 1u4) != 0u4))) || (((((p >> 2u4) & 1u4) != 0u4) && (((p >> 1u4) & 1u4) != 0u4)) && (((g >> 0u4) & 1u4) != 0u4))) || ((((((p >> 2u4) & 1u4) != 0u4) && (((p >> 1u4) & 1u4) != 0u4)) && (((p >> 0u4) & 1u4) != 0u4)) && cin));
    let c: uint<4> = concat((if c_3 { 1u1 } else { 0u1 }), concat((if c_2 { 1u1 } else { 0u1 }), concat((if c_1 { 1u1 } else { 0u1 }), (if cin { 1u1 } else { 0u1 }))));
    let f_arith: uint<4> = (p ^ c);

    // A logic operation (fn 4..7) passes the carry through: it generates nothing and propagates.
    let group_g: bool = ((!(((alu_fn >> 2u3) & 1u3) != 0u3)) && ((((((g >> 3u4) & 1u4) != 0u4) || ((((p >> 3u4) & 1u4) != 0u4) && (((g >> 2u4) & 1u4) != 0u4))) || (((((p >> 3u4) & 1u4) != 0u4) && (((p >> 2u4) & 1u4) != 0u4)) && (((g >> 1u4) & 1u4) != 0u4))) || ((((((p >> 3u4) & 1u4) != 0u4) && (((p >> 2u4) & 1u4) != 0u4)) && (((p >> 1u4) & 1u4) != 0u4)) && (((g >> 0u4) & 1u4) != 0u4))));
    let group_p: bool = ((((alu_fn >> 2u3) & 1u3) != 0u3) || (p == 15u4));
    let cout: bool = inst pe_carry_hop(g: group_g, p: group_p, cin: cin);
    let f_logic: uint<4> = (if (alu_fn == 4u3) { (r & s) } else { (if (alu_fn == 5u3) { (r | s) } else { (if (alu_fn == 6u3) { (r ^ s) } else { (r & (~s)) }) }) });

    // fn 0..3 are the adder operations; fn 4..7 are logic operations.
    let f: uint<4> = (if (((alu_fn >> 2u3) & 1u3) != 0u3) { f_logic } else { f_arith });
    (f, cout)
}

// cout = g | (p & cin) for one slice. Kept as a module of its own, so it maps to one AND-OR cell.
entity pe_carry_hop(
    g: bool,
    p: bool,
    cin: bool,
) -> bool {
    let cout: bool = (g || (p && cin));
    cout
}
|}

let bindings_source =
  {|module pair (input logic [3:0] a, output logic [3:0] x, output logic y);
  assign x = a;
  assign y = a[0];
endmodule

module leaf (input logic a, output logic y);
  assign y = a;
endmodule

module bindings (input logic [3:0] a, output logic [3:0] o, output logic q, output logic r, output logic w);
  pair u_both (.a(a), .x(o), .y(q));
  pair u_drop (.a(a), .x(), .y(r));
  leaf u_one (.a(a[0]), .y());
  pair u_none (.a(a), .x(), .y());
  assign w = a[1];
endmodule
|}

(* Each error is named by the module it stops, so that the message says where to look. *)
let error_cases =
  [
    ( "an always_ff block is an error",
      {|module n_ff (input logic clk, input logic d, output logic q);
  always_ff @(posedge clk) q <= d;
endmodule
|},
      "module n_ff: always_ff blocks are not supported yet" );
    ( "a module parameter is an error",
      {|module n_param #(parameter int N = 4) (input logic [N-1:0] a, output logic [N-1:0] y);
  assign y = a;
endmodule
|},
      "module n_param: module parameters are not supported yet" );
    ( "a combinational loop is an error",
      {|module n_loop (output logic y);
  assign y = ~y;
endmodule
|},
      "module n_loop: combinational loop through y" );
    ( "a value of the wrong width is an error",
      {|module n_width (input logic [1:0] a, output logic [3:0] y);
  assign y = a;
endmodule
|},
      "module n_width: y needs a 4-bit value, but this value is 2 bits wide" );
    ( "an undriven output is an error",
      {|module n_undriven (input logic a, output logic y);
endmodule
|},
      "module n_undriven: output y is never driven" );
    ( "a module without outputs is an error",
      {|module n_none (input logic a);
endmodule
|},
      "module n_none: a module needs an output, and this one has none" );
    ( "a net with two drivers is an error",
      {|module n_two (input logic a, output logic y);
  assign y = a;
  assign y = ~a;
endmodule
|},
      "module n_two: y has two drivers" );
    ( "a vector with one undriven bit is an error",
      {|module n_partial (input logic a, output logic [1:0] y);
  assign y[0] = a;
endmodule
|},
      "module n_partial: bit 1 of y is never driven" );
    ( "an unsized literal is an error",
      {|module n_unsized (output logic [1:0] y);
  assign y = 2;
endmodule
|},
      "module n_unsized: the literal 2 needs a size, such as 4'd2" );
    ( "an instance of a module outside the sources is an error",
      {|module n_unknown (input logic a, output logic y);
  nosuch u (.a(a), .y(y));
endmodule
|},
      "module n_unknown: module nosuch is not in the sources" );
    ( "an instance of a module without outputs is an error",
      {|module n_sinker (input logic a, output logic y);
  n_sink u (.a(a));
  assign y = a;
endmodule

module n_sink (input logic a);
endmodule
|},
      "module n_sinker: module n_sink has no output, so an instance of it cannot be written in Spade" );
    ( "an input port left unconnected is an error",
      {|module n_child (input logic a, output logic y);
  assign y = a;
endmodule

module n_parent (input logic b, output logic y);
  n_child u (.y(y));
endmodule
|},
      "module n_parent: input port a of n_child is not connected" );
    ( "an output connected to an expression is an error",
      {|module n_expr_child (input logic a, output logic y);
  assign y = a;
endmodule

module n_expr (input logic a, output logic y, output logic z);
  n_expr_child u (.a(a), .y(y & z));
endmodule
|},
      "module n_expr: output y of n_expr_child must be connected to a plain net" );
    ( "a Spade keyword as a port name is an error",
      {|module n_word (input logic set, output logic y);
  assign y = set;
endmodule
|},
      "module n_word: set is a Spade keyword and cannot be used as a name" );
    ( "a package constant with no package in the sources is an error",
      {|module n_pkg (output logic [2:0] y);
  assign y = pe_pkg::ALU_AND;
endmodule
|},
      "module n_pkg: package pe_pkg is not in the sources" );
    ( "a module defined twice is an error",
      {|module n_twice (input logic a, output logic y);
  assign y = a;
endmodule

module n_twice (input logic a, output logic y);
  assign y = a;
endmodule
|},
      "module n_twice is defined more than once" );
  ]

let () =
  check_equal "carry hop: golden text" carry_hop_expected
    (file_text (emit [ ("pe_carry_hop", carry_hop_source) ]) "pe_carry_hop.spade");
  check_equal "ALU slice: golden text, with fn renamed to alu_fn and the carry hop instanced"
    alu_expected
    (file_text (emit [ ("pe_pkg", pkg_source); ("pe_alu_slice", alu_source) ]) "pe_alu_slice.spade");
  check "a package alone produces no Spade" (emit [ ("pe_pkg", pkg_source) ] = []);
  check "one file per source, and an instance reaches a module in another file"
    (let files =
       emit
         [
           ("leaf_file", "module m_leaf (input logic a, output logic y);\n  assign y = a;\nendmodule\n");
           ("top_file", "module m_top (input logic a, output logic y);\n  m_leaf u (.a(a), .y(y));\nendmodule\n");
         ]
     in
     List.map fst files = [ "leaf_file.spade"; "top_file.spade" ]
     && contains (file_text files "top_file.spade") "    let y: bool = inst m_leaf(a: a);");
  let bindings = file_text (emit [ ("bindings", bindings_source) ]) "bindings.spade" in
  check "instance results: a pair bound whole" (contains bindings "    let (o, q): (uint<4>, bool) = inst pair(a: a);");
  check "instance results: a dropped output is _" (contains bindings "    let (_, r): (uint<4>, bool) = inst pair(a: a);");
  check "instance results: all outputs dropped is _" (contains bindings "    let _ = inst pair(a: a);");
  check "instance results: a single dropped output is _ with its type"
    (contains bindings "    let _: bool = inst leaf(a: ");
  List.iter
    (fun (name, source, message) -> check_equal name message (error_of [ ("test", source) ]))
    error_cases;
  if !failures > 0 then begin
    Printf.printf "%d failure(s)\n" !failures;
    exit 1
  end
  else print_endline "spade tests passed"
