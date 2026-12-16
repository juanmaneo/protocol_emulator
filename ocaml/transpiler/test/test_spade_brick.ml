(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)

open Sv_transpiler

let contains text fragment =
  let rec at n = n + String.length fragment <= String.length text
    && (String.sub text n (String.length fragment) = fragment || at (n + 1)) in
  at 0

let accept ?(ihp_sram = false) label source =
  match Transpiler.to_spade ~ihp_sram [label, source] with
  | Ok files -> String.concat "\n" (List.map snd files)
  | Error message -> failwith (label ^ ": expected supported semantics: " ^ message)

let reject ?(ihp_sram = false) label source fragment =
  match Transpiler.to_spade ~ihp_sram [label, source] with
  | Error message when contains message fragment -> ()
  | Error message -> failwith (label ^ ": wrong error: " ^ message)
  | Ok _ -> failwith (label ^ ": unsafe source accepted")

let () =
  ignore (accept "enum case" {|module state_machine(input logic clk, en, output logic q);
    typedef enum logic [1:0] {IDLE, ISSUE, WAIT} state_t;
    state_t state;
    always_ff @(posedge clk) begin
      case(state)
        IDLE: if(en) state<=ISSUE;
        ISSUE, WAIT: state<=IDLE;
        default: state<=IDLE;
      endcase
      q<=state==WAIT;
    end
  endmodule|});
  List.iter (fun (label, members, error) ->
    reject label ("module bad(input logic clk, output logic q); typedef enum logic [1:0] {"
      ^ members ^ "} state_t; state_t state; always_ff @(posedge clk) state<=A; assign q=state==A; endmodule") error)
    ["enum overflow", "A=3,B", "does not fit";
     "enum duplicate", "A=1,B=1", "duplicate value";
     "enum duplicate name", "A,A", "declared twice"];
  ignore (accept "blocking dynamic loop" {|module round_robin(input logic [3:0] requests,
    input logic [1:0] start, output logic [3:0] ready);
    logic [1:0] candidate; logic found;
    always_comb begin
      ready='0; candidate='0; found=1'b0;
      for(int k=0;k<4;k++) begin
        candidate=start+2'(k);
        if(!found && requests[candidate]) begin ready[candidate]=1'b1; found=1'b1; end
      end
    end
  endmodule|});
  ignore (accept "packed dynamic writes and whole reset" {|module packed_state(input logic clk, rst_n,
    input logic select, input logic [15:0] d, output logic [15:0] q);
    logic [1:0][1:0][7:0] cells;
    always_ff @(posedge clk) if(!rst_n) cells<='0; else cells[select]<=d;
    assign q=cells[select];
  endmodule|});
  ignore (accept "packed array combinational update" {|module packed_comb(input logic select,
    input logic [3:0] d, output logic [7:0] q);
    logic [1:0][3:0] lanes;
    always_comb begin lanes='0; lanes[select]=d; end
    assign q=lanes;
  endmodule|});
  ignore (accept "disjoint generated sequential bits" {|module bits(input logic clk,
    input logic [3:0] d,output logic [3:0] q);
    for(genvar i=0;i<4;i++) begin always_ff @(posedge clk) q[i]<=d[i]; end
  endmodule|});
  reject "overlapping sequential slices" {|module bad(input logic clk,input logic [3:0] d,output logic [3:0] q);
    always_ff @(posedge clk) q[2:0]<=d[2:0]; always_ff @(posedge clk) q[3:2]<=d[3:2]; endmodule|}
    "overlapping always_ff drivers";
  reject "signed dynamic partial write" {|module bad(input logic clk,c,d,output logic [7:0] q);
    always_ff @(posedge clk) q[c?3'(7):3'(0)]<=d; endmodule|} "signed dynamic index";
  reject "dynamic write out of range" {|module bad(input logic clk,input logic [2:0] index,
    input logic d,output logic [3:0] q); always_ff @(posedge clk) q[index]<=d; endmodule|} "must be 2 bits";
  reject "dynamic nonpower packed read" {|module bad(input logic [2:0][3:0] d,
    input logic [1:0] i, output logic [3:0] q); assign q=d[i]; endmodule|} "power-of-two";
  reject "case duplicate" {|module bad(input logic clk,c,output logic q);
    always_ff @(posedge clk) case(c) 1'b0:q<=c; 1'b0:q<=c; endcase endmodule|} "label 0 is repeated";
  let product = accept "explicit signed product" {|module product(input logic [7:0] a,b,output logic [31:0] q);
    logic signed [15:0] p;
    assign p=16'(signed'(a))*16'(signed'(b)); assign q=32'(p);
  endmodule|} in
  if not (contains product " * " && contains product "uint<16>" && contains product "if") then
    failwith "signed product must explicitly extend operands and product";
  reject "multiply contextual widening" {|module bad(input logic [3:0] a,b,output logic [8:0] q);
    assign q=9'(a*b); endmodule|} "unsupported context sizing";
  let default_source = {|module child(input logic a=1'b1,output logic q); assign q=a; endmodule
    module top(output logic q); child c(.q(q)); endmodule|} in
  let defaults = accept "input default" default_source in
  if not (contains defaults "a: true") then failwith "omitted input must use its declared default";
  (match Transpiler.to_veryl ["default", default_source] with
  | Ok files when List.exists (fun (_, text) -> contains text "a: input logic = 1'b1,") files -> ()
  | Ok _ | Error _ -> failwith "Veryl must preserve the parsed input default");
  ignore (accept "packed fill default" {|module child(input logic [1:0] a='1,output logic [1:0] q);
    assign q=a; endmodule module top(output logic [1:0] q);child c(.q(q));endmodule|});
  ignore (accept "concatenated edge outputs" {|module edge(input logic [3:0] a,
    output logic x,y,z,w);assign {x,y,z,w}=a;endmodule|});
  reject "concatenated double driver" {|module bad(input logic [1:0] a,output logic q);
    assign {q,q}=a;endmodule|} "two drivers";
  reject "concatenated width" {|module bad(input logic [2:0] a,output logic x,y);
    assign {x,y}=a;endmodule|} "needs a 2-bit value";
  reject "output default" {|module bad(output logic q=1'b1);assign q=1'b0;endmodule|}
    "only input ports";
  reject "default width" {|module child(input logic a=2'b11,output logic q);assign q=a;endmodule
    module top(output logic q);child c(.q(q));endmodule|} "explicit matching width";
  let storage range = "module storage(input logic clk,we,input logic [1:0] address,"
    ^ "input logic [7:0] d,output logic [7:0] q,old_q);logic [7:0] cells " ^ range ^ ";"
    ^ "always_ff @(posedge clk) if(we) begin cells[address]<=d;old_q<=cells[address];end "
    ^ "assign q=cells[address];endmodule" in
  let ascending = accept "ascending unpacked storage" (storage "[0:3]") in
  let descending = accept "descending unpacked storage" (storage "[3:0]") in
  if ascending <> descending then
    failwith "unpacked range direction must not change numeric storage indexing or NBA reads";
  reject "nonzero ascending unpacked storage" (storage "[1:4]") "array ranges must end at index 0";
  reject "nonzero descending unpacked storage" (storage "[4:1]") "array ranges must end at index 0";
  reject "negative ascending unpacked storage" (storage "[0:-1]") "not a constant integer";
  reject "oversize ascending unpacked storage" (storage "[0:1024]") "array length must be in 1 to 1024";
  let wrapper dly = "module macro_top(input logic clk,ce,we,input logic [5:0] addr,"
    ^ "input logic [15:0] d,output logic [15:0] q);"
    ^ "RM_IHPSG13_1P_64x16_c2 m(.A_CLK(clk),.A_MEN(ce),.A_WEN(we),.A_REN(ce),"
    ^ ".A_ADDR(addr),.A_DIN(d),.A_DLY(" ^ dly ^ "),.A_DOUT(q));endmodule" in
  ignore (accept ~ihp_sram:true "explicit SRAM binding" (wrapper "1'b1"));
  (match Transpiler.to_spade ~ihp_sram:true ["ihp_sram_binding", wrapper "1'b1"] with
  | Ok files ->
      let names = List.map fst files in
      if List.length names <> List.length (List.sort_uniq String.compare names) then
        failwith "the explicit SRAM binding must not overwrite an authored output file"
  | Error message -> failwith ("SRAM binding filename hygiene: " ^ message));
  reject "binding is opt in" (wrapper "1'b1") "is not in the sources";
  reject ~ihp_sram:true "SRAM delay low" (wrapper "1'b0") "requires A_DLY tied to constant 1";
  reject ~ihp_sram:true "SRAM delay dynamic" (wrapper "ce") "requires A_DLY tied to constant 1";
  print_endline "PASS: Spade brick layers public API regressions"
