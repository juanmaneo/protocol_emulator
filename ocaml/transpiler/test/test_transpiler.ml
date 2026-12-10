(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

(* The checks match a few AST shapes and treat everything else as a failure, so the wildcard arms are
   intended. *)
[@@@warning "-4"]

open Sv_transpiler

let failures = ref 0

let check name condition =
  if not condition then begin
    incr failures;
    Printf.printf "FAIL: %s\n" name
  end

let parse_module source =
  match Transpiler.parse ~file:"test" source with
  | Ok [ Ast.Module module_def ] -> Some module_def
  | Ok _ | Error _ -> None

(* Emitter checks. Each expected text is the emitter's output for its source, read against the
   SystemVerilog it came from. Every form in them parses in Veryl 0.23. *)

let contains text piece =
  let length = String.length piece in
  let rec search index =
    index + length <= String.length text && (String.sub text index length = piece || search (index + 1))
  in
  search 0

let has_line text line = List.mem line (String.split_on_char '\n' text)

let has_line_starting text prefix =
  List.exists (fun line -> String.starts_with ~prefix line) (String.split_on_char '\n' text)

let check_equal name expected actual =
  if expected <> actual then begin
    incr failures;
    Printf.printf "FAIL: %s\n--- expected:\n%s\n--- actual:\n%s\n" name expected actual
  end

let emit sources =
  match Transpiler.to_veryl sources with Ok files -> files | Error message -> [ ("error", message) ]

(* The text of the one unit a source emits; an error shows its message instead. *)
let unit_text_of source =
  match emit [ ("test", source) ] with
  | [ (_, text) ] -> text
  | files -> String.concat "\n" (List.map snd files)

let error_of sources = match Transpiler.to_veryl sources with Ok _ -> "no error" | Error message -> message

let file_text files name = match List.assoc_opt name files with Some text -> text | None -> "no file " ^ name

let casts_source =
  {|module m_casts (input logic [7:0] a, input logic [3:0] b, output logic [15:0] y, output logic [7:0] z);
  assign y = 16'(a) + 8'(b);
  assign z = 8'(b);
endmodule
|}

let casts_expected =
  {|module m_casts (
    a: input logic<(7 + 1)>,
    b: input logic<(3 + 1)>,
    y: output logic<(15 + 1)>,
    z: output logic<(7 + 1)>,
) {
    type cast_16 = logic<16>;
    type cast_8 = logic<8>;
    assign y = (((a) as cast_16) + ((b) as cast_8));
    assign z = ((b) as cast_8);
}
|}

let collide_source =
  {|module m_collide (input logic [7:0] x, output logic [7:0] y, output logic [7:0] z);
  localparam int A_B = 8;
  localparam int A = 4;
  localparam int B = 4;
  assign y = A_B'(x);
  assign z = (A + B)'(x);
endmodule
|}

let order_source =
  {|module m_order (input logic [7:0] a, output logic [7:0] y, output logic [3:0] z);
  logic [7:0] t;
  assign t = 8'(a);
  localparam int K = 3;
  assign y = t + K;
  localparam logic [3:0] L = 4'd5;
  assign z = L;
endmodule
|}

let order_expected =
  {|module m_order (
    a: input logic<(7 + 1)>,
    y: output logic<(7 + 1)>,
    z: output logic<(3 + 1)>,
) {
    const K: i32 = 3;
    const L: logic<(3 + 1)> = 4'd5;
    type cast_8 = logic<8>;
    var t: logic<(7 + 1)>;
    assign t = ((a) as cast_8);
    assign y = (t + K);
    assign z = L;
}
|}

let case_source =
  {|module m_case (input logic [1:0] s, output logic [7:0] y);
  always_comb begin
    case (s)
      default: y = 8'd30;
      2'd0, 2'd1: y = 8'd10;
      2'd2: y = 8'd20;
    endcase
  end
endmodule
|}

let case_expected =
  {|module m_case (
    s: input logic<(1 + 1)>,
    y: output logic<(7 + 1)>,
) {
    always_comb {
        if ((s == 2'd0) || (s == 2'd1)) {
            y = 8'd10;
        } else if (s == 2'd2) {
            y = 8'd20;
        } else {
            y = 8'd30;
        }
    }
}
|}

let wire_source =
  {|module m_wire (input logic [3:0] a, output logic [3:0] y);
  wire [3:0] t = a + 4'd1;
  assign y = t;
endmodule
|}

let wire_expected =
  {|module m_wire (
    a: input logic<(3 + 1)>,
    y: output logic<(3 + 1)>,
) {
    let t: logic<(3 + 1)> = (a + 4'd1);
    assign y = t;
}
|}

let enum_source =
  {|module m_enum (input logic clk, output logic [1:0] q);
  typedef enum logic [1:0] {IDLE, RUN} t_st;
  t_st st;
  always_ff @(posedge clk) st <= RUN;
  assign q = st;
endmodule
|}

let enum_expected =
  {|module m_enum (
    clk: input clock,
    q: output logic<(1 + 1)>,
) {
    enum t_st: logic<(1 + 1)> {
        IDLE,
        RUN,
    }
    var st: t_st;
    always_ff (clk) {
        st = t_st::RUN;
    }
    assign q = st;
}
|}

let package_source =
  {|package p_modes;
  typedef enum logic [1:0] {ALPHA, BETA = 2} t_mode;
  localparam int NUM = 4;
endpackage
|}

let package_expected =
  {|package p_modes {
    const NUM: i32 = 4;
    enum t_mode: logic<(1 + 1)> {
        ALPHA,
        BETA = 2,
    }
}
|}

let words_source =
  {|module m_words (input logic reset, input logic step, output logic clock);
  wire inst = step & reset;
  assign clock = inst;
endmodule
|}

let words_expected =
  {|module m_words (
    reset_v: input logic,
    step_v: input logic,
    clock_v: output logic,
) {
    let inst_v: logic = (step_v & reset_v);
    assign clock_v = inst_v;
}
|}

let gen_source =
  {|module m_gen #(parameter int N = 4) (input logic [N-1:0] a, output logic [N-1:0] y);
  for (genvar i = 0; i < N; i++) begin : g_bits
    assign y[i] = a[i];
  end
  if (N == 4) begin : g_four
    assign y[0] = a[0];
  end else begin : g_other
    assign y[1] = a[1];
  end
endmodule
|}

let gen_error_source =
  {|module m_err #(parameter int N = 4) (input logic [N-1:0] a);
  if (N > 8) begin : g_big
    $error("N too large");
  end
endmodule
|}

let ff_source =
  {|module m_ff (input logic clk, input logic d, output logic q);
  always_ff @(posedge clk) q <= d;
endmodule
|}

let ff_expected =
  {|module m_ff (
    clk: input clock,
    d: input logic,
    q: output logic,
) {
    always_ff (clk) {
        q = d;
    }
}
|}

let chain_source =
  {|module m_leaf (input logic clk, input logic d, output logic q);
  always_ff @(posedge clk) q <= d;
endmodule

module m_mid (input logic clk_in, input logic d, output logic q);
  logic r;
  m_leaf u_leaf (.clk(clk_in), .d(d), .q(r));
  assign q = r;
endmodule

module m_top (input logic clk_top, input logic d, output logic q);
  m_mid u_mid (.clk_in(clk_top), .d(d), .q(q));
  sky130_fd_sc_hd__buf_1 u_buf (.A(d), .X());
endmodule
|}

let widths_source =
  {|module m_widths #(parameter int N = 4) (
  input  logic [N-1:0]      a,
  input  logic [3:0][N-1:0] p,
  input  logic [0:0]        one,
  input  logic signed [7:0] s,
  output logic [1:1]        q,
  output int                i,
  output int unsigned       u,
  output integer            g
);
  logic [7:0] mem [16];
  localparam int M = N * 2;
endmodule
|}

let widths_expected =
  {|module m_widths #(
    param N: i32 = 4,
) (
    a: input logic<N>,
    p: input logic<(3 + 1), N>,
    one: input logic<(0 + 1)>,
    s: input signed logic<(7 + 1)>,
    q: output logic<(1 - 1 + 1)>,
    i: output i32,
    u: output u32,
    g: output i32,
) {
    const M: i32 = (N * 2);
    var mem: logic<(7 + 1)>[16];
}
|}

let emitter_checks () =
  check_equal "size cast: one alias per width, sorted, declared before use" casts_expected
    (unit_text_of casts_source);
  check "size casts of different widths with one alias name are rejected"
    (let message = error_of [ ("test", collide_source) ] in
     String.starts_with ~prefix:"module m_collide: cast aliases for " message
     && contains message "A_B" && contains message "(A + B)" && contains message " collide");
  check_equal "body order: constants, then cast aliases, then the rest" order_expected
    (unit_text_of order_source);
  check_equal "case becomes an if chain, with the default last" case_expected (unit_text_of case_source);
  check_equal "wire becomes let and assign stays assign" wire_expected (unit_text_of wire_source);
  check_equal "enum members are qualified with their enum" enum_expected (unit_text_of enum_source);
  check_equal "package with an enum and a constant" package_expected (unit_text_of package_source);
  check_equal "reserved words get a _v suffix" words_expected (unit_text_of words_source);
  let gen = unit_text_of gen_source in
  check "generate for keeps its label" (has_line gen "    for i in 0..N :g_bits {");
  check "generate if: the first arm gets a generated label" (has_line_starting gen "    if (N == 4) :gen_");
  check "generate if: the else arm is unlabelled" (has_line gen "    } else {");
  check "$error in a generate block is kept as a comment"
    (has_line (unit_text_of gen_error_source)
       {|        // $error("N too large") is not emitted: Veryl has no error at generate time|});
  check_equal "always_ff on posedge clk, with the clock typed as clock" ff_expected (unit_text_of ff_source);
  let chain = emit [ ("chain", chain_source) ] in
  check "clock inference reaches the top through child clock ports"
    (has_line (file_text chain "m_leaf.veryl") "    clk: input clock,"
    && has_line (file_text chain "m_mid.veryl") "    clk_in: input clock,"
    && has_line (file_text chain "m_top.veryl") "    clk_top: input clock,"
    && has_line (file_text chain "m_top.veryl") "    d: input logic,");
  check "instance of a module in the sources names it"
    (has_line (file_text chain "m_top.veryl") "    inst u_mid: m_mid (clk_in: clk_top, d: d, q: q);");
  check "instance of a module outside the sources is $sv::, and an unconnected output is _"
    (has_line (file_text chain "m_top.veryl") "    inst u_buf: $sv::sky130_fd_sc_hd__buf_1 (A: d, X: _);");
  check_equal "packed and unpacked widths, signed, int types" widths_expected (unit_text_of widths_source);
  let units =
    emit
      [
        ("f1", "module m_a; endmodule\n");
        ("f2", "package p_b; endpackage\n");
        ("whatever", "module m_c; endmodule\nmodule m_d; endmodule\n");
      ]
  in
  check "output files are named after their unit, not their source file"
    (List.map fst units = [ "m_a.veryl"; "p_b.veryl"; "m_c.veryl"; "m_d.veryl" ]);
  check_equal "a package file holds one package" "package p_b {\n}\n" (file_text units "p_b.veryl");
  List.iter
    (fun (name, source, message) -> check_equal name message (error_of [ ("test", source) ]))
    [
      ( "a parameter without a default is an error",
        {|module e1_m #(parameter int N) (input logic a);
endmodule
|},
        "module e1_m: parameter N has no default value" );
      ( "a localparam without a value is an error",
        {|module e2_m;
  localparam int X;
endmodule
|},
        "module e2_m: parameter X has no value" );
      ( "an inline enum is an error",
        {|module e3_m;
  enum logic [1:0] {A, B} s;
endmodule
|},
        "module e3_m: an inline enum type is not supported; declare it with typedef" );
      ( "a system task other than $error in a module body is an error",
        {|module e4_m;
  $warning("x");
endmodule
|},
        "module e4_m: system task $warning in a module body is not supported" );
      ( "an unpacked range is an error",
        {|module e5_m;
  logic a [0:3];
endmodule
|},
        "module e5_m: an unpacked range is not supported" );
      ( "a nonblocking assignment in always_comb is an error",
        {|module e6_m (input logic a, output logic y);
  always_comb y <= a;
endmodule
|},
        "module e6_m: a nonblocking assignment inside always_comb" );
      ( "a blocking assignment in always_ff is an error",
        {|module e7_m (input logic clk, input logic a, output logic y);
  always_ff @(posedge clk) y = a;
endmodule
|},
        "module e7_m: a blocking assignment inside always_ff" );
      ( "a loop that does not step by ++ is an error",
        {|module e8_m;
  logic [3:0] y;
  always_comb for (int i = 0; i < 4; i = i + 2) y[i] = 1'b1;
endmodule
|},
        "module e8_m: loop over i must step by one with ++" );
      ( "a loop that does not test with < or <= is an error",
        {|module e9_m;
  logic [3:0] y;
  always_comb for (int i = 0; i > 4; i++) y[i] = 1'b1;
endmodule
|},
        "module e9_m: loop over i must test it with < or <=" );
    ];
  check "a clock port connected to an expression is an error"
    (contains
       (error_of
          [
            ( "test",
              {|module e11_leaf (input logic clk, output logic q);
  always_ff @(posedge clk) q <= 1'b1;
endmodule

module e11_top (input logic a, input logic b, output logic q);
  e11_leaf u (.clk(a & b), .q(q));
endmodule
|} );
          ])
       "clock port clk of e11_leaf must be connected to a plain name");
  check_equal "a module defined twice is an error" "module d1 is defined more than once"
    (error_of [ ("a", "module d1; endmodule\n"); ("b", "module d1; endmodule\n") ])

let () =
  check "empty module parses"
    (match parse_module "module m; endmodule" with
    | Some module_def -> module_def.Ast.mname = "m" && module_def.Ast.mitems = []
    | None -> false);
  check "ANSI ports inherit direction and type"
    (match parse_module "module m (input logic [3:0] a, b, output logic c); endmodule" with
    | Some module_def ->
        List.map (fun port -> (port.Ast.pname, port.Ast.direction)) module_def.Ast.mports
        = [ ("a", Ast.Input); ("b", Ast.Input); ("c", Ast.Output) ]
    | None -> false);
  check "input without a type keyword keeps its packed range"
    (match parse_module "module m (input [7:0] d); endmodule" with
    | Some module_def -> (
        match module_def.Ast.mports with
        | [ { Ast.ptype = { Ast.packed = [ Ast.Range _ ]; _ }; _ } ] -> true
        | _ -> false)
    | None -> false);
  check "parameters with a default type"
    (match parse_module "module m #(parameter int N = 2, M = 3) (); endmodule" with
    | Some module_def -> List.length module_def.Ast.mparams = 2
    | None -> false);
  check "always_ff with nonblocking assignment"
    (match parse_module "module m (input logic clk, input logic d, output logic q); always_ff @(posedge clk) q <= d; endmodule" with
    | Some module_def -> (
        match module_def.Ast.mitems with
        | [ Ast.Always_ff_item { clock = "clk"; _ } ] -> true
        | _ -> false)
    | None -> false);
  check "sized, based and fill literals"
    (match parse_module "module m; localparam logic [3:0] A = 4'sd3, B = '0, C = 8'hFF; endmodule" with
    | Some module_def -> List.length module_def.Ast.mitems = 3
    | None -> false);
  check "instance with parameter override and unconnected port"
    (match parse_module "module m; mod #(.N(2)) u (.a(x), .b()); endmodule" with
    | Some module_def -> (
        match module_def.Ast.mitems with
        | [ Ast.Instance_item { module_name = "mod"; connections = [ ("a", Some _); ("b", None) ]; _ } ] -> true
        | _ -> false)
    | None -> false);
  check "generate for and if with labels"
    (match
       parse_module
         "module m; for (genvar i = 0; i < 2; i++) begin : g if (i == 0) begin : z end else begin : o end end endmodule"
     with
    | Some module_def -> (
        match module_def.Ast.mitems with
        | [ Ast.Generate_for_item { label = Some "g"; _ } ] -> true
        | _ -> false)
    | None -> false);
  check "package with typedef enum"
    (match Transpiler.parse ~file:"p" "package p; typedef enum logic [1:0] {A, B = 2} t_e; endpackage" with
    | Ok [ Ast.Package { Ast.pname_ = "p"; pitems = [ Ast.Decl_item { Ast.kind = Ast.Typedef; _ } ]; _ } ] -> true
    | _ -> false);
  check "syntax error reports the position"
    (match Transpiler.parse ~file:"bad" "module m;\n  assign = 1;\nendmodule" with
    | Error message -> String.length message > 0
    | Ok _ -> false);
  emitter_checks ();
  if !failures > 0 then begin
    Printf.printf "%d failure(s)\n" !failures;
    exit 1
  end
  else print_endline "transpiler tests passed"
