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
      "module n_expr: output y of n_expr_child must be connected to a plain net or constant outer word" );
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

(* Small executable checks of next-state IR, independent of Spade's text syntax. The external
   four-state RTL cosimulation also checks uninitialised words and uninitialised output holds. *)
type value = Bits of int | Words of int array

let bits = function Bits n -> n | Words _ -> failwith "expected a scalar"

let elaborate source =
  match Transpiler.parse ~file:"memory_test" source with
  | Error message -> failwith message
  | Ok units ->
      let context = Elab.context units in
      match Transpiler.modules_of units with
      | [ m ] -> Elab.module_ir context m
      | [] | _ :: _ :: _ -> failwith "expected one module"

let rec evaluate env = function
  | Ir.Lit (_, n) -> Bits n
  | Ir.Ref name -> List.assoc name env
  | Ir.Index (name, index) -> (
      match List.assoc name env with
      | Words words -> Bits words.(bits (evaluate env index))
      | Bits _ -> failwith "expected an array")
  | Ir.Array values -> Words (Array.of_list (List.map (fun e -> bits (evaluate env e)) values))
  | Ir.Mux (c, yes, no) -> evaluate env (if bits (evaluate env c) <> 0 then yes else no)
  | Ir.Unop (Ir.Logic_not, e) -> Bits (if bits (evaluate env e) = 0 then 1 else 0)
  | Ir.Binop (op, a, b) ->
      let a = bits (evaluate env a) and b = bits (evaluate env b) in
      Bits (match op with
      | Ir.Equal -> if a = b then 1 else 0
      | Ir.Not_equal -> if a <> b then 1 else 0
      | Ir.Logic_and -> if a <> 0 && b <> 0 then 1 else 0
      | Ir.Logic_or -> if a <> 0 || b <> 0 then 1 else 0
      | Ir.Bit_and -> a land b
      | Ir.Bit_or -> a lor b
      | Ir.Bit_xor -> a lxor b
      | Ir.Shift_right -> a lsr b
      | Ir.Add -> a + b
      | Ir.Subtract -> a - b
      | Ir.Multiply -> a * b
      | Ir.Shift_left -> a lsl b
      | Ir.Less -> if a < b then 1 else 0
      | Ir.Less_equal -> if a <= b then 1 else 0
      | Ir.Greater -> if a > b then 1 else 0
      | Ir.Greater_equal -> if a >= b then 1 else 0)
  | Ir.Truncate (width, value) -> Bits (bits (evaluate env value) land ((1 lsl width) - 1))
  | Ir.Unop (Ir.Bit_not, _) | Ir.Concat _ -> failwith "not used by these simulation fixtures"

let cycle (m : Ir.modul) state inputs =
  let env = ref (inputs @ state) and next = ref [] in
  List.iter
    (function
      | Ir.Let def -> env := (def.Ir.let_name, evaluate !env def.Ir.let_value) :: !env
      | Ir.Reg def -> next := (def.Ir.reg_name, evaluate !env def.Ir.reg_value) :: !next
      | Ir.Let_inst _ -> failwith "not used by these simulation fixtures")
    m.Ir.mod_body;
  !next

let memory_source name depth width =
  Printf.sprintf
    {|module %s #(parameter int DEPTH = %d, parameter int BITS = %d)
(input logic tick, input logic enable, input logic write,
 input logic [$clog2(DEPTH)-1:0] address, input logic [BITS-1:0] data,
 output logic [BITS-1:0] result);
  logic [BITS-1:0] storage [DEPTH];
  always_ff @(posedge tick) begin
    if (enable) begin
      if (write) begin
        storage[address] <= data;
        result <= data;
      end else result <= storage[address];
    end
  end
endmodule
|} name depth width

let sequential_tests () =
  let ff = "module flip(input logic tick, input logic d, output logic q); always_ff @(posedge tick) q <= d; endmodule" in
  check_equal "scalar flip-flop: golden text"
    "entity flip(\n    tick: clock,\n    d: bool,\n) -> bool {\n    decl q;\n    reg(tick) q: bool = d;\n    q\n}\n"
    (file_text (emit [ ("flip", ff) ]) "flip.spade");
  let parameter = {|module param #(parameter int N=5) (input logic [N-1:0] a, output logic [N-1:0] y);
    assign y=a; endmodule|} in
  check "default parameters determine widths"
    (contains (file_text (emit [ ("param", parameter) ]) "param.spade") "a: uint<5>");
  List.iter
    (fun (depth, width) ->
      let name = Printf.sprintf "renamed_%d_%d" depth width in
      let source = memory_source name depth width in
      let text = file_text (emit [ (name, source) ]) (name ^ ".spade") in
      let ty = if width = 1 then "bool" else Printf.sprintf "uint<%d>" width in
      check (name ^ ": parameter-derived array and clock")
        (contains text (Printf.sprintf "reg(tick) storage: [%s; %d]" ty depth)
         && contains text "tick: clock");
      let m = elaborate source in
      let state = ref [ ("storage", Words (Array.make depth 0)); ("result", Bits 0) ] in
      let step enable write address data =
        state := cycle m !state
          [ ("enable", Bits enable); ("write", Bits write); ("address", Bits address); ("data", Bits data) ]
      in
      for address = 0 to depth - 1 do
        let data = (address + 1) land ((1 lsl width) - 1) in
        step 1 1 address data;
        check (name ^ ": write through") (List.assoc "result" !state = Bits data)
      done;
      for address = 0 to depth - 1 do
        let data = (address + 1) land ((1 lsl width) - 1) in
        step 1 0 address 0;
        check (name ^ ": registered read") (List.assoc "result" !state = Bits data);
        let held = !state in
        step 0 1 address 0;
        check (name ^ ": disabled write and output hold") (!state = held)
      done)
    [ (2, 1); (4, 7); (8, 13); (64, 16) ];
  List.iter
    (fun depth ->
      let source = Printf.sprintf
        "module static_words(input logic tick, input logic [4:0] data, output logic [4:0] q); logic [4:0] cells [%d]; always_ff @(posedge tick) cells[%d]<=data; assign q=cells[%d]; endmodule"
        depth (depth - 1) (depth - 1) in
      let m = elaborate source in
      let next = cycle m [("cells", Words (Array.make depth 0))] [("data", Bits 17)] in
      let expected = Array.make depth 0 in
      expected.(depth - 1) <- 17;
      check "constant indexing supports singleton and non-power-of-two arrays"
        (List.assoc "cells" next = Words expected);
      if depth = 1 then
        check "Spade singleton arrays require a zero-bit constant index"
          (contains (Emit_spade.module_text m) "cells[0u0]"))
    [1; 3];
  let priority = elaborate {|module priority_memory
(input logic tick, input logic a, input logic b, input logic choose,
 input logic [3:0] first_data, input logic [3:0] last_data, output logic [3:0] q);
 logic [3:0] cells [2];
 wire [3:0] old_word = cells[a];
 always_ff @(posedge tick) begin
   cells[a] <= first_data;
   q <= old_word;
   if (choose) cells[b] <= last_data;
   else cells[b] <= cells[a];
 end
endmodule|} in
  List.iter (fun a -> List.iter (fun b -> List.iter (fun choose ->
    let before = [| 3; 6 |] in
    let expected = Array.copy before in
    expected.(a) <- 9;
    expected.(b) <- if choose = 1 then 12 else before.(a);
    let next = cycle priority [ ("cells", Words before); ("q", Bits 0) ]
      [ ("a", Bits a); ("b", Bits b); ("choose", Bits choose);
        ("first_data", Bits 9); ("last_data", Bits 12) ] in
    check "NBA RHS and aliases read old state, last overlapping write wins"
      (List.assoc "cells" next = Words expected && List.assoc "q" next = Bits before.(a)))
    [0; 1]) [0; 1]) [0; 1];
  let swap = elaborate {|module swap(input logic tick, output logic a, output logic b);
    always_ff @(posedge tick) a <= b;
    always_ff @(posedge tick) b <= a;
    endmodule|} in
  let next = cycle swap [ ("a", Bits 0); ("b", Bits 1) ] [] in
  check "register feedback is not a combinational loop"
    (List.assoc "a" next = Bits 1 && List.assoc "b" next = Bits 0);
  let bank = elaborate {|module generated #(parameter int N=4)
    (input logic tick, input logic we, input logic [1:0] wa, input logic [4:0] data,
     input logic [1:0] ra, output logic [4:0] q);
    logic [N-1:0][4:0] cells;
    for(genvar i=0; i<N; i++) begin : word
      always_ff @(posedge tick) if(we && wa == $clog2(N)'(i)) cells[i] <= data;
    end
    assign q = cells[ra]; endmodule|} in
  let state = ref [ ("cells", Words [|0; 0; 0; 0|]) ] in
  for address = 0 to 3 do
    state := cycle bank !state [ ("we", Bits 1); ("wa", Bits address); ("data", Bits (address + 10)); ("ra", Bits 0) ]
  done;
  check "generated processes own disjoint packed words"
    (List.assoc "cells" !state = Words [|10; 11; 12; 13|]);
  let reject body message =
    let source = "module rejected(input logic clk, input logic other, input logic en, input logic [1:0] addr, input logic [3:0] data, output logic [3:0] q); "
      ^ body ^ " endmodule" in
    check ("reject: " ^ message) (contains (error_of [("rejected", source)]) message)
  in
  List.iter (fun (body, message) -> reject body message)
    [ ("always_ff @(posedge clk) q = data;", "blocking assignments");
      ("always_ff @(posedge clk) q[0] <= en; always_ff @(posedge clk) q[0]<=en;", "overlapping always_ff drivers");
      ("always_ff @(posedge clk) q <= data; always_ff @(posedge clk) q <= data;", "overlapping always_ff drivers");
      ("always_ff @(posedge clk) q <= data; assign q=data;", "two drivers");
      ("always_ff @(posedge clk) q <= data; always_ff @(posedge other) q <= data;", "multiple clocks");
      ("always_ff @(posedge en) q <= {4{en}};", "cannot be used as data");
      ("always_ff @(posedge addr) q <= data;", "must be a one-bit input");
      ("always_ff @(posedge clk) begin logic tmp; q <= data; end", "local declarations");
      ("always_ff @(posedge clk) case(en) default: q<=data; default: q<=data; endcase", "multiple defaults");
      ("always_ff @(posedge clk) for(int i=0;i<addr;i++) q<=data;", "addr is not a constant");
      ("always_ff @(posedge clk) $display(\"x\"); assign q=data;", "system tasks");
      ("logic [3:0] cells [3]; always_ff @(posedge clk) cells[addr]<=data; assign q=cells[addr];", "power-of-two");
      ("logic [3:0] cells [1]; always_ff @(posedge clk) cells[en]<=data; assign q=data;", "dynamic indexing of a one-word array");
      ("logic [3:0] cells [4]; always_ff @(posedge clk) cells[en]<=data; assign q=data;", "index of cells must be 2 bits");
      ("logic [3:0] cells [4]; always_ff @(posedge clk) cells[4]<=data; assign q=data;", "outside array");
      ("logic [3:0] cells [4]; always_ff @(posedge clk) cells<=data; assign q=data;", "whole-array writes");
      ("logic [3:0] cells [4]; assign q=cells;", "whole-array values");
      ("logic [3:0] cells [4]; assign cells[0]=data; assign q=data;", "continuous unpacked array writes");
      ("logic [3:0] cells [4]; always_ff @(posedge clk) cells[addr]<=data; always_ff @(posedge clk) cells[0]<=data; assign q=data;", "overlapping always_ff drivers");
      ("logic [3:0] cells [4:1]; assign q=data;", "array ranges must end at index 0");
      ("logic [3:0] cells [1025]; assign q=data;", "array length");
      ("logic [3:0] cells [4][4]; assign q=data;", "more than one unpacked dimension");
      ("logic [3:0] cells [4]; always_ff @(posedge clk) cells[0][4]<=en; assign q=data;", "outside array");
      ("logic [3:0] x=4'd0; assign q=x;", "initialised in its declaration");
      ("wire [3:0] x; always_ff @(posedge clk) x<=data; assign q=x;", "cannot drive wire");
      ("bit [3:0] x; always_ff @(posedge clk) x<=data; assign q=x;", "unsupported two-state coercion and zero initialisation");
      ("bit [3:0] x; assign x=q; always_ff @(posedge clk) q<=data;", "unsupported two-state coercion and zero initialisation");
      ("logic [3:0] x; always_ff @(posedge clk) q<=x;", "read but never driven");
      ("wire [3:0] x=x & data; always_ff @(posedge clk) q<=x;", "combinational loop");
      ("always_ff @(posedge clk) q<=en;", "needs a 4-bit value");
      ("for(genvar i=0;i<4;i++) begin wire x=missing; end assign q=data;", "missing is not declared");
      ("for(genvar i=0;i<4;i=i+2) always_ff @(posedge clk) q<=data;", "unit increment");
      ("for(genvar i=0;i<4;i++) always_ff @(posedge clk) q<=data;", "overlapping always_ff drivers");
      ("always_ff @(posedge clk) q<=q & data; assign q[0]=q[0];", "bit by bit and as a whole");
      ("always_ff @(negedge clk) q<=data;", "posedge");
      ("always_ff @(posedge clk or posedge en) q<=data;", "expected ')'") ];
  check "reject sized constant arithmetic overflow in array indices"
    (contains (error_of [("sized_index", {|module sized_index(input logic clk, input logic d, output logic q);
      logic cells [4]; always_ff @(posedge clk) cells[2'd3 + 2'd1] <= d; assign q = cells[0]; endmodule|})])
       "constant arithmetic overflow");
  check "reject host integer overflow in array lengths"
    (contains (error_of [("large_array", {|module large_array(input logic clk, input logic d, output logic q);
      logic cells [(4611686018427387903 * 2) + 4]; always_ff @(posedge clk) cells[0] <= d; assign q = cells[0]; endmodule|})])
       "constant arithmetic overflow");
  check "reject negative host multiplication overflow"
    (contains (error_of [("negative_overflow", {|module negative_overflow(input logic clk, input logic d, output logic q);
      logic cells [((0 - 4611686018427387903) - 1) * (0 - 1)];
      always_ff @(posedge clk) cells[0] <= d; assign q = cells[0]; endmodule|})])
       "constant arithmetic overflow");
  let child = "module child(input logic clk, input logic d, output logic q); always_ff @(posedge clk) q<=d; endmodule " in
  check "sequential hierarchy propagates clock types"
    (contains (file_text (emit [("hierarchy", child ^ "module top(input logic clk, input logic d, output logic q); child u(.clk(clk),.d(d),.q(q)); endmodule")]) "hierarchy.spade")
       "inst child(clk: clk, d: d)");
  check "parameter overrides produce a specialized entity"
    (contains (file_text (emit [("override", "module leaf #(parameter int N=4)(input logic [N-1:0] d,output logic [N-1:0] q); assign q=d; endmodule module top(input logic [3:0] d,output logic [3:0] q); leaf #(.N(4)) u(.d(d),.q(q)); endmodule")]) "override.spade")
       "entity leaf__p0")

let () =
  sequential_tests ();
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
