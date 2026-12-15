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

let emit source =
  match Transpiler.to_spade [ ("connectivity", source) ] with
  | Ok [ (_, text) ] -> text
  | Ok _ -> failwith "expected one emitted connectivity file"
  | Error message -> failwith ("packed connectivity should translate: " ^ message)

let expect text fragment =
  if not (contains text fragment) then
    failwith ("packed connectivity output should contain: " ^ fragment ^ "\n" ^ text)

let reject label source fragment =
  match Transpiler.to_spade [ ("rejected", source) ] with
  | Error message when contains message fragment -> ()
  | Error message -> failwith (label ^ ": unexpected diagnostic: " ^ message)
  | Ok _ -> failwith (label ^ ": unsupported semantics should be rejected")

let () =
  let words = emit {|module packed_writes (
    input logic [3:0] a, input logic [3:0] b,
    output logic [2:0][3:0] words, output logic [2:0] selected,
    output logic [7:0] span, output logic [11:0] copied
  );
    assign words[0] = a;
    assign words[2] = words[1] ^ b;
    assign words[1] = words[0] | b;
    assign selected = words[2][1+:3];
    assign span = words[2-:2];
    assign copied = words;
  endmodule|} in
  expect words "let words_1: uint<4> = (a | b);";
  expect words "let words_2: uint<4> = (words_1 ^ b);";
  expect words "let words: uint<12> = concat(words_2, concat(words_1, a));";
  expect words "let selected: uint<3> = trunc::<_, uint<3>>((words_2 >> 1u4));";
  expect words "let span: uint<8> = concat(words_2, words_1);";
  let indexed = emit {|module indexed_reads (
    input logic [11:0] data, output logic [2:0] up, output logic [2:0] down,
    output logic [5:0] joined, output logic same, output logic [11:0] repeated
  );
    localparam int START = 6;
    localparam int WIDTH = 3;
    assign up = data[START+:WIDTH];
    assign down = data[START+WIDTH-1-:WIDTH];
    assign joined = {data[0+:3], data[11-:3]};
    assign same = data[0+:3] == data[2-:3];
    assign repeated = {4{data[0+:3]}};
  endmodule|} in
  expect indexed "let up: uint<3> = trunc::<_, uint<3>>((data >> 6u12));";
  expect indexed "let down: uint<3> = trunc::<_, uint<3>>((data >> 6u12));";
  expect indexed "concat(trunc::<_, uint<3>>((data >> 0u12)), trunc::<_, uint<3>>((data >> 9u12)))";
  let aliases = emit {|module aliases (
    input logic [3:0] a, input logic [3:0] b, output logic [7:0] result
  );
    wire [1:0][3:0] lanes;
    assign lanes[0] = a;
    assign lanes[1] = b;
    assign result = lanes;
  endmodule|} in
  expect aliases "let result: uint<8> = lanes;";
  let fills = emit {|module fills (
    output logic [2:0][3:0] words, output logic [0:0][3:0] single,
    output logic [0:0] bit_value
  );
    assign words[0] = '0;
    assign words[1] = '1;
    assign words[2] = 4'd5;
    assign single[0] = '1;
    assign bit_value[0] = '0;
  endmodule|} in
  expect fills "let words_0: uint<4> = 0u4;";
  expect fills "let words_1: uint<4> = 15u4;";
  expect fills "let single: uint<4> = 15u4;";
  expect fills "let bit_value: bool = false;";
  let array = emit {|module array_slice (
    input logic clk, input logic address, input logic [7:0] data,
    output logic [3:0] result
  );
    logic [7:0] cells [2];
    always_ff @(posedge clk) cells[address] <= data;
    assign result = cells[address][7-:4];
  endmodule|} in
  expect array "let result: uint<4> = trunc::<_, uint<4>>((cells[";
  let scoped = emit {|module scoped (
    input logic [3:0] data, output logic [7:0] result
  );
    if (1) begin : s
      wire [1:0][3:0] lanes;
      assign lanes[0] = data;
      assign lanes[1] = ~data;
      assign result = lanes;
    end
  endmodule|} in
  expect scoped "concat(__gen1_lanes_1, data)";
  List.iter (fun (label, source, diagnostic) -> reject label source diagnostic)
    [ ("dynamic indexed start",
       "module bad(input logic [7:0] d, input logic i, output logic [1:0] q); assign q=d[i+:2]; endmodule",
       "dynamic indexed part selects are not supported yet");
      ("runtime indexed width",
       "module bad(input logic [7:0] d, input logic i, output logic [1:0] q); assign q=d[0+:i]; endmodule",
       "i is not a constant");
      ("zero indexed width",
       "module bad(input logic [7:0] d, output logic q); assign q=d[0+:0]; endmodule",
       "indexed part select width must be in 1 to 8");
      ("negative indexed width",
       "module bad(input logic [7:0] d, output logic q); assign q=d[0+:0-1]; endmodule",
       "indexed part select width must be in 1 to 8");
      ("oversize indexed width",
       "module bad(input logic [7:0] d, output logic q); assign q=d[0+:9]; endmodule",
       "indexed part select width must be in 1 to 8");
      ("ascending indexed overflow",
       "module bad(input logic [7:0] d, output logic [1:0] q); assign q=d[7+:2]; endmodule",
       "indexed part select is outside a descending packed dimension of 8 elements");
      ("descending indexed underflow",
       "module bad(input logic [7:0] d, output logic [1:0] q); assign q=d[0-:2]; endmodule",
       "indexed part select is outside a descending packed dimension of 8 elements");
      ("indexed negative start",
       "module bad(input logic [7:0] d, output logic q); assign q=d[0-1+:1]; endmodule",
       "indexed part select is outside a descending packed dimension of 8 elements");
      ("indexed start outside vector",
       "module bad(input logic [7:0] d, output logic q); assign q=d[8-:1]; endmodule",
       "indexed part select is outside a descending packed dimension of 8 elements");
      ("scalar indexed select",
       "module bad(input logic d, output logic q); assign q=d[0+:1]; endmodule",
       "a packed select has no remaining dimension");
      ("select after indexed select",
       "module bad(input logic [7:0] d, output logic q); assign q=d[0+:2][0]; endmodule",
       "selects after a part select are not supported");
      ("indexed select after indexed select",
       "module bad(input logic [7:0] d, output logic q); assign q=d[0+:2][0+:1]; endmodule",
       "selects after a part select are not supported");
      ("dynamic packed write",
       "module bad(input logic i, input logic [3:0] d, output logic [1:0][3:0] q); assign q[i]=d; endmodule",
       "i is not a constant");
      ("out-of-bounds packed write",
       "module bad(input logic [3:0] d, output logic [1:0][3:0] q); assign q[2]=d; endmodule",
       "word 2 is outside q, which has 2 packed elements");
      ("single word out-of-bounds write",
       "module bad(input logic [3:0] d, output logic [0:0][3:0] q); assign q[1]=d; endmodule",
       "word 1 is outside q, which has 1 packed element");
      ("word write width",
       "module bad(input logic d, output logic [1:0][3:0] q); assign q[0]=d; assign q[1]=4'd0; endmodule",
       "word 0 of q needs a 4-bit value, but this value is 1 bits wide");
      ("overlapping word drivers",
       "module bad(input logic [3:0] d, output logic [1:0][3:0] q); assign q[0]=d; assign q[0]=d; endmodule",
       "word 0 of q has two drivers");
      ("missing word driver",
       "module bad(input logic [3:0] d, output logic [1:0][3:0] q); assign q[0]=d; endmodule",
       "word 1 of q is never driven");
      ("whole and partial drivers",
       "module bad(input logic [7:0] d, output logic [1:0][3:0] q); assign q=d; assign q[0]=d[3:0]; endmodule",
       "q is driven word by word and as a whole");
      ("word dependency cycle",
       "module bad(output logic [1:0][3:0] q); assign q[0]=q[1]; assign q[1]=q[0]; endmodule",
       "combinational loop through q_0");
      ("input word driver",
       "module bad(input logic [1:0][3:0] d, output logic [3:0] q); assign d[0]=4'd0; assign q=d[1]; endmodule",
       "input d cannot be driven");
      ("word name collision",
       "module bad(input logic [3:0] d, output logic [1:0][3:0] q); wire [3:0] q_0=d; assign q[0]=d; assign q[1]=d; endmodule",
       "word 0 of q would be named q_0, which is already a name");
      ("incomplete continuous storage",
       "module bad(input logic [3:0] d, output logic [3:0] q); logic [1:0][3:0] cells; assign cells[0]=d; assign q=cells[0]; endmodule",
       "word 1 of cells is never driven");
      ("nested word write",
       "module bad(input logic d, output logic [1:0][3:0] q); assign q[0][0]=d; endmodule",
       "only a plain name, or one bit of a plain name, can be assigned");
      ("indexed write",
       "module bad(input logic [3:0] d, output logic [7:0] q); assign q[0+:4]=d; endmodule",
       "only a plain name, or one bit of a plain name, can be assigned");
      ("unknown fill",
       "module bad(output logic [3:0] q); assign q='x; endmodule",
       "fill literals such as '0 are not supported yet") ];
  print_endline "spade packed-connectivity tests passed"
