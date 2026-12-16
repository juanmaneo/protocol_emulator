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
  match Transpiler.to_spade [ ("packed", source) ] with
  | Ok [ (_, text) ] -> text
  | Ok _ -> failwith "expected one emitted packed-view file"
  | Error message -> failwith ("packed-view translation should succeed: " ^ message)

let expect text fragment =
  if not (contains text fragment) then
    failwith ("packed-view output should contain: " ^ fragment ^ "\n" ^ text)

let reject label source fragment =
  match Transpiler.to_spade [ ("rejected", source) ] with
  | Error message when contains message fragment -> ()
  | Error message -> failwith (label ^ ": unexpected diagnostic: " ^ message)
  | Ok _ -> failwith (label ^ ": unsupported semantics should be rejected")

let () =
  let ports = emit {|module packed_ports (
    input logic [1:0][3:0] words,
    output logic [1:0][3:0] whole,
    output logic [3:0] low_word,
    output logic [3:0] high_word,
    output logic selected_bit
  );
    assign whole = words;
    assign low_word = words[0];
    assign high_word = words[1];
    assign selected_bit = words[1][2];
  endmodule|} in
  expect ports "words: uint<8>";
  expect ports "let whole: uint<8> = words;";
  expect ports "let low_word: uint<4> = trunc::<_, uint<4>>((words >> 0u8));";
  expect ports "let high_word: uint<4> = trunc::<_, uint<4>>((words >> 4u8));";
  expect ports "(trunc::<_, uint<4>>((words >> 4u8)) >> 2u4)";
  let aliases = emit {|module packed_alias (
    input logic [7:0] data, output logic [3:0] result
  );
    wire [1:0][3:0] lanes = data;
    assign result = lanes[1];
  endmodule|} in
  expect aliases "let result: uint<4> = trunc::<_, uint<4>>((data >> 4u8));";
  let state = emit {|module packed_state (
    input logic clk, input logic write_enable, input logic [1:0] address,
    input logic [3:0] data, output logic [3:0][3:0] whole,
    output logic [2:0] selected
  );
    logic [3:0][3:0] cells;
    always_ff @(posedge clk) if (write_enable) cells[address] <= data;
    assign whole = cells;
    assign selected = cells[address][3:1];
  endmodule|} in
  expect state "reg(clk) cells: [uint<4>; 4]";
  expect state "concat(cells[3u2], concat(cells[2u2], concat(cells[1u2], cells[0u2])))";
  expect state "let selected: uint<3> = trunc::<_, uint<3>>((cells[address] >> 1u4));";
  let ranges = emit {|module packed_ranges (
    input logic [2:0][3:0] data,
    output logic [7:0] upper,
    output logic [2:0] nested,
    output logic [11:0] whole,
    output logic bit_value
  );
    assign upper = data[2:1];
    assign nested = data[1][3:1];
    assign whole = data[2:0];
    assign bit_value = data[0][0];
  endmodule|} in
  expect ranges "let upper: uint<8> = trunc::<_, uint<8>>((data >> 4u12));";
  expect ranges "let whole: uint<12> = data;";
  expect ranges "trunc::<_, uint<3>>((trunc::<_, uint<4>>((data >> 4u12)) >> 1u4))";
  let compound = emit {|module compound_selects (
    input logic [1:0][3:0] words, input logic [7:0] flat,
    output logic [7:0] joined, output logic equal,
    output logic [11:0] repeated
  );
    assign joined = {words[1], words[0]};
    assign equal = words[1] == words[0];
    assign repeated = {3{flat[3:0]}};
  endmodule|} in
  expect compound "concat(trunc::<_, uint<4>>((words >> 4u8)), trunc::<_, uint<4>>((words >> 0u8)))";
  expect compound "(trunc::<_, uint<4>>((words >> 4u8)) == trunc::<_, uint<4>>((words >> 0u8)))";
  expect compound "concat(trunc::<_, uint<4>>((flat >> 0u8)), concat(trunc::<_, uint<4>>((flat >> 0u8)), trunc::<_, uint<4>>((flat >> 0u8))))";
  let single = emit {|module packed_single (
    input logic [0:0][0:0] value, output logic result
  ); assign result = value[0][0]; endmodule|} in
  expect single "let result: bool = value;";
  let one_bit_vectors = emit {|module one_bit_vectors (
    input logic clk, input logic enable, input logic address,
    input logic [0:0] value,
    output logic bit_result, output logic slice_result,
    output logic array_bit, output logic array_slice, output logic scalar_word
  );
    logic [0:0] cells [2];
    logic scalar_cells [2];
    always_ff @(posedge clk) if (enable) begin
      cells[address] <= value;
      scalar_cells[address] <= value;
    end
    assign bit_result = value[0];
    assign slice_result = value[0:0];
    assign array_bit = cells[address][0];
    assign array_slice = cells[address][0:0];
    assign scalar_word = scalar_cells[address];
  endmodule|} in
  expect one_bit_vectors "let bit_result: bool = value;";
  expect one_bit_vectors "let slice_result: bool = value;";
  expect one_bit_vectors "reg(clk) cells: [bool; 2]";
  expect one_bit_vectors "reg(clk) scalar_cells: [bool; 2]";
  let partial = emit {|module partial_dependencies (
    input logic a, input logic b, input logic c, output logic [3:0] result
  );
    assign result[3] = a;
    assign result[2] = b;
    assign result[1] = c;
    assign result[0] = |result[3:1];
  endmodule|} in
  expect partial "let result_0: bool";
  let hierarchy = emit {|module packed_child (
    input logic [1:0][3:0] data, output logic [1:0][3:0] result
  ); assign result = data; endmodule
  module packed_parent (input logic [7:0] data, output logic [3:0] result);
    wire [1:0][3:0] lanes;
    packed_child u (.data(data), .result(lanes));
    assign result = lanes[1];
  endmodule|} in
  expect hierarchy "let lanes: uint<8> = inst packed_child(data: data);";
  let wide_storage = emit {|module wide_storage (
    input logic clk, input logic [2:0] address, input logic [15:0] data,
    output logic [15:0] result
  );
    logic [7:0][15:0] cells;
    always_ff @(posedge clk) cells[address] <= data;
    assign result = cells[address];
  endmodule|} in
  expect wide_storage "reg(clk) cells: [uint<16>; 8]";
  List.iter (fun (label, source, diagnostic) -> reject label source diagnostic)
    [ ("scalar bit select",
       "module bad(input logic d, output logic q); assign q=d[0]; endmodule",
       "a packed select has no remaining dimension");
      ("scalar part select",
       "module bad(input logic d, output logic q); assign q=d[0:0]; endmodule",
       "a packed select has no remaining dimension");
      ("scalar wire part select",
       "module bad(input logic d, output logic q); wire alias_value=d; assign q=alias_value[0:0]; endmodule",
       "a packed select has no remaining dimension");
      ("scalar bit target",
       "module bad(input logic d, output logic q); assign q[0]=d; endmodule",
       "a packed select has no remaining dimension");
      ("scalar array nested bit select",
       "module bad(input logic clk, input logic address, input logic d, output logic q); logic cells[2]; always_ff @(posedge clk) cells[address]<=d; assign q=cells[address][0]; endmodule",
       "a packed select has no remaining dimension");
      ("scalar array nested part select",
       "module bad(input logic clk, input logic address, input logic d, output logic q); logic cells[2]; always_ff @(posedge clk) cells[address]<=d; assign q=cells[address][0:0]; endmodule",
       "a packed select has no remaining dimension");
      ("one-bit vector extra bit select",
       "module bad(input logic [0:0] d, output logic q); assign q=d[0][0]; endmodule",
       "a packed select has no remaining dimension");
      ("one-bit vector extra part select",
       "module bad(input logic [0:0] d, output logic q); assign q=d[0][0:0]; endmodule",
       "a packed select has no remaining dimension");
      ("nonzero packed lower bound",
       "module bad(input logic [3:1][3:0] d, output logic q); assign q=d[1][0]; endmodule",
       "packed ranges must end at bit 0");
      ("ascending packed range",
       "module bad(input logic [0:3][3:0] d, output logic q); assign q=d[0][0]; endmodule",
       "packed ranges must end at bit 0");
      ("oversize packed port",
       "module bad(input logic [256:0][15:0] d, output logic q); assign q=d[0][0]; endmodule",
       "packed value wider than 4096 bits");
      ("oversize packed view",
       "module bad(input logic clk, input logic [15:0] d, output logic [15:0] q); logic [256:0][15:0] cells; always_ff @(posedge clk) cells[0]<=d; assign q=cells; endmodule",
       "packed value wider than 4096 bits");
      ("oversize third packed dimension",
       "module bad(input logic [16:0][16:0][15:0] d, output logic q); assign q=d[0][0][0]; endmodule",
       "packed value wider than 4096 bits");
      ("packed count dimension",
       "module bad(input logic [2][3:0] d, output logic q); assign q=d[0][0]; endmodule",
       "unpacked dimension cannot be part of a packed type");
      ("packed register count dimension",
       "module bad(input logic clk, input logic [3:0] d, output logic [3:0] q); logic [2][3:0] cells; always_ff @(posedge clk) cells[0]<=d; assign q=cells[0]; endmodule",
       "unpacked dimension cannot be part of a packed type");
      ("mixed packed and unpacked shapes",
       "module bad(input logic clk, input logic [7:0] d, output logic [7:0] q); logic [1:0][3:0] cells [2]; always_ff @(posedge clk) cells[0]<=d; assign q=cells[0]; endmodule",
       "multi-dimensional packed elements of unpacked arrays");
      ("unpacked whole value",
       "module bad(input logic clk, input logic [3:0] d, output logic [7:0] q); logic [3:0] cells [2]; always_ff @(posedge clk) cells[0]<=d; assign q=cells; endmodule",
       "whole-array values are not supported");
      ("unpacked part select",
       "module bad(input logic clk, input logic [3:0] d, output logic [3:0] q); logic [3:0] cells [2]; always_ff @(posedge clk) cells[0]<=d; assign q=cells[1:0]; endmodule",
       "whole-array values are not supported");
      ("out-of-bounds outer index",
       "module bad(input logic [1:0][3:0] d, output logic [3:0] q); assign q=d[2]; endmodule",
       "index 2 is outside a packed dimension of 2 elements");
      ("out-of-bounds inner index",
       "module bad(input logic [1:0][3:0] d, output logic q); assign q=d[0][4]; endmodule",
       "index 4 is outside a packed dimension of 4 elements");
      ("too many selects",
       "module bad(input logic [1:0][3:0] d, output logic q); assign q=d[0][0][0]; endmodule",
       "no remaining dimension");
      ("index after a part select",
       "module bad(input logic [2:0][3:0] d, output logic q); assign q=d[2:1][0]; endmodule",
       "selects after a part select are not supported");
      ("part select after a part select",
       "module bad(input logic [7:0] d, output logic [1:0] q); assign q=d[7:4][1:0]; endmodule",
       "selects after a part select are not supported");
      ("reversed part select",
       "module bad(input logic [3:0] d, output logic [2:0] q); assign q=d[1:3]; endmodule",
       "outside a descending packed dimension");
      ("out-of-bounds part select",
       "module bad(input logic [3:0] d, output logic [3:0] q); assign q=d[4:1]; endmodule",
       "outside a descending packed dimension");
      ("signed runtime packed-port index",
       "module bad(input logic [1:0][3:0] d, input logic i, output logic [3:0] q); assign q=d[i?1'(1):1'(0)]; endmodule",
       "signed dynamic index");
      ("runtime part bound",
       "module bad(input logic [3:0] d, input logic [1:0] i, output logic [2:0] q); assign q=d[i:0]; endmodule",
       "i is not a constant");
      ("dynamic indexed part select remains unsupported",
       "module bad(input logic [3:0] d, input logic i, output logic [1:0] q); assign q=d[i+:2]; endmodule",
       "dynamic indexed part selects are not supported");
      ("packed word write widths remain checked",
       "module bad(input logic d, output logic [1:0][3:0] q); assign q[0]=d; assign q[1]=d; endmodule",
       "word 0 of q needs a 4-bit value");
      ("signed packed type",
       "module bad(input logic signed [1:0][3:0] d, output logic [7:0] q); assign q=d; endmodule",
       "signed types are not supported");
      ("trunc builtin cannot be shadowed",
       "module bad(input logic [3:0] trunc, output logic [2:0] q); assign q=trunc[3:1]; endmodule",
       "trunc is a Spade keyword");
      ("width checks are not relaxed",
       "module bad(input logic [1:0][3:0] d, output logic [2:0] q); assign q=d[0]; endmodule",
       "q needs a 3-bit value, but this value is 4 bits wide") ];
  print_endline "spade packed-view tests passed"
