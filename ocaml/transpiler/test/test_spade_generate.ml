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

let emit label source =
  match Transpiler.to_spade [ (label, source) ] with
  | Ok [ (_, text) ] -> text
  | Ok _ -> failwith (label ^ ": expected one generated file")
  | Error message -> failwith (label ^ ": translation should succeed: " ^ message)

let expect label text fragment =
  if not (contains text fragment) then
    failwith (label ^ ": output should contain " ^ fragment ^ "\n" ^ text)

let reject label source fragment =
  match Transpiler.to_spade [ (label, source) ] with
  | Error message when contains message fragment -> ()
  | Error message -> failwith (label ^ ": unexpected diagnostic: " ^ message)
  | Ok _ -> failwith (label ^ ": unsupported semantics should be rejected")

let () =
  let chosen = emit "chosen" {|module chosen #(parameter bit ENABLE = 1'b1)
    (input logic a, output logic y);
    if (ENABLE) begin : yes
      wire temporary = ~a;
      assign y = temporary;
    end else begin : no
      always_comb y = a;
      assign y = a;
    end
  endmodule|} in
  expect "true branch" chosen "(!a)";
  let alternative = emit "alternative" {|module alternative #(parameter bit ENABLE = 1'b0)
    (input logic a, output logic y);
    if (ENABLE) begin : no
      always_comb y = a;
    end else begin : yes
      wire temporary = ~a;
      assign y = temporary;
    end
  endmodule|} in
  expect "false branch" alternative "(!a)";
  let scopes = emit "scopes" {|module scopes (input logic a, input logic b,
    output logic y, output logic z, output logic outer);
    wire temporary = a;
    if (1) begin : first
      wire temporary = ~a;
      assign y = temporary;
    end
    if (1) begin : second
      wire temporary = ~b;
      assign z = temporary;
    end
    assign outer = temporary;
  endmodule|} in
  expect "first local name" scopes "(!a)";
  expect "second local name" scopes "(!b)";
  expect "outer name is not shadowed" scopes "let outer: bool = a;";
  let constants = emit "constants" {|package gen_pkg;
    localparam int BASE = 4;
  endpackage
  module constants #(parameter int N = gen_pkg::BASE)
    (input logic [3:0] a, output logic [3:0] y);
    localparam int P = N;
    if (N == 4 && !(N < 4)) begin : selected
      localparam int N = 2;
      wire [P-1:0] temporary = ~a;
      if (N == 2) begin : nested
        assign y = temporary;
      end else begin : not_selected
        always_comb y = a;
      end
    end
  endmodule|} in
  expect "parent constant keeps its lexical scope" constants ": uint<4> = (~a);";
  let shadowed_signal = emit "shadowed_signal" {|module shadowed_signal
    (input logic a, input logic OPTION, output logic y);
    if (1) begin : selected
      localparam bit OPTION = 1'b1;
      if (OPTION) assign y = a;
      else always_comb y = a;
    end
  endmodule|} in
  expect "local constant shadows outer signal" shadowed_signal "let y: bool = a;";
  let clocks = emit "clocks" {|module clocks #(parameter bit ENABLE = 1'b1)
    (input logic clk, input logic other, input logic data, output logic q);
    if (ENABLE) begin : chosen
      always_ff @(posedge clk) q <= data;
    end else begin : ignored
      always_ff @(posedge other) q <= data;
    end
  endmodule|} in
  expect "selected clock" clocks "clk: clock";
  expect "inactive clock is ordinary data" clocks "other: bool";
  let generated_registers = emit "generated_registers" {|module generated_registers
    (input logic clk, input logic data, output logic q);
    logic cells [2];
    if (1) begin : selected
      localparam int COUNT = 2;
      for (genvar index = 0; index < COUNT; index++) begin : word
        always_ff @(posedge clk) cells[index] <= data;
      end
    end
    assign q = cells[0];
  endmodule|} in
  expect "clocked generate in a selected branch" generated_registers "reg(clk) cells: [bool; 2]";
  let empty = emit "empty" {|module empty (input logic a, output logic y);
    if (0) begin : ignored
      if (unknown_name) always_comb y = a;
    end
    assign y = a;
  endmodule|} in
  expect "inactive nested condition is not evaluated" empty "let y: bool = a;";
  List.iter
    (fun condition ->
      let source = Printf.sprintf
        "module numeric(input logic a, output logic y); if (%s) assign y=a; else always_comb y=~a; endmodule"
        condition in
      ignore (emit ("constant condition " ^ condition) source))
    [ "7"; "!0"; "+1"; "2+3==5"; "6-2==4"; "3*4==12"; "9/2==4";
      "9%2==1"; "(6&3)==2"; "(6|3)==7"; "(6^3)==5"; "2!=3";
      "2<=2"; "3>2"; "3>=3"; "0||1"; "1&&2"; "$clog2(8)==3";
      "(1 ? 3 : 2)==3"; "2'(4'd5)==2'd1" ];
  let bits = emit "bits" {|module bits(input logic a, input logic b,
    output logic [1:0] x, output logic [1:0] y);
    if (1) begin : first
      wire [1:0] local_bits;
      assign local_bits[0] = a;
      assign local_bits[1] = b;
      assign x = local_bits;
    end
    if (1) begin : second
      wire [1:0] local_bits;
      assign local_bits[0] = b;
      assign local_bits[1] = a;
      assign y = local_bits;
    end
  endmodule|} in
  expect "first scoped vector drivers" bits "let __gen1_local_bits: uint<2>";
  expect "second scoped vector drivers" bits "let __gen2_local_bits: uint<2>";
  let child_sources = [ ("child", {|module child #(parameter bit SEQUENTIAL=1'b0)
    (input logic clk, input logic a, output logic y);
    if (SEQUENTIAL) always_ff @(posedge clk) y<=a;
    else assign y=a;
  endmodule|}); ("parent", {|module parent(input logic clk, input logic a, output logic y);
    child u_child(.clk(clk), .a(a), .y(y));
  endmodule|}) ] in
  (match Transpiler.to_spade child_sources with
  | Ok [ _; _ ] -> ()
  | Ok _ -> failwith "inactive child clock: expected two output files"
  | Error message -> failwith ("inactive child clock should not reject child instance: " ^ message));
  let explicit = emit "explicit" {|module explicit(input logic a, output logic y);
    wire __gen1_temp = a;
    begin : named
      wire temp = ~__gen1_temp;
      assign y = temp;
    end
  endmodule|} in
  expect "hygienic generated name collision" explicit "let __gen1_temp_1: bool = (!a);";
  let division = emit "division" {|module division(input logic [3:0] a, output logic [3:0] y);
    localparam int COUNT = 16 / 3;
    wire [COUNT-2:0] temp = a;
    if ((COUNT % 2) == 1) assign y = temp;
  endmodule|} in
  expect "division in dimensions" division "let y: uint<4> = a;";
  List.iter (fun (label, source, diagnostic) -> reject label source diagnostic)
    [ ("runtime condition",
       "module runtime_condition(input logic enable, input logic a, output logic y); if (enable) assign y=a; else assign y=~a; endmodule",
       "enable is not a constant");
      ("unknown condition",
       "module unknown_condition(input logic a, output logic y); if (1'bx) assign y=a; else assign y=~a; endmodule",
       "x, z and ? are not supported");
      ("unsupported constant operator",
       "module unsupported_condition(input logic a, output logic y); if (1 << 2) assign y=a; else assign y=~a; endmodule",
       "constant operator << is not supported");
      ("constant arithmetic overflow",
       "module overflow_condition(input logic a, output logic y); if (2147483647 + 1) assign y=a; else assign y=~a; endmodule",
       "constant arithmetic overflow");
      ("runtime signal shadows outer constant",
       "module shadow_runtime #(parameter bit ENABLE=1'b1)(input logic a, output logic y); if (1) begin : s wire ENABLE=a; if (ENABLE) assign y=a; else assign y=~a; end endmodule",
       "ENABLE is not a constant");
      ("branch local does not leak",
       "module leak(input logic a, output logic y); if (1) begin : s wire hidden=a; end assign y=hidden; endmodule",
       "hidden is not declared");
      ("selected duplicate declaration",
       "module duplicate(input logic a, output logic y); if (1) begin : s wire temp=a; wire temp=~a; assign y=temp; end endmodule",
       "temp is declared twice");
      ("selected unsupported block",
       "module unsupported_body(input logic a, output logic y); if (1) begin : s always_comb y=a; end else assign y=~a; endmodule",
       "always_comb blocks are not supported");
      ("selected multiple drivers",
       "module duplicate_driver(input logic a, output logic y); if (1) begin : s assign y=a; assign y=~a; end endmodule",
       "y has two drivers");
      ("cyclic branch constant",
       "module cycle(input logic a, output logic y); if (1) begin : s localparam int X=X; if (X) assign y=a; end endmodule",
       "a constant depends on itself");
      ("sibling local does not leak",
       "module sibling_leak(input logic a, output logic y); if (1) begin : first wire hidden=a; end if (1) begin : second assign y=hidden; end endmodule",
       "hidden is not declared");
      ("selected sibling bit double driver",
       "module duplicate_bit(input logic a, output logic [1:0] y); if (1) assign y[0]=a; if (1) assign y[0]=a; assign y[1]=a; endmodule",
       "bit 0 of y has two drivers");
      ("selected sibling whole and bit driver",
       "module mixed_bit(input logic a, output logic [1:0] y); if (1) assign y[0]=a; if (1) assign y=2'b01; endmodule",
       "y is driven bit by bit and as a whole");
      ("sibling processes cannot drive shared scalar",
       "module shared_driver(input logic clk, input logic a, output logic y); if (1) begin : first always_ff @(posedge clk) y<=a; end if (1) begin : second always_ff @(posedge clk) y<=a; end endmodule",
       "y has overlapping always_ff drivers");
      ("local clock shadows input",
       "module local_clock(input logic clk, input logic a, output logic y); if (1) begin : scope wire clk=a; always_ff @(posedge clk) y<=a; end endmodule",
       "clock clk must be a one-bit input port");
      ("multiple selected clocks",
       "module many_clocks(input logic clk, input logic other, input logic a, output logic y, output logic z); if (1) always_ff @(posedge clk) y<=a; if (1) always_ff @(posedge other) z<=a; endmodule",
       "multiple clocks are not supported");
      ("selected clock cannot be data",
       "module clock_data(input logic clk, output logic y); if (1) always_ff @(posedge clk) y<=clk; endmodule",
       "clock clk cannot be used as data");
      ("sized arithmetic wrapping",
       "module wrapping(input logic a, output logic y); if (4'd15+4'd1) assign y=a; endmodule",
       "constant arithmetic overflow");
      ("context-dependent bitwise complement",
       "module complement(input logic a, output logic y); if ((~4'd0)==8'd255) assign y=a; endmodule",
       "constant operator ~ is not supported");
      ("signed size cast",
       "module signed_cast(input logic a, output logic y); if (4'(15)<0) assign y=a; endmodule",
       "signed size casts are not supported");
      ("negative condition",
       "module negative(input logic a, output logic y); if (-1) assign y=a; endmodule",
       "constant operator - is not supported");
      ("zero divisor",
       "module zero_divisor(input logic a, output logic y); if (4/0) assign y=a; endmodule",
       "division by zero");
      ("negative division result",
       "module negative_division(input logic a, output logic y); localparam int N=(1-2)/2; if (N) assign y=a; endmodule",
       "constant arithmetic overflow");
      ("division by zero in dimension",
       "module dimension_zero(input logic a, output logic y); wire [4/0:0] temp; assign y=a; endmodule",
       "division by zero");
      ("negative ordinary divisor",
       "module dimension_negative(input logic a, output logic y); wire [(1-2)/2:0] temp; assign y=a; endmodule",
       "negative operands of constant /");
      ("unsupported ternary sizing",
       "module ternary_size(input logic a, output logic y); if (1 ? 1'b1 : 2'b00) assign y=a; endmodule",
       "constant conditional branches with different sizes");
      ("general loop stays rejected",
       "module general_loop(input logic a, output logic [1:0] y); if (1) for (genvar i=0;i<2;i++) assign y[i]=a; endmodule",
       "generate loop bodies must contain only always_ff processes") ];
  print_endline "spade conditional-generate tests passed"
