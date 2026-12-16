(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let contains text fragment =
  let n = String.length fragment in
  let rec at offset = offset + n <= String.length text
    && (String.sub text offset n = fragment || at (offset + 1)) in
  at 0

let emit label source =
  match Transpiler.to_spade [label, source] with
  | Ok [_, text] -> text
  | Ok _ -> failwith (label ^ ": expected one source file")
  | Error message -> failwith (label ^ ": should lower: " ^ message)

let reject label source diagnostic =
  match Transpiler.to_spade [label, source] with
  | Error message when contains message diagnostic -> ()
  | Error message -> failwith (label ^ ": unexpected diagnostic: " ^ message)
  | Ok _ -> failwith (label ^ ": unsafe semantics should reject")

let () =
  let signed_indices =
    [ "reported conditional", "c?3'(7):3'(0)";
      "nested conditional", "c?(c?3'(7):3'(0)):3'(1)";
      "unary complement", "~(c?3'(0):3'(7))";
      "same-width size cast", "3'(c?3'(7):3'(0))";
      "narrowing size cast", "3'(c?4'(7):4'(0))";
      "signed bitwise expression", "(c?3'(7):3'(0)) | 3'(0)";
      "nonnegative but unproven signed conditional", "c?3'(3):3'(0)" ] in
  List.iter (fun (label, index) ->
    List.iter (fun (storage, declarations) ->
      let source = "module repro(input logic c,"
        ^ (if storage = "bits" then "input logic clk," else "")
        ^ "input logic [7:0] a,output logic q);" ^ declarations ^ "assign q=" ^ storage ^ "[" ^ index ^ "];endmodule" in
      match Transpiler.to_spade ["repro", source] with
      | Error "module repro: signed dynamic index of a is not supported" when storage = "a" -> ()
      | Error "module repro: signed dynamic index of bits is not supported" when storage = "bits" -> ()
      | Error message -> failwith (label ^ ": unexpected exact diagnostic: " ^ message)
      | Ok _ -> failwith (label ^ ": signed dynamic index must not be zero-extended"))
      [ "a", ""; "bits", "logic bits[8]; for(genvar k=0;k<8;k++) begin always_ff @(posedge clk) bits[k]<=a[k]; end " ])
    signed_indices;
  List.iter (fun (label, index) ->
    let text = emit label ("module unsigned_index(input logic c,input logic [7:0] a,output logic q);"
      ^ "assign q=a[" ^ index ^ "];endmodule") in
    if not (contains text "concat(0u5,") then
      failwith (label ^ ": unsigned dynamic index must retain its zero-extension");
    ignore (emit (label ^ " array") ("module unsigned_index(input logic clk,input logic c,"
      ^ "input logic [7:0] a,output logic q); logic bits[8];"
      ^ "for(genvar k=0;k<8;k++) begin always_ff @(posedge clk) bits[k]<=a[k]; end "
      ^ "assign q=bits[" ^ index ^ "];endmodule")))
    [ "sized unsigned conditional", "c?3'd7:3'd0";
      "mixed signed/unsigned conditional", "c?3'(7):3'b000";
      "unsigned unary complement", "~(c?3'd0:3'd7)";
      "unsigned size cast", "3'(c?4'd7:4'd0)" ];
  let arithmetic = emit "unsigned runtime" {|module runtime_ops(
    input logic [5:0] a,b, input logic [2:0] pin, input logic [7:0] pins,
    output logic [5:0] sum,difference, output logic lt,le,gt,ge,selected,parity);
    assign sum=a+b; assign difference=a-b;
    assign lt=a<b; assign le=a<=b; assign gt=a>b; assign ge=a>=b;
    assign selected=pins[pin]; assign parity=^pins;
  endmodule|} in
  if not (contains arithmetic "trunc::<_, uint<6>>((a + b))") then
    failwith "unsigned addition must truncate Spade's carry bit";
  if not (contains arithmetic "concat(0u5, pin)") then
    failwith "dynamic bit shift must widen its checked index";
  ignore (emit "bounded prefix process" {|module prefix(input logic [2:0] g,p,
    output logic [8:0] stages);
    always_comb begin
      stages='0; stages[0+:3]=g;
      for(int level=0;level<2;level++) begin
        for(int k=0;k<3;k++) begin
          if(k >= (1 << level))
            stages[(level+1)*3+k]=stages[level*3+k] |
              (p[k] & stages[level*3+k-(1 << level)]);
          else stages[(level+1)*3+k]=stages[level*3+k];
        end
      end
    end
  endmodule|});
  ignore (emit "sequential unrolling" {|module seq(input logic clk,
    input logic [3:0] a,output logic [3:0] q);
    always_ff @(posedge clk) for(int k=0;k<3;k++) q<=a;
  endmodule|});
  let leaf = {|module leaf(input logic a,b,output logic x,y);
    assign x=a; assign y=b; endmodule |} in
  let independent = emit "output sensitive hierarchy" (leaf ^ {|module top(
    input logic a, output logic x,y);
    leaf first(.a(a),.b(y),.x(x),.y());
    leaf second(.a(x),.b(a),.x(),.y(y));
  endmodule|}) in
  if not (contains independent "decl x;") then
    failwith "valid output-sensitive feedback requires forward declarations";
  let aliases = emit "forward alias survives" (leaf ^ {|module top(input logic a,
    output logic x,y);
    leaf first(.a(a),.b(y),.x(x),.y());
    leaf second(.a(t),.b(a),.x(),.y(y));
    wire t=x;
  endmodule|}) in
  if not (contains aliases "let t: bool = x;") then
    failwith "a forward alias must not disappear before earlier readers are substituted";
  reject "actual hierarchy feedback" (leaf ^ {|module top(output logic x,y);
    leaf first(.a(y),.b(y),.x(x),.y());
    leaf second(.a(x),.b(x),.x(),.y(y));
  endmodule|}) "combinational loop";
  ignore (emit "nested sibling bit forwarding" {|module bits(input logic a,
    output logic [1:0][1:0] q);
    assign q[0][0]=a; assign q[0][1]=q[0][0];
    assign q[1][0]=q[0][1]; assign q[1][1]=q[1][0];
  endmodule|});
  ignore (emit "child part-select" ({|module leaf(input logic [3:0] a,
    output logic [3:0] q); assign q=a; endmodule |} ^ {|module top(
    input logic [7:0] a, output logic [7:0] q);
    leaf lower(.a(a[3:0]),.q(q[0+:4]));
    leaf upper(.a(a[7:4]),.q(q[7-:4]));
  endmodule|}));
  ignore (emit "single bit slice driver" {|module one(input logic a,output logic [0:0] q);
    assign q[0+:1]=a; endmodule|});
  ignore (emit "mixed word and sub-word drivers" {|module words(input logic [3:0] a,
    output logic [1:0][3:0] q); assign q[0]=a;
    assign q[1][3:2]=a[3:2]; assign q[1][1:0]=a[1:0]; endmodule|});
  List.iter (fun (label, source, diagnostic) -> reject label source diagnostic)
    [ "contextual arithmetic widening", "module bad(input logic [3:0] a,b,output logic [4:0] q); assign q=5'(a+b); endmodule", "unsupported context sizing";
      "nested contextual widening", "module bad(input logic [3:0] a,b,input logic c,output logic [4:0] q); assign q=5'(c?(a+b):a); endmodule", "unsupported context sizing";
      "operand width", "module bad(input logic [3:0] a,input logic [2:0] b,output logic q); assign q=a>b; endmodule", "operands of > are 4 and 3";
      "signed runtime", "module bad(input logic c,output logic [1:0] q); assign q=(c?2'(3):2'(0))+2'(1); endmodule", "signed runtime arithmetic";
      "dynamic bit width", "module bad(input logic [7:0] a,input logic [3:0] i,output logic q); assign q=a[i]; endmodule", "bit index of a must be 3 bits";
      "dynamic nonpower", "module bad(input logic [6:0] a,input logic [2:0] i,output logic q); assign q=a[i]; endmodule", "power-of-two width";
      "partial before initialization", "module bad(input logic a,output logic [3:0] q); always_comb q[0]=a; endmodule", "requires a prior whole assignment";
      "partial overlap", "module bad(input logic [3:0] a,output logic [3:0] q); assign q[3:0]=a; assign q[0]=a[0]; endmodule", "two drivers";
      "partial cycle", "module bad(output logic [1:0][1:0] q); assign q[0][0]=q[0][1]; assign q[0][1]=q[0][0]; assign q[1][0]=1'b0; assign q[1][1]=1'b0; endmodule", "combinational loop";
      "partial output width", "module leaf(input logic a,output logic q); assign q=a; endmodule module bad(input logic a,output logic [3:0] q); leaf u(.a(a),.q(q[0+:2])); endmodule", "wrong width";
      "oversize loop", "module bad(input logic a,output logic q); always_comb for(int k=0;k<1025;k++) q=a; endmodule", "0 to 1024";
      "loop stride", "module bad(input logic a,output logic q); always_comb for(int k=0;k<2;k=k+2) q=a; endmodule", "unit increment";
      "loop overflow", "module bad(input logic a,output logic q); always_comb for(int k=0;k<(1<<31);k++) q=a; endmodule", "constant arithmetic overflow";
      "loop shadow", "module bad(input logic k,output logic q); always_comb for(int k=0;k<2;k++) q=k; endmodule", "shadows an existing name" ];
  print_endline "PASS: Spade CPU lowering public API regressions"
