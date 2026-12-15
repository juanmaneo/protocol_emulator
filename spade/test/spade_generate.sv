// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module spade_generate #(
    parameter bit ENABLE = 1'b1,
    parameter int WIDTH = 4
) (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       en,
    input  logic [3:0] a,
    input  logic [3:0] b,
    output logic [3:0] direct,
    output logic [3:0] local_q,
    output logic [3:0] sibling_q,
    output logic [3:0] delayed,
    output logic [3:0] outer_value
);
    localparam int CAPTURED_WIDTH = WIDTH;
    wire [3:0] temporary = a;
    logic [3:0] saved;

    if (ENABLE) begin : mode
        // Deliberate shadowing tests capture of the parent's constant and signals.
        /* verilator lint_off VARHIDDEN */
        localparam int WIDTH = 2;
        wire [CAPTURED_WIDTH-1:0] temporary = ~b;
        logic [3:0] saved;
        /* verilator lint_on VARHIDDEN */
        if (WIDTH == 2) begin : selected
            assign direct = temporary;
            assign local_q = saved;
        end else begin : inactive
            // A false nested branch must not add a second driver.
            assign direct = a;
        end
        always_ff @(posedge clk) begin
            if (!rst_n) saved <= 4'd0;
            else if (en) saved <= temporary;
        end
    end else begin : mode
        // The alternative branch must have its own independent bindings.
        /* verilator lint_off VARHIDDEN */
        wire [3:0] temporary = a ^ b;
        logic [3:0] saved;
        /* verilator lint_on VARHIDDEN */
        assign direct = temporary;
        assign local_q = saved;
        always_ff @(posedge clk) begin
            if (!rst_n) saved <= 4'd15;
            else if (en) saved <= temporary;
        end
    end

    // This scope deliberately reuses both names independently of mode.
    if (1) begin : sibling
        // Sibling declarations must not alias either the parent or mode.
        /* verilator lint_off VARHIDDEN */
        wire [3:0] temporary = ~a;
        logic [3:0] saved;
        /* verilator lint_on VARHIDDEN */
        always_ff @(posedge clk) begin
            if (!rst_n) saved <= 4'd0;
            else if (en) saved <= temporary;
        end
        assign sibling_q = saved;
    end

    always_ff @(posedge clk) begin
        if (!rst_n) saved <= 4'd0;
        else if (en) saved <= sibling_q;
    end
    assign delayed = saved;
    assign outer_value = temporary;
endmodule
