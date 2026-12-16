// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_etpu;
  logic clk=0, rst_n=0;
  logic [1:0] op=0;
  logic [15:0] data=0;
  wire valid, native_valid;
  wire [31:0] result, native_result;
  integer seed=94126, checks=0;
  integer signed weights[2][2];
  integer signed accumulators[2];
  integer signed x0,x1;
  logic [15:0] word_value;
  always #5 clk=~clk;
  etpu translated(.clk_i(clk),.rst_n_i(rst_n),.op_i(op),.op_data_i(data),
                  .output__({valid,result}));
  reference_etpu native(.clk(clk),.rst_n(rst_n),.op(op),.op_data(data),
                       .out_valid(native_valid),.out_data(native_result));
  task automatic tick;
    @(posedge clk); #1;
    if ({valid,result} !== {native_valid,native_result})
      $fatal(1,"FAIL: eTPU native mismatch actual=%h native=%h",{valid,result},{native_valid,native_result});
    checks++;
    @(negedge clk); #1;
  endtask
  task automatic issue(input logic [1:0] command,input logic [15:0] payload);
    op=command; data=payload; tick(); op=0; data=0; tick();
  endtask
  initial begin
    tick(); rst_n=1;
    for(int trial=0;trial<256;trial++) begin
      for(int row=0;row<2;row++) begin
        word_value=16'($random(seed));
        if(trial==0) word_value=16'h8080;
        if(trial==1) word_value=16'h7f80;
        weights[row][0]=$signed(word_value[7:0]);
        weights[row][1]=$signed(word_value[15:8]);
        accumulators[row]=0;
        issue(1,word_value);
      end
      for(int stream=0;stream<1+(trial%8);stream++) begin
        word_value=16'($random(seed));
        if(trial<2) word_value=16'h8080;
        x0=$signed(word_value[7:0]); x1=$signed(word_value[15:8]);
        for(int row=0;row<2;row++)
          accumulators[row]=accumulators[row]+weights[row][0]*x0+weights[row][1]*x1;
        issue(2,word_value);
      end
      for(int row=0;row<2;row++) begin
        issue(3,0);
        if(!valid || result !== (accumulators[row]<0 ? 32'd0 : 32'(accumulators[row])))
          $fatal(1,"FAIL: signed MAC trial=%0d row=%0d actual=%h expected=%h",trial,row,result,accumulators[row]);
      end
    end
    $display("PASS: signed eTPU 256 jobs, %0d native comparisons, 512 independent ReLU results",checks);
    $display("PASS"); $finish;
  end
endmodule
