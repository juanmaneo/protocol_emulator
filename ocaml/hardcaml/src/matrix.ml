(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds the matrix unit of systemverilog/rtl/etpu.sv, the 2 x 2 INT8 array of crates/etpu. The operation and its
   data are registered on entry, so an operation takes effect one clock after the port presents it,
   and a READ shows its output on the clock after that. The accumulators are 32 bits and wrap. *)

open Hardcaml
open Signal

(* Holds the operation codes that the ports drive, as systemverilog/rtl/etpu_port.sv encodes them. *)
let op_load = 1
let op_stream = 2
let op_read = 3

(* Holds the output registers, which show a READ's ReLU for one clock. *)
type t = { out_valid : Signal.t; out_data : Signal.t }

(* Builds the unit. [op] is the two-bit operation code and [op_data] its 16-bit word, which holds
   two INT8 values, the low byte first. *)
let create ~clock ~clear ~op ~op_data =
  let spec = Reg_spec.create ~clear () ~clock in
  let op_reg = reg spec op in
  let op_data_reg = reg spec op_data in
  let is code = op_reg ==:. code in
  let load_row = wire 1 and read_row = wire 1 in
  (* A LOAD writes the row that load_row selects, and each LOAD flips it. Row r holds its weight
     w[r][0] in bits 7:0 and w[r][1] in bits 15:8. *)
  let weights =
    Array.init 2 (fun r -> reg spec ~enable:(is op_load &: (load_row ==:. r)) op_data_reg)
  in
  load_row <== reg spec ~enable:(is op_load) (~:load_row);
  let act0 = select op_data_reg 7 0 and act1 = select op_data_reg 15 8 in
  let acc = Array.init 2 (fun _ -> wire 32) in
  (* A STREAM adds both products to each row. The second READ clears both rows, after its ReLU
     has been taken. *)
  let row_sum r =
    let w0 = select weights.(r) 7 0 and w1 = select weights.(r) 15 8 in
    acc.(r) +: sresize (w0 *+ act0) 32 +: sresize (w1 *+ act1) 32
  in
  let read_now = is op_read in
  let clear_rows = read_now &: read_row in
  Array.iteri
    (fun r a ->
      a <== reg spec ~enable:(is op_stream |: clear_rows) (mux2 read_now (zero 32) (row_sum r)))
    acc;
  read_row <== reg spec ~enable:read_now (~:read_row);
  let acc_read = mux2 read_row acc.(1) acc.(0) in
  let relu = mux2 (bit acc_read 31) (zero 32) acc_read in
  { out_valid = reg spec read_now; out_data = reg spec ~enable:read_now relu }
