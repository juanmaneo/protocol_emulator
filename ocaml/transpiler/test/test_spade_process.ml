(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let contains text fragment =
  let length = String.length fragment in
  let rec search offset =
    offset + length <= String.length text
    && (String.sub text offset length = fragment || search (offset + 1))
  in search 0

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
  let ordered = emit "ordered" {|module ordered(input logic a, input logic b,
    input logic choose, output logic y, output logic z);
    logic temporary;
    always_comb begin
      temporary = a;
      y = temporary;
      temporary = b;
      if (choose) z = temporary; else z = y;
    end
  endmodule|} in
  expect "early read captures first assignment" ordered "let y: bool = a;";

  expect "branch source order" ordered "if choose { b } else { a }";
  let cases = emit "cases" {|module cases(input logic [1:0] sel,
    input logic [3:0] a, output logic [3:0] y);
    always_comb begin
      y = '1;
      case(sel)
        2'd0, 2'd1: y = a;
        2'd2: y = '0;
      endcase
    end
  endmodule|} in
  expect "comma labels" cases "(sel == 0u2)";
  expect "fallback uses incoming assignment" cases "15u4";
  let wide = emit "wide" {|module wide(input logic [127:0] a,
    input logic bit_value, output logic [127:0] filled,
    output logic [255:0] joined, output logic [127:0] repeated,
    output logic all_set, output logic equal_zero, output logic [3:0] selected);
    assign filled = bit_value ? '1 : '0;
    assign joined = {a,a};
    assign repeated = {128{bit_value}};
    assign all_set = &a;
    assign equal_zero = a == '0;
    wire [1:0][3:0][3:0] rank_three = a[31:0];
    assign selected = rank_three[1][2];
  endmodule|} in
  expect "wide port" wide "a: uint<128>";
  expect "wide all ones is not a host integer" wide "(~0u128)";
  expect "wide concat" wide "concat(a, a)";
  expect "three packed dimensions" wide "let selected: uint<4>";
  ignore (emit "limit" {|module limit(input logic [4095:0] a,
    output logic [4095:0] y); assign y=a; endmodule|});
  let cast = emit "casts" {|module casts(input logic [3:0] a,
    output logic [4:0] up, output logic [1:0] down, output logic single);
    assign up=5'(a); assign down=2'(a); assign single=1'(a);
  endmodule|} in
  expect "zero extension" cast "concat(0u1, a)";
  expect "narrow cast" cast "trunc::<_, uint<2>>";
  let hierarchy = emit "hierarchy" {|module leaf #(parameter int N=4)
    (input logic clk, input logic [N-1:0] a, output logic [N-1:0] q);
    always_ff @(posedge clk) q<=a;
  endmodule
  module hierarchy(input logic clk, input logic [3:0] a,
    output logic [1:0][3:0] q, output logic [7:0] wide_q);
    localparam int W=8;
    for(genvar k=0;k<2;k++) begin : words
      leaf #(.N(4)) u(.clk(clk),.a(a),.q(q[k]));
    end
    leaf #(.N(W)) v(.clk(clk),.a({a,a}),.q(wide_q));
  endmodule|} in
  expect "clock propagation" hierarchy "clk: clock";
  expect "first specialization" hierarchy "entity leaf__p0";
  expect "second specialization" hierarchy "entity leaf__p1";
  if contains hierarchy "entity leaf__p2" then failwith "identical overrides must share a specialization";
  let cells = emit "cells" {|module cells(input logic i, input logic [3:0] a,
    output logic [3:0] q, output logic [7:0] whole);
    logic [1:0][3:0] words;
    assign words[0]=a; assign words[1]=~words[0];
    assign q=words[i]; assign whole=words;
  endmodule|} in
  expect "combinational storage array" cells "let words: [uint<4>; 2]";
  List.iter (fun (label, body, diagnostic) ->
    reject label ("module bad(input logic clk, input logic a, input logic b, input logic [1:0] sel, output logic y); " ^ body ^ " endmodule") diagnostic)
    [ ("latch", "always_comb if(a) y=b;", "does not assign y on every path");
      ("read before write", "always_comb y=y & a;", "reads y before definite assignment");
      ("join loses assignment", "logic t; always_comb begin if(a) t=b; y=t; end", "reads t before definite assignment");
      ("nonblocking process", "always_comb y<=a;", "nonblocking assignments");
      ("partial scalar target", "always_comb y[0]=a;", "no remaining dimension");
      ("process array", "logic t[2]; always_comb t[0]=a; assign y=a;", "whole scalar values");
      ("local process declaration", "always_comb begin logic t; t=a; y=t; end", "local declarations");
      ("runtime procedural loop", "always_comb for(int k=0;k<sel;k++) y=a;", "sel is not a constant");
      ("task", "always_comb $display(\"bad\"); assign y=a;", "system tasks");
      ("wire process", "wire t; always_comb t=a; assign y=t;", "cannot drive wire");
      ("multiple process drivers", "always_comb y=a; always_comb y=b;", "two drivers");
      ("mixed drivers", "always_comb y=a; assign y=b;", "two drivers");
      ("process cycle", "logic t; always_comb y=t; assign t=y;", "combinational loop");
      ("case missing default", "always_comb case(sel) 2'd0:y=a; endcase", "does not assign");
      ("case duplicate labels", "always_comb case(sel) 2'd0:y=a; 2'b00:y=b; default:y=a; endcase", "label 0 is repeated");
      ("case duplicate defaults", "always_comb case(sel) default:y=a; default:y=b; endcase", "multiple defaults");
      ("case label width", "always_comb case(sel) 1'b0:y=a; default:y=b; endcase", "case label needs a 2-bit value");
      ("case runtime label", "always_comb case(sel) a:y=a; default:y=b; endcase", "a is not a constant");
      ("case unknown label", "always_comb case(sel) 2'bxx:y=a; default:y=b; endcase", "x, z and ? are not supported");
      ("condition width", "always_comb if(sel) y=a; else y=b;", "condition needs a 1-bit value");
      ("process width", "always_comb y=sel;", "y needs a 1-bit value");
      ("continuous sequential packed owners", "logic [1:0][0:0] t; assign t[0]=a; assign t[1]=b; always_ff @(posedge clk) t[0]<=a; assign y=t[0];", "as a whole") ];
  let leaf = "module leaf #(parameter int N=4)(input logic [N-1:0] a,output logic [N-1:0] q); assign q=a; endmodule " in
  List.iter (fun (label, instance, diagnostic) ->
    reject label (leaf ^ "module bad(input logic [3:0] a,output logic [3:0] q); " ^ instance ^ " endmodule") diagnostic)
    [ ("unknown override", "leaf #(.M(4)) u(.a(a),.q(q));", "no parameter M");
      ("duplicate override", "leaf #(.N(4),.N(4)) u(.a(a),.q(q));", "overridden twice");
      ("runtime override", "leaf #(.N(a)) u(.a(a),.q(q));", "a is not a constant");
      ("negative override", "leaf #(.N(0-1)) u(.a(a),.q(q));", "constant arithmetic overflow");
      ("duplicate connection", "leaf u(.a(a),.a(a),.q(q));", "connected twice");
      ("specialized width", "leaf #(.N(8)) u(.a(a),.q(q));", "needs a 8-bit value") ];
  reject "signed parent parameter" (leaf ^ {|module bad #(parameter logic signed [3:0] N=4'd15)
    (input logic [3:0] a,output logic [3:0] q);
    leaf #(.N(N)) u(.a(a),.q(q)); endmodule|}) "signed types are not supported";
  reject "negative captured constant" (leaf ^ {|module bad(input logic [3:0] a,output logic [3:0] q);
    localparam int N=0-1; leaf #(.N(N)) u(.a(a),.q(q)); endmodule|}) "constant arithmetic overflow";
  reject "oversize captured integer" (leaf ^ {|module bad(input logic [3:0] a,output logic [3:0] q);
    localparam int N=2147483648; leaf #(.N(N)) u(.a(a),.q(q)); endmodule|}) "constant arithmetic overflow";
  reject "recursive hierarchy" {|module bad(input logic a,output logic y);
    bad u(.a(a),.y(y)); endmodule|} "recursive module hierarchy";
  reject "clock expression" {|module leaf(input logic clk,input logic a,output logic y);
    always_ff @(posedge clk) y<=a; endmodule
    module bad(input logic clk,input logic a,output logic y);
    leaf u(.clk(~clk),.a(a),.y(y)); endmodule|} "must connect to a plain input";
  reject "clock as data" {|module leaf(input logic clk,input logic a,output logic y);
    always_ff @(posedge clk) y<=a; endmodule
    module bad(input logic clk,output logic y);
    leaf u(.clk(clk),.a(clk),.y(y)); endmodule|} "cannot be used as data";
  List.iter (fun (label, source, diagnostic) -> reject label source diagnostic)
    [ ("wide concat limit", "module bad(input logic [4095:0] a,output logic y); wire [4095:0] t={a,a}; assign y=t[0]; endmodule", "concatenation of 8192 bits");
      ("wide replication limit", "module bad(input logic a,output logic [4095:0] y); assign y={4097{a}}; endmodule", "4096");
      ("runtime cast limit", "module bad(input logic a,output logic y); assign y=4097'(a); endmodule", "runtime cast width");
      ("wide sized literal remains bounded", "module bad(output logic [127:0] y); assign y=128'd1; endmodule", "60") ];
  let bit_leaf = {|module leaf #(parameter bit P=1'b0)(output logic q);
    assign q=P; endmodule |} in
  reject "specialization preserves signed-int dependencies" (bit_leaf ^
    {|module top(output logic q); localparam int N=32'h80000000;
      leaf #(.P(N>0)) u(.q(q)); endmodule|})
    "constant N does not fit in a nonnegative signed int";
  List.iter (fun (label, body) ->
    reject label (bit_leaf ^ "module top(output logic q); " ^ body ^ " endmodule")
      "constant N does not fit in a nonnegative signed int")
    [ ("explicit scope specialization checks dependencies",
       "begin : scope localparam int N=32'h80000000; leaf #(.P(N>0)) u(.q(q)); end");
      ("conditional scope specialization checks dependencies",
       "if(1) begin : scope localparam int N=32'h80000000; leaf #(.P(N>0)) u(.q(q)); end");
      ("loop scope specialization checks dependencies",
       "for(genvar k=0;k<1;k++) begin : scope localparam int N=32'h80000000; leaf #(.P(N>k)) u(.q(q)); end");
      ("specialization checks transitive aliases",
       "localparam int N=32'h80000000; localparam bit P=N>0; leaf #(.P(P)) u(.q(q));");
      ("constant folding preserves signed-int dependencies",
       "localparam int N=32'h80000000; assign q=N>0;");
      ("constant folding checks transitive aliases",
       "localparam int N=32'h80000000; localparam bit P=N>0; assign q=P==1'b1;");
      ("constant casts check integer dependencies",
       "localparam int N=32'h80000000; assign q=1'(N>0);") ];
  reject "specialization checks package dependencies"
    ({|package constants; localparam int N=32'h80000000; endpackage |} ^ bit_leaf ^
     {|module top(output logic q); leaf #(.P(constants::N>0)) u(.q(q)); endmodule|})
    "constant N does not fit in a nonnegative signed int";
  reject "specialization checks parent parameter defaults" (bit_leaf ^
    {|module top #(parameter int N=32'h80000000)(output logic q);
      leaf #(.P(N>0)) u(.q(q)); endmodule|})
    "constant N does not fit in a nonnegative signed int";
  let shadowed = emit "specialization lexical capture" (bit_leaf ^
    {|module top(output logic [1:0] q);
      localparam int N=1;
      localparam bit P=N>0;
      begin : scope
        localparam int N=0;
        leaf #(.P(P)) first(.q(q[0]));
        leaf #(.P(N>0)) second(.q(q[1]));
      end
    endmodule|}) in
  expect "captured parent constant remains true" shadowed "let q: bool = true;";
  expect "local shadow remains false" shadowed "let q: bool = false;";
  List.iter (fun (label, expression) ->
    reject label ("module cast_signed(input logic choose,output logic [3:0] y); assign y="
      ^ expression ^ "; endmodule") "widening a signed expression is not supported")
    [ ("runtime widening rejects signed conditional casts", "4'(choose?2'(3):2'(0))");
      ("constant widening rejects signed nested casts", "4'(2'(3))");
      ("runtime widening rejects signed unary expressions", "4'(~(choose?2'(0):2'(3)))");
      ("runtime widening rejects signed bitwise expressions", "4'((choose?2'(3):2'(0)) | 2'(0))");
      ("runtime widening rejects signed same-width casts", "4'(2'(choose?2'(3):2'(0)))") ];
  reject "constant narrowing cannot hide an inner signed widening"
    {|module cast_signed(output logic [2:0] y); assign y=3'(4'(2'(3))); endmodule|}
    "widening a signed expression is not supported";
  reject "constant casts cannot hide signed arithmetic"
    {|module cast_signed(output logic [1:0] y); assign y=2'(2'(3)/2'(2)); endmodule|}
    "signed size casts are not supported";
  ignore (emit "unsigned intermediate widening" {|module unsigned_casts(input logic choose,
    input logic [1:0] a, output logic [3:0] mixed, output logic [3:0] joined,
    output logic [3:0] reduced, output logic [3:0] bits, output logic [3:0] constant_value);
    assign mixed=4'(choose?2'(3):2'b00);
    assign joined=4'({choose,choose});
    assign reduced=4'(&(choose?2'(3):2'(0)));
    assign bits=4'((choose?2'(3):2'(0)) & a);
    assign constant_value=4'(2'(2'b11));
  endmodule|});
  print_endline "spade process/wide/hierarchy public API tests passed"
