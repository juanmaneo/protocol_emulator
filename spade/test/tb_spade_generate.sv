// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_generate;
    parameter bit ENABLE = 1'b1;
    logic clk = 1'b0;
    logic rst_n = 1'b0;
    logic en = 1'b0;
    logic [3:0] a = 4'd0;
    logic [3:0] b = 4'd0;
    wire [19:0] translated;
    wire [19:0] reference_value;
    wire [3:0] direct_value = ENABLE ? ~b : a ^ b;
    logic [3:0] expected_local = 'x;
    logic [3:0] expected_sibling = 'x;
    logic [3:0] expected_delayed = 'x;
    integer sample;
    integer checks = 0;

    always #5 clk = ~clk;

    spade_generate dut (
        .clk_i(clk), .rst_n_i(rst_n), .en_i(en), .a_i(a), .b_i(b),
        .output__(translated)
    );
    reference_spade_generate reference_dut (
        .clk(clk), .rst_n(rst_n), .en(en), .a(a), .b(b),
        .direct(reference_value[19:16]), .local_q(reference_value[15:12]),
        .sibling_q(reference_value[11:8]), .delayed(reference_value[7:4]),
        .outer_value(reference_value[3:0])
    );

    task automatic tick;
        @(posedge clk);
        if (!rst_n) begin
            expected_local = ENABLE ? 4'd0 : 4'd15;
            expected_sibling = 4'd0;
            expected_delayed = 4'd0;
        end else if (en) begin
            expected_delayed = expected_sibling;
            expected_local = direct_value;
            expected_sibling = ~a;
        end
        #1;
        if (translated !== reference_value)
            $fatal(1, "FAIL: generate branch/scope differs from native RTL at %0d", checks);
        if (translated !== {direct_value, expected_local, expected_sibling, expected_delayed, a})
            $fatal(1, "FAIL: generate branch/scope differs from independent expectation at %0d", checks);
        checks = checks + 1;
    endtask

    initial begin
        tick();
        for (sample = 0; sample < 1024; sample = sample + 1) begin
            @(negedge clk);
            rst_n = sample % 97 != 0;
            en = sample % 3 != 0;
            a = 4'(sample);
            b = 4'(sample >> 4);
            tick();
        end
        $display("generate ENABLE=%0d: %0d comparisons", ENABLE, checks);
        $display("PASS");
        $finish;
    end
endmodule
