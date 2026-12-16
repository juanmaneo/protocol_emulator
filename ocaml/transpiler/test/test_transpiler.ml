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
    var continuous_y: tri logic<(15 + 1)>;
    assign y = continuous_y;
    var continuous_z: tri logic<(7 + 1)>;
    assign z = continuous_z;
    type cast_16 = logic<16>;
    type cast_8 = logic<8>;
    assign continuous_y = (((a) as cast_16) + ((b) as cast_8));
    assign continuous_z = ((b) as cast_8);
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
    var continuous_y: tri logic<(7 + 1)>;
    assign y = continuous_y;
    var continuous_z: tri logic<(3 + 1)>;
    assign z = continuous_z;
    var t: tri logic<(7 + 1)>;
    type cast_8 = logic<8>;
    assign t = ((a) as cast_8);
    const K: i32 = 3;
    assign continuous_y = (t + K);
    const L: logic<(3 + 1)> = 4'd5;
    assign continuous_z = L;
}
|}

let typedef_const_source =
  {|module m_tc (input logic a, output logic y);
  typedef enum logic [1:0] {P, Q} t_e;
  localparam t_e C = Q;
  logic [1:0] r;
  assign r = {1'b0, a};
  assign y = (r == C);
endmodule
|}

let typedef_const_expected =
  {|module m_tc (
    a: input logic,
    y: output logic,
) {
    var continuous_y: tri logic;
    assign y = continuous_y;
    enum t_e: logic<(1 + 1)> {
        P,
        Q,
    }
    const C: t_e = t_e::Q;
    var r: tri logic<(1 + 1)>;
    assign r = {1'b0, a};
    assign continuous_y = (r == C);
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
    var continuous_y: tri logic<(3 + 1)>;
    assign y = continuous_y;
    let t: tri logic<(3 + 1)> = (a + 4'd1);
    assign continuous_y = t;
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
    var continuous_q: tri logic<(1 + 1)>;
    assign q = continuous_q;
    enum t_st: logic<(1 + 1)> {
        IDLE,
        RUN,
    }
    var st: t_st;
    always_ff (clk) {
        st = t_st::RUN;
    }
    assign continuous_q = st;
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
    enum t_mode: logic<(1 + 1)> {
        ALPHA,
        BETA = 2,
    }
    const NUM: i32 = 4;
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
    var continuous_clock: tri logic;
    assign clock_v = continuous_clock;
    let inst_v: tri logic = (step_v & reset_v);
    assign continuous_clock = inst_v;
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

let error_module_source =
  {|module m_error (input logic a, output logic y);
  $error("the check is at module level");
  assign y = a;
endmodule
|}

let error_module_expected =
  {|module m_error (
    a: input logic,
    y: output logic,
) {
    var continuous_y: tri logic;
    assign y = continuous_y;
    embed (inline) sv{{{
        $error("the check is at module level");
    }}}
    assign continuous_y = a;
}
|}

let reserved_source =
  {|module m_words2 (input logic as, input logic u32, output logic y);
  wire unsafe = as & u32;
  assign y = unsafe;
endmodule
|}

let reserved_expected =
  {|module m_words2 (
    as_v: input logic,
    u32_v: input logic,
    y: output logic,
) {
    var continuous_y: tri logic;
    assign y = continuous_y;
    let unsafe_v: tri logic = (as_v & u32_v);
    assign continuous_y = unsafe_v;
}
|}

let svkw_source =
  {|module m_svkw (input logic event, output logic y);
  wire cross = event;
  assign y = cross;
endmodule
|}

let svkw_expected =
  {|module m_svkw (
    event_v: input logic,
    y: output logic,
) {
    var continuous_y: tri logic;
    assign y = continuous_y;
    let cross_v: tri logic = event_v;
    assign continuous_y = cross_v;
}
|}

let shift_source =
  {|module m_shift (input logic signed [7:0] s, output logic signed [7:0] y);
  assign y = 8'(s) >>> 2;
endmodule
|}

let shift_expected =
  {|module m_shift (
    s: input signed logic<(7 + 1)>,
    y: output signed logic<(7 + 1)>,
) {
    var continuous_y: tri signed logic<(7 + 1)>;
    assign y = continuous_y;
    type cast_signed_8 = signed logic<8>;
    assign continuous_y = (((s) as cast_signed_8) >>> 2);
}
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
    var mem: logic<(7 + 1)>[16];
    const M: i32 = (N * 2);
}
|}

let sign_source =
  {|module m_sign (input logic signed [7:0] s, output logic lt);
  assign lt = 32'(s) < 32'sd0;
endmodule
|}

let sign_expected =
  {|module m_sign (
    s: input signed logic<(7 + 1)>,
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    type cast_signed_32 = signed logic<32>;
    assign continuous_lt = (((s) as cast_signed_32) <: 32'sd0);
}
|}

let unsigned_source =
  {|module m_ucmp (input logic [7:0] u, output logic lt);
  assign lt = 32'(u) < 32'd0;
endmodule
|}

let unsigned_expected =
  {|module m_ucmp (
    u: input logic<(7 + 1)>,
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    type cast_32 = logic<32>;
    assign continuous_lt = (((u) as cast_32) <: 32'd0);
}
|}

let mixed_source =
  {|module m_mix (input logic [7:0] a, input logic signed [7:0] s, output logic lt);
  assign lt = 32'(a + s) < 32'sd0;
endmodule
|}

let mixed_expected =
  {|module m_mix (
    a: input logic<(7 + 1)>,
    s: input signed logic<(7 + 1)>,
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    type cast_32 = logic<32>;
    assign continuous_lt = ((((a + s)) as cast_32) <: 32'sd0);
}
|}

let genvar_source =
  {|module m_gv (output logic [2:0] y);
  for (genvar i = 0; i < 3; i++) begin : g_i
    assign y[i] = 3'(i) < 3'd2;
  end
endmodule
|}

let genvar_expected =
  {|module m_gv (
    y: output logic<(2 + 1)>,
) {
    var continuous_y: tri logic<(2 + 1)>;
    assign y = continuous_y;
    type cast_signed_3 = signed logic<3>;
    for i in 0..3 :g_i {
        assign continuous_y[i] = (((i) as cast_signed_3) <: 3'd2);
    }
}
|}

let package_constant_source =
  {|package p_k;
  localparam int K = 4;
endpackage
|}

let package_constant_user =
  {|module m_pk (output logic lt);
  assign lt = 8'(p_k::K) < 8'd9;
endmodule
|}

let package_constant_expected =
  {|module m_pk (
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    type cast_signed_8 = signed logic<8>;
    assign continuous_lt = (((p_k::K) as cast_signed_8) <: 8'd9);
}
|}

let typedef_source =
  {|package p_t;
  typedef logic signed [7:0] t_s;
endpackage
|}

let typedef_user =
  {|module m_td (input p_t::t_s s, output logic lt);
  assign lt = 32'(s) < 32'sd0;
endmodule
|}

let typedef_expected =
  {|module m_td (
    s: input p_t::t_s,
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    type cast_signed_32 = signed logic<32>;
    assign continuous_lt = (((s) as cast_signed_32) <: 32'sd0);
}
|}

let bit_source =
  {|module m_bit (input logic signed [7:0] s, output logic lt);
  assign lt = 32'(s[3]) < 32'd0;
endmodule
|}

let bit_expected =
  {|module m_bit (
    s: input signed logic<(7 + 1)>,
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    type cast_32 = logic<32>;
    assign continuous_lt = (((s[3]) as cast_32) <: 32'd0);
}
|}

let array_source =
  {|module m_arr (output logic lt);
  logic signed [7:0] arr [4];
  assign lt = 32'(arr[1]) < 32'sd0;
endmodule
|}

let array_expected =
  {|module m_arr (
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    var arr: signed logic<(7 + 1)>[4];
    type cast_signed_32 = signed logic<32>;
    assign continuous_lt = (((arr[1]) as cast_signed_32) <: 32'sd0);
}
|}

let clog2_source =
  {|module m_clog (output logic lt);
  assign lt = 8'($clog2(4)) < 8'd1;
endmodule
|}

let clog2_expected =
  {|module m_clog (
    lt: output logic,
) {
    var continuous_lt: tri logic;
    assign lt = continuous_lt;
    type cast_signed_8 = signed logic<8>;
    assign continuous_lt = ((($clog2(4)) as cast_signed_8) <: 8'd1);
}
|}

let both_source =
  {|module m_both (input logic [7:0] u, input logic signed [7:0] s, output logic lt1, output logic lt2);
  assign lt1 = 8'(u) < 8'd1;
  assign lt2 = 8'(s) < 8'sd1;
endmodule
|}

let both_expected =
  {|module m_both (
    u: input logic<(7 + 1)>,
    s: input signed logic<(7 + 1)>,
    lt1: output logic,
    lt2: output logic,
) {
    var continuous_lt1: tri logic;
    assign lt1 = continuous_lt1;
    var continuous_lt2: tri logic;
    assign lt2 = continuous_lt2;
    type cast_8 = logic<8>;
    assign continuous_lt1 = (((u) as cast_8) <: 8'd1);
    type cast_signed_8 = signed logic<8>;
    assign continuous_lt2 = (((s) as cast_signed_8) <: 8'sd1);
}
|}

let package_enum_source =
  {|package c7_pkg;
  typedef enum logic [1:0] {ALPHA, BETA = 2} t_mode;
  localparam int NUM = 4;
endpackage
|}

let package_enum_user =
  {|module m_c7 (output logic [1:0] y, output logic [2:0] n);
  assign y = c7_pkg::BETA;
  assign n = c7_pkg::NUM;
endmodule
|}

let error_arg_source =
  {|module m_arg #(parameter int N = 4) (input logic a);
  $error("N is %0d", N);
endmodule
|}

let error_arg_expected =
  {|module m_arg #(
    param N: i32 = 4,
) (
    a: input logic,
) {
    embed (inline) sv{{{
        $error("N is %0d", N);
    }}}
}
|}

let emitter_checks () =
  check_equal "size cast: one alias per width, sorted, declared before use" casts_expected
    (unit_text_of casts_source);
  check "size casts of different widths with one alias name are rejected"
    (let message = error_of [ ("test", collide_source) ] in
     String.starts_with ~prefix:"module m_collide: cast aliases for " message
     && contains message "A_B" && contains message "(A + B)" && contains message " collide");
  check_equal "body order: items keep their order, each cast alias before its first use" order_expected
    (unit_text_of order_source);
  check_equal "a constant of a body typedef comes after the typedef" typedef_const_expected
    (unit_text_of typedef_const_source);
  check_equal "case becomes an if chain, with the default last" case_expected (unit_text_of case_source);
  check_equal "wire becomes let and assign stays assign" wire_expected (unit_text_of wire_source);
  check_equal "enum members are qualified with their enum" enum_expected (unit_text_of enum_source);
  check_equal "package with an enum and a constant" package_expected (unit_text_of package_source);
  check_equal "reserved words get a _v suffix" words_expected (unit_text_of words_source);
  let gen = unit_text_of gen_source in
  check "generate for keeps its label" (has_line gen "    for i in 0..N :g_bits {");
  check "generate if keeps the first authored label" (has_line gen "    if (N == 4) :g_four {");
  check "generate if keeps the else label" (has_line gen "    } else :g_other {");
  let labelled_chain = unit_text_of {|module labelled_chain #(parameter int N = 1)
      (input logic a, output logic y);
      if (N == 1) begin : g_one
        assign y = a;
      end else if (N == 2) begin : g_two
        assign y = ~a;
      end else begin : g_wrapper
        if (N == 3) begin : g_three
          assign y = a;
        end else begin : step
          assign y = ~a;
        end
      end
    endmodule|} in
  check "generate else-if keeps its authored label"
    (has_line labelled_chain "    } else if (N == 2) :g_two {");
  check "generate else retains a named wrapper around a nested conditional"
    (has_line labelled_chain "    } else :g_wrapper {"
    && has_line labelled_chain "        if (N == 3) :g_three {");
  check "reserved generate labels are renamed consistently"
    (has_line labelled_chain "        } else :step_v {");
  check "anonymous conditional generates still receive a stable label"
    (has_line_starting (unit_text_of {|module anonymous(input logic a, output logic y);
      if (1) assign y = a;
    endmodule|}) "    if 1 :gen_");
  let gen_error = unit_text_of gen_error_source in
  check "$error in a generate block is embedded as SystemVerilog"
    (has_line gen_error "        embed (inline) sv{{{"
    && has_line gen_error {|            $error("N too large");|}
    && has_line gen_error "        }}}");
  check_equal "$error outside a generate block is embedded at module level" error_module_expected
    (unit_text_of error_module_source);
  check_equal "more reserved words get a _v suffix" reserved_expected (unit_text_of reserved_source);
  check_equal "SystemVerilog keywords that Veryl also rejects get a _v suffix" svkw_expected
    (unit_text_of svkw_source);
  check_equal "Veryl keywords such as with and gen get a _v suffix"
    "module m_words3 (\n    gen_v: input logic,\n    with_v: input logic,\n    y: output logic,\n) {\n    var continuous_y: tri logic;\n    assign y = continuous_y;\n    let union_v: tri logic = (gen_v | with_v);\n    assign continuous_y = union_v;\n}\n"
    (unit_text_of
       {|module m_words3 (input logic gen, input logic with, output logic y);
  wire union = gen | with;
  assign y = union;
endmodule
|});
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
  check_equal "a signed operand gets a signed cast alias" sign_expected (unit_text_of sign_source);
  check_equal "an arithmetic shift of a signed size cast keeps the signed alias" shift_expected
    (unit_text_of shift_source);
  check_equal "an unsigned operand keeps the unsigned alias" unsigned_expected (unit_text_of unsigned_source);
  check_equal "a sum with an unsigned operand is unsigned" mixed_expected (unit_text_of mixed_source);
  check_equal "a genvar is signed, so a cast of it is signed" genvar_expected (unit_text_of genvar_source);
  check_equal "a signed constant of a package gives a signed alias" package_constant_expected
    (file_text (emit [ ("a", package_constant_source); ("b", package_constant_user) ]) "m_pk.veryl");
  check_equal "a typedef of a package that is signed gives a signed alias" typedef_expected
    (file_text (emit [ ("a", typedef_source); ("b", typedef_user) ]) "m_td.veryl");
  check_equal "a bit-select of a signed vector is unsigned" bit_expected (unit_text_of bit_source);
  check_equal "an element of a signed unpacked array is signed" array_expected (unit_text_of array_source);
  check_equal "wire arrays keep their unpacked dimensions, including initialized aliases"
    "module wire_arrays (\n    d: input logic<(3 + 1)>,\n    y: output logic<(3 + 1)>,\n) {\n    var continuous_y: tri logic<(3 + 1)>;\n    assign y = continuous_y;\n    var elements: tri logic<(3 + 1)>[2];\n    assign elements[0] = d;\n    assign elements[1] = ~d;\n    let copied: tri logic<(3 + 1)>[2] = elements;\n    assign continuous_y = copied[1];\n}\n"
    (unit_text_of {|module wire_arrays(input logic [3:0] d, output logic [3:0] y);
      wire [3:0] elements [2];
      assign elements[0] = d;
      assign elements[1] = ~d;
      wire [3:0] copied [2] = elements;
      assign y = copied[1];
    endmodule|});
  let prefix_array = unit_text_of {|module prefix_array #(parameter int N = 3)
      (input logic [3:0] d, input logic [1:0] index, output logic [3:0] y);
      wire [3:0] prefix [N:0];
      for (genvar i = 0; i <= N; i++) begin : g_row
        assign prefix[i] = d ^ 4'(i);
      end
      assign y = prefix[index];
    endmodule|} in
  let multidimensional = unit_text_of {|module multidimensional(input logic d, output logic y);
      wire rows [3:0][2];
      assign rows[0][1] = d;
      assign y = rows[0][1];
    endmodule|} in
  check "multidimensional arrays use a single Veryl dimension list"
    (has_line multidimensional "    var rows: tri logic[(3 + 1), 2];");
  check "descending zero-based ranges retain size and numeric element indices"
    (has_line prefix_array "    var prefix: tri logic<(3 + 1)>[(N + 1)];"
    && has_line prefix_array "        assign prefix[i] = (d ^ ((i) as cast_signed_4));"
    && has_line prefix_array "    assign continuous_y = prefix[index];");
  let ascending_array = unit_text_of {|module ascending_array #(parameter int N = 3)
      (input logic [1:0] index, output logic [3:0] y);
      logic [3:0] cells [0:N];
      assign y = cells[index];
    endmodule|} in
  check "ascending zero-based ranges retain numeric element indices"
    (has_line ascending_array "    var cells: logic<(3 + 1)>[(N + 1)];"
    && has_line ascending_array "    assign continuous_y = cells[index];");
  List.iter
    (fun declaration ->
      check_equal "nonzero-based unpacked ranges remain rejected"
        "module prefix_array: only zero-based unpacked ranges are supported"
        (error_of [("prefix_array", "module prefix_array(output logic y); "
          ^ declaration ^ " assign y = 1'b0; endmodule")]))
    [ "wire [3:0] prefix [1:3];";
      "wire [3:0] prefix [3:1];" ];
  List.iter
    (fun use ->
      check_equal "whole-array uses cannot silently reverse ranged array ordering"
        "module prefix_array: ranged array prefix must be fully indexed; whole-array ordering is not supported"
        (error_of [("prefix_array", "module prefix_array(output logic [3:0] y); "
          ^ "wire [3:0] prefix [3:0]; wire [3:0] copied [4]; " ^ use ^ " endmodule")]))
    [ "assign copied = prefix;"; "assign prefix = copied;";
      "assign y = $bits(prefix);"; "unknown_child u (.data(prefix));" ];
  check_equal "ranged initializers cannot silently reverse aggregate ordering"
    "module prefix_array: ranged array prefix cannot have an initializer; whole-array ordering is not supported"
    (error_of [("prefix_array", {|module prefix_array;
      wire [3:0] other [4]; wire [3:0] prefix [3:0] = other;
    endmodule|})]);
  check_equal "selecting only part of a multidimensional ranged array is rejected"
    "module prefix_array: ranged array prefix must be fully indexed; whole-array ordering is not supported"
    (error_of [("prefix_array", {|module prefix_array;
      wire [3:0] prefix [3:0][2]; wire [3:0] copied [2];
      assign copied = prefix[0];
    endmodule|})]);
  let drivers = unit_text_of {|module drivers(input logic a, output logic [1:0] y);
      logic [1:0] p;
      logic [1:0] mixed;
      bit [1:0] two_state;
      assign p[0] = a;
      assign p[1] = p[0];
      assign mixed[0] = a;
      always_comb mixed[1] = a;
      assign two_state[0] = a;
      assign two_state[1] = a;
      assign y = p ^ mixed ^ two_state;
    endmodule|} in
  check "partial continuous assignments retain native net semantics"
    (has_line drivers "    var p: tri logic<(1 + 1)>;");
  check "procedural destinations are not converted to nets"
    (has_line drivers "    var mixed: logic<(1 + 1)>;");
  check "two-state bit declarations are not widened to four-state nets"
    (has_line drivers "    var two_state: bit<(1 + 1)>;");
  let constant_controls_source = {|module constant_controls #(parameter int W = 8,
      parameter int REGISTERED = 0) (input logic clk, input logic [W-1:0] d,
      output logic ready, output logic [W-1:0] q);
      logic signed [W-1:0] signed_q;
      if (REGISTERED) begin : g_register
        always_ff @(posedge clk) begin ready <= d[0]; q <= d; signed_q <= d; end
      end else begin : g_constant
        assign ready = 1'b0;
        assign q = '0;
        assign signed_q = -2;
      end
    endmodule|} in
  let constant_controls = unit_text_of constant_controls_source in
  check "mixed generate drivers retain variable declarations"
    (has_line constant_controls "    q: output logic<W>,"
    && has_line constant_controls "    var signed_q: signed logic<W>;");
  check "constant scalar drivers use a branch-local continuous source"
    (contains constant_controls ": tri logic = 1'b0;"
    && has_line_starting constant_controls "        assign ready = continuous_assign_");
  check "constant fill drivers retain the parameterized target width"
    (contains constant_controls ": tri logic<W> = '0;"
    && has_line_starting constant_controls "        assign q = continuous_assign_");
  check "constant signed drivers retain their target signedness"
    (contains constant_controls ": tri signed logic<W> = -2;"
    && has_line_starting constant_controls "        assign signed_q = continuous_assign_");
  check_equal "assignment-local net names are deterministic" constant_controls
    (unit_text_of constant_controls_source);
  let constant_cdc = unit_text_of {|module constant_cdc #(parameter int REGISTERED = 0)
      (input logic a_clk, b_clk, d, continuous_assign_0, output logic [7:0] q);
      localparam int W = 8;
      logic [W-1:0] source_q;
      always_ff @(posedge a_clk) source_q <= W'(d);
      if (REGISTERED) begin : g_register
        always_ff @(posedge b_clk) begin
          (* veryl_cdc = "a_clk -> b_clk : source_q" *) q <= source_q;
        end
      end else begin : g_constant
        assign q = W'(continuous_assign_0);
      end
    endmodule|} in
  check "assignment-local bridges survive CDC discovery and avoid authored names"
    (has_line constant_cdc "        let continuous_assign_0_: 'sv_domain_b_clk tri logic<(7 + 1)> = ((continuous_assign_0) as cast_W);"
    && has_line constant_cdc "        assign q = continuous_assign_0_;"
    && has_line constant_cdc "    const W: i32 = 8;"
    && has_line constant_cdc "    type cast_W = logic<W>;");
  check "instance connections keep variable semantics for Veryl input-var ports"
    (has_line (unit_text_of {|module connected(input logic a, output logic y);
      wire [1:0] link;
      assign link[0] = a; assign link[1] = ~a;
      unknown_child u (.data(link[0]), .result(y));
    endmodule|}) "    var link: logic<(1 + 1)>;");
  check "partial output drivers do not produce invalid variable tri ports"
    (has_line (unit_text_of {|module partial_port(input logic a, output logic [1:0] y);
      assign y[0] = a; assign y[1] = ~a;
    endmodule|}) "    y: output logic<(1 + 1)>,");
  let bridged = unit_text_of {|module bridged(input logic [3:0] d, output logic [3:0] y,
      output logic [3:0] y_);
      wire continuous_y = d[0];
      assign y[1:0] = d[1:0];
      assign y[3:2] = {continuous_y, 1'bz};
      assign y_ = ~d;
    endmodule|} in
  check "continuous bridge names avoid authored declarations"
    (has_line bridged "    var continuous_y_: tri logic<(3 + 1)>;");
  check "continuous bridge names avoid previously allocated bridges"
    (has_line bridged "    var continuous_y__: tri logic<(3 + 1)>;"
    && has_line bridged "    assign y_ = continuous_y__;"
    && has_line bridged "    assign continuous_y__ = ~d;");
  check "partial output drivers share one whole-variable bridge"
    (has_line bridged "    assign y = continuous_y_;"
    && has_line bridged "    assign continuous_y_[1:0] = d[1:0];"
    && has_line bridged "    assign continuous_y_[3:2] = {continuous_y, 1'bz};");
  check_equal "$clog2 is signed" clog2_expected (unit_text_of clog2_source);
  check_equal "signed and unsigned aliases of one width are both declared, each before its first use" both_expected
    (unit_text_of both_source);
  let c7 = emit [ ("a", package_enum_source); ("b", package_enum_user) ] in
  check "an enum member of a package is qualified with its enum"
    (has_line (file_text c7 "m_c7.veryl") "    assign continuous_y = c7_pkg::t_mode::BETA;"
    && has_line (file_text c7 "m_c7.veryl") "    assign continuous_n = c7_pkg::NUM;");
  check_equal "a $error argument that is a name is embedded as written" error_arg_expected
    (unit_text_of error_arg_source);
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
      ( "a nonzero-based unpacked range is an error",
        {|module e5_m;
  logic a [1:3];
endmodule
|},
        "module e5_m: only zero-based unpacked ranges are supported" );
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
      ( "a variable with an initializer is an error",
        {|module e12_m (input logic a, output logic y);
  logic r = 1'b0;
  assign y = a & r;
endmodule
|},
        "module e12_m: variable r has an initializer, and Veryl 0.23 has no variable initializers" );
      ( "a variable in a block with an initializer is an error",
        {|module e13_m (input logic a, output logic y);
  always_comb begin
    logic t = 1'b1;
    y = a & t;
  end
endmodule
|},
        "module e13_m: variable t has an initializer, and Veryl 0.23 has no variable initializers" );
      ( "an ascending packed range is an error",
        {|module e14_m (input logic [0:7] x, output logic y);
  assign y = x[0];
endmodule
|},
        "module e14_m: an ascending packed range [0:7] is not supported; declare it descending" );
      ( "an ascending packed range with a parameter is an error",
        {|module e15_m #(parameter int N = 4) (input logic [0:N-1] x, output logic y);
  assign y = x[0];
endmodule
|},
        "module e15_m: an ascending packed range [0:(N - 1)] is not supported; declare it descending" );
      ( "a $error text containing }}} is an error",
        {|module e16_m;
  $error("a }}} b");
endmodule
|},
        "module e16_m: the text of $error contains }}}, which ends an embed" );
      ( "a $error argument that is an expression is an error",
        {|module e17_m #(parameter int N = 4);
  $error("N is %0d", N + 1);
endmodule
|},
        "module e17_m: a $error argument must be a string, a number or a name" );
      ( "an unknown name in a size cast is an error",
        {|module e18_m (output logic lt);
  assign lt = 8'(z) < 8'd1;
endmodule
|},
        "module e18_m: cannot tell whether z is signed" );
      ( "a name of a package outside the sources is an error",
        {|module e19_m (output logic [1:0] y);
  assign y = ext_pkg::K;
endmodule
|},
        "module e19_m: package ext_pkg is not in the sources, so its names cannot be resolved" );
      ( "a name that a package in the sources does not declare is an error",
        {|package e23_p;
  localparam int NUM = 4;
endpackage

module e23_m (output logic [1:0] y);
  assign y = e23_p::BOGUS;
endmodule
|},
        "module e23_m: package e23_p does not declare BOGUS" );
      ( "a black-box port named like a Veryl keyword is an error",
        {|module e24_m (input logic rst, output logic y);
  sky130_fd_sc_hd__dfrtp_1 u (.CLK(rst), .reset(rst), .Q(y));
endmodule
|},
        "module e24_m: instance u of black box sky130_fd_sc_hd__dfrtp_1 has a port or parameter reset, which Veryl 0.23 cannot name" );
      ( "a size cast in a parameter default is an error",
        {|module e25_m #(parameter int W = 8'(4)) (input logic a);
endmodule
|},
        "module e25_m: a size cast in a parameter or port is not supported; move it into the body" );
      ( "a $error argument that is an enum member is an error",
        {|module e22_m;
  typedef enum logic [1:0] {A, B} t_e;
  $error("%0d", B);
endmodule
|},
        "module e22_m: a $error argument cannot be an enum member: B" );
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
  check_equal "a module defined twice is an error" "d1 is defined more than once"
    (error_of [ ("a", "module d1; endmodule\n"); ("b", "module d1; endmodule\n") ]);
  check_equal "a package defined twice is an error" "p_dup is defined more than once"
    (error_of [ ("a", "package p_dup; endpackage\n"); ("b", "package p_dup; endpackage\n") ]);
  check_equal "a module and a package with one name is an error" "m_dup is defined more than once"
    (error_of [ ("a", "module m_dup; endmodule\n"); ("b", "package m_dup; endpackage\n") ])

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
