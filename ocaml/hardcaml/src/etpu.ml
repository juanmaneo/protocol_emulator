(* SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email> *)
(* SPDX-License-Identifier: Apache-2.0 *)
(* Builds one eTPU as rtl/etpu_dual.sv does: a matrix unit and two operand ports, port a and port
   b. A job runs from one port, which the select input picks when a rising start is accepted while
   both ports are idle. Each port follows rtl/etpu_port.sv, with one SRAM request at a time. *)

open Hardcaml
open Signal

(* Holds the states of a port. Their numbers are the order of rtl/etpu_port.sv. *)
let st_idle = 0
let st_req_base0 = 1
let st_wait_base0 = 2
let st_req_base1 = 3
let st_wait_base1 = 4
let st_load0 = 5
let st_load1 = 6
let st_req_stream = 7
let st_wait_stream = 8
let st_stream = 9
let st_read0 = 10
let st_wait_read0 = 11
let st_read1 = 12
let st_wait_read1 = 13
let st_req_write = 14
let st_wait_write = 15

(* Holds the job parameters of an eTPU, as the brick gives them: SRAM word addresses of six bits. *)
type job = {
  base : Signal.t;
  stream_addr : Signal.t;
  stream_count : Signal.t;
  result_addr : Signal.t;
}

(* Holds what a port sees from its bridge: its grant, its response and the response data. *)
type port_in = { granted : Signal.t; rsp_valid : Signal.t; rsp_data : Signal.t }

(* Holds what one port drives: its SRAM request, its matrix operation, and whether it is busy. Its
   done pulse is high in the clock after the last write's response. *)
type port_out = {
  request : Bridge.request;
  op : Signal.t;
  op_data : Signal.t;
  port_busy : Signal.t;
  port_done : Signal.t;
}

(* Holds what the eTPU drives: its busy flag, its done pulse and the SRAM request of each port. *)
type t = { busy : Signal.t; finished : Signal.t; requests : Bridge.request array }

(* Returns the value of the first case whose condition is high, or [default] if none is. *)
let select_by cases ~default =
  List.fold_right (fun (cond, value) rest -> mux2 cond value rest) cases default

(* Builds one operand port. [start] accepts a job, and [out_valid] and [out_data] are the matrix
   output, which the port takes in its read-wait states. *)
let port ~clock ~clear ~start ~(job : job) ~(input : port_in) ~out_valid ~out_data =
  let spec = Reg_spec.create ~clear () ~clock in
  let state = wire 4 in
  let is s = state ==:. s in
  let at_idle = is st_idle in
  let accept = at_idle &: start in
  let base = reg spec ~enable:accept job.base in
  let result_addr = reg spec ~enable:accept job.result_addr in
  let stream_addr = wire 6 and remaining = wire 6 and index = wire 2 in
  let stepping = accept |: is st_stream in
  stream_addr <== reg spec ~enable:stepping (mux2 at_idle job.stream_addr (stream_addr +:. 1));
  remaining <== reg spec ~enable:stepping (mux2 at_idle job.stream_count (remaining -:. 1));
  let load0 = reg spec ~enable:(is st_wait_base0 &: input.rsp_valid) input.rsp_data in
  let load1 = reg spec ~enable:(is st_wait_base1 &: input.rsp_valid) input.rsp_data in
  let stream_word = reg spec ~enable:(is st_wait_stream &: input.rsp_valid) input.rsp_data in
  let row0 = reg spec ~enable:(is st_wait_read0 &: out_valid) out_data in
  let row1 = reg spec ~enable:(is st_wait_read1 &: out_valid) out_data in
  let last_write = index ==:. 3 in
  let written = is st_wait_write &: input.rsp_valid in
  index
  <== reg spec
        ~enable:((is st_wait_read1 &: out_valid) |: (written &: ~:last_write))
        (mux2 (is st_wait_read1) (zero 2) (index +:. 1));
  let k s = of_int ~width:4 s in
  let next =
    mux state
      [
        mux2 start (k st_req_base0) (k st_idle);
        mux2 input.granted (k st_wait_base0) (k st_req_base0);
        mux2 input.rsp_valid (k st_req_base1) (k st_wait_base0);
        mux2 input.granted (k st_wait_base1) (k st_req_base1);
        mux2 input.rsp_valid (k st_load0) (k st_wait_base1);
        k st_load1;
        mux2 (remaining ==:. 0) (k st_read0) (k st_req_stream);
        mux2 input.granted (k st_wait_stream) (k st_req_stream);
        mux2 input.rsp_valid (k st_stream) (k st_wait_stream);
        mux2 (remaining ==:. 1) (k st_read0) (k st_req_stream);
        k st_wait_read0;
        mux2 out_valid (k st_read1) (k st_wait_read0);
        k st_wait_read1;
        mux2 out_valid (k st_req_write) (k st_wait_read1);
        mux2 input.granted (k st_wait_write) (k st_req_write);
        mux2 input.rsp_valid (mux2 last_write (k st_idle) (k st_req_write)) (k st_wait_write);
      ]
  in
  state <== reg spec next;
  let write_half =
    mux index [ select row0 15 0; select row0 31 16; select row1 15 0; select row1 31 16 ]
  in
  let request =
    {
      Bridge.valid = is st_req_base0 |: is st_req_base1 |: is st_req_stream |: is st_req_write;
      write = is st_req_write;
      addr =
        select_by
          [
            (is st_req_base0, base);
            (is st_req_base1, base +:. 1);
            (is st_req_stream, stream_addr);
            (is st_req_write, result_addr +: uresize index 6);
          ]
          ~default:(zero 6);
      wdata = select_by [ (is st_req_write, write_half) ] ~default:(zero 16);
    }
  in
  let op =
    select_by
      [
        (is st_load0 |: is st_load1, of_int ~width:2 Matrix.op_load);
        (is st_stream, of_int ~width:2 Matrix.op_stream);
        (is st_read0 |: is st_read1, of_int ~width:2 Matrix.op_read);
      ]
      ~default:(zero 2)
  in
  let op_data =
    select_by
      [ (is st_load0, load0); (is st_load1, load1); (is st_stream, stream_word) ]
      ~default:(zero 16)
  in
  {
    request;
    op;
    op_data;
    port_busy = ~:at_idle;
    port_done = reg spec (written &: last_write);
  }

(* Builds one eTPU. [start] and [sel] are the fabric's outputs, and [a] and [b] are the two ports'
   views of their bridges. *)
let create ~clock ~clear ~start ~sel ~job ~(a : port_in) ~(b : port_in) : t =
  let spec = Reg_spec.create ~clear () ~clock in
  let start_a = wire 1 and start_b = wire 1 in
  let out_valid = wire 1 and out_data = wire 32 in
  let port_a = port ~clock ~clear ~start:start_a ~job ~input:a ~out_valid ~out_data in
  let port_b = port ~clock ~clear ~start:start_b ~job ~input:b ~out_valid ~out_data in
  (* A start is accepted on a rising edge while both ports are idle, and sel picks the port. *)
  let start_q = reg spec start in
  let accept = start &: ~:start_q &: ~:(port_a.port_busy) &: ~:(port_b.port_busy) in
  start_a <== (accept &: ~:sel);
  start_b <== (accept &: sel);
  (* Only one port is busy at a time, and an idle port drives NOP with zero data, so the two
     ports' codes can be ORed into the matrix unit. *)
  let matrix =
    Matrix.create ~clock ~clear ~op:(port_a.op |: port_b.op)
      ~op_data:(port_a.op_data |: port_b.op_data)
  in
  out_valid <== matrix.Matrix.out_valid;
  out_data <== matrix.Matrix.out_data;
  {
    busy = port_a.port_busy |: port_b.port_busy;
    finished = port_a.port_done |: port_b.port_done;
    requests = [| port_a.request; port_b.request |];
  }
