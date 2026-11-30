#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Writes the combinational cells of the Alliance sxlib Liberty file as an ABC genlib file.
# ABC cannot read sxlib.lib: its Liberty reader rejects the file, and Yosys then reports only
# "Can't open ABC output file". Flip-flops and tri-state cells are left out here, because
# dfflibmap reads flip-flops from the Liberty file itself and the core has no tri-state nets.
#
# Usage: sxlib_genlib.py <sxlib.lib> <output.genlib>
import re
import sys

CELL = re.compile(r"\bcell\s*\(\s*(\w+)\s*\)\s*\{")
PIN = re.compile(r"\bpin\s*\(\s*(\w+)\s*\)\s*\{")
SEQUENTIAL = re.compile(r"\b(ff|latch|statetable)\s*\(|\bthree_state\b")
IDENTIFIER = re.compile(r"[A-Za-z_]\w*")
TOKEN = re.compile(r"\s*([A-Za-z_]\w*|[()*+^'])")


def block(text, open_at):
    """Returns the text between the brace at open_at and its matching close brace."""
    depth = 0
    for index in range(open_at, len(text)):
        if text[index] == "{":
            depth += 1
        elif text[index] == "}":
            depth -= 1
            if depth == 0:
                return text[open_at + 1 : index]
    raise ValueError("unbalanced braces in the Liberty file")


class Parser:
    """Parses a Liberty function such as "(i0' ^ i1)" into a tree.

    Precedence, tightest first: postfix ', *, ^, +. Liberty uses ' for NOT, and the library
    never mixes ^ and + without parentheses, so the exact order of those two does not matter.
    """

    def __init__(self, function):
        self.tokens = []
        position = 0
        text = function.strip()
        while position < len(text):
            match = TOKEN.match(text, position)
            if match is None:
                raise ValueError(f"unexpected text in function {function!r}")
            self.tokens.append(match.group(1))
            position = match.end()
        self.position = 0

    def peek(self):
        return self.tokens[self.position] if self.position < len(self.tokens) else None

    def take(self, expected=None):
        token = self.peek()
        if token is None or (expected is not None and token != expected):
            raise ValueError(f"expected {expected!r}, found {token!r}")
        self.position += 1
        return token

    def parse(self):
        node = self.or_expr()
        if self.peek() is not None:
            raise ValueError(f"unexpected token {self.peek()!r}")
        return node

    def or_expr(self):
        node = self.xor_expr()
        while self.peek() == "+":
            self.take()
            node = ("or", node, self.xor_expr())
        return node

    def xor_expr(self):
        node = self.and_expr()
        while self.peek() == "^":
            self.take()
            node = ("xor", node, self.and_expr())
        return node

    def and_expr(self):
        node = self.not_expr()
        while self.peek() == "*":
            self.take()
            node = ("and", node, self.not_expr())
        return node

    def not_expr(self):
        node = self.primary()
        while self.peek() == "'":
            self.take()
            node = ("not", node)
        return node

    def primary(self):
        if self.peek() == "(":
            self.take("(")
            node = self.or_expr()
            self.take(")")
            return node
        token = self.take()
        if not IDENTIFIER.fullmatch(token):
            raise ValueError(f"expected a pin name, found {token!r}")
        return ("var", token)


def genlib_expr(node):
    """Writes a parse tree in genlib syntax, where ! is NOT, * is AND and + is OR.

    XOR is written as (a*!b)+(!a*b) because the genlib reader is not known to accept ^.
    """
    kind = node[0]
    if kind == "var":
        return node[1]
    if kind == "not":
        return "!" + wrap(node[1])
    left, right = node[1], node[2]
    if kind == "and":
        return f"({genlib_expr(left)}*{genlib_expr(right)})"
    if kind == "or":
        return f"({genlib_expr(left)}+{genlib_expr(right)})"
    a, b = genlib_expr(left), genlib_expr(right)
    return f"(({a})*!({b})+!({a})*({b}))"


def wrap(node):
    text = genlib_expr(node)
    return text if node[0] == "var" else f"({text})"


def cell_gates(text):
    """Yields (name, area, output, function, inputs) for each combinational single-output cell."""
    for match in CELL.finditer(text):
        name = match.group(1)
        body = block(text, match.end() - 1)
        if SEQUENTIAL.search(body):
            continue
        area = re.search(r"\barea\s*:\s*([0-9.]+)", body)
        if area is None:
            raise ValueError(f"cell {name} has no area")
        inputs, outputs = [], []
        for pin in PIN.finditer(body):
            pin_body = block(body, pin.end() - 1)
            direction = re.search(r"\bdirection\s*:\s*(\w+)", pin_body)
            if direction is None:
                raise ValueError(f"pin {pin.group(1)} of {name} has no direction")
            if direction.group(1) == "input":
                inputs.append(pin.group(1))
            else:
                function = re.search(r'\bfunction\s*:\s*"([^"]*)"', pin_body)
                outputs.append((pin.group(1), function.group(1) if function else None))
        if len(outputs) != 1 or outputs[0][1] is None or not inputs:
            continue
        output, function = outputs[0]
        yield name, area.group(1), output, function, inputs


def read_liberty(path):
    """Returns the text of a Liberty file with its C-style comments removed."""
    with open(path, encoding="utf-8") as source:
        return re.sub(r"/\*.*?\*/", "", source.read(), flags=re.DOTALL)


def main(argv):
    if len(argv) != 3:
        print("usage: sxlib_genlib.py <sxlib.lib> <output.genlib>", file=sys.stderr)
        return 2
    text = read_liberty(argv[1])
    # ABC segfaults on a genlib with the sxlib gates alone (found by bisecting a small test
    # design), and a constant gate avoids it. Constants are not sxlib cells, so they must not
    # appear in the mapped netlist: utilization.txt lists the cells, and it has none.
    lines = ["GATE zero_const 1.0 Y=CONST0;", "GATE one_const 1.0 Y=CONST1;"]
    for name, area, output, function, inputs in cell_gates(text):
        tree = Parser(function).parse()
        names = set(IDENTIFIER.findall(function))
        if not names <= set(inputs):
            raise ValueError(f"cell {name} uses pins {sorted(names - set(inputs))} it does not declare")
        lines.append(f"GATE {name} {area} {output}={genlib_expr(tree)};")
        lines.extend(f"PIN {pin} UNKNOWN 1 999 1 0 1 0" for pin in inputs)
    with open(argv[2], "w", encoding="utf-8") as target:
        target.write("\n".join(lines) + "\n")
    print(f"wrote {sum(line.startswith('GATE ') for line in lines)} gates to {argv[2]}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
