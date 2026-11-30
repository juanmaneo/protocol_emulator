#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Writes Verilog models of the sxlib cells, so the netlist from synth.sh can be simulated
# without the Alliance Verilog library. Each combinational model is the Liberty function of
# its cell, read by the same parser as the genlib. The flop model is written by hand, because
# the Liberty ff group is not parsed here. It is the cell dfflibmap maps the core onto
# (sff1_x4: next_state "i", clocked_on "ck", q = IQ).
#
# Usage: sxlib_models.py <sxlib.lib> <output.v>
import sys

from sxlib_genlib import Parser, cell_gates, read_liberty

FLOP_MODEL = """module sff1_x4 (input ck, input i, output q);
  reg state;
  always @(posedge ck) state <= i;
  assign q = state;
endmodule
"""

OPERATORS = {"and": "&", "or": "|", "xor": "^"}


def verilog_expr(node):
    """Writes a parse tree as a Verilog expression, with every operator parenthesised."""
    kind = node[0]
    if kind == "var":
        return node[1]
    if kind == "not":
        return f"~({verilog_expr(node[1])})"
    return f"({verilog_expr(node[1])} {OPERATORS[kind]} {verilog_expr(node[2])})"


def combinational_model(name, output, function, inputs):
    ports = ", ".join([f"input {pin}" for pin in inputs] + [f"output {output}"])
    expr = verilog_expr(Parser(function).parse())
    return f"module {name} ({ports});\n  assign {output} = {expr};\nendmodule\n"


def main(argv):
    if len(argv) != 3:
        print("usage: sxlib_models.py <sxlib.lib> <output.v>", file=sys.stderr)
        return 2
    text = read_liberty(argv[1])
    models = [
        combinational_model(name, output, function, inputs)
        for name, _area, output, function, inputs in cell_gates(text)
    ]
    with open(argv[2], "w", encoding="utf-8") as target:
        target.write(FLOP_MODEL + "\n" + "\n".join(models))
    print(f"wrote {len(models) + 1} cell models to {argv[2]}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
