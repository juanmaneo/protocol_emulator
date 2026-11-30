#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Rewrites the Yosys netlist of the core as an Alliance structural VHDL file (.vst), the input
# that Coriolis places and routes. Yosys leaves out the vdd and vss pins that every sxlib cell
# has, so they are added here. Yosys also writes a public net that aliases another as an assign
# statement, which VST does not allow, so each alias is merged into the net it names. Alliance
# reads only plain VHDL identifiers, so every internal net is renamed.
#
# Usage: netlist_to_vst.py <netlist.v> <sxlib cell dir> <output.vst>
import re
import sys
from collections import defaultdict
from pathlib import Path

SUPPLIES = ("vdd", "vss")
IDENT = r"\\\S+|\w+"
MODULE = re.compile(r"^module\s+(\w+)\s*\(.*?\);", re.M | re.S)
DECLARATION = re.compile(rf"^\s*(input|output|wire)\s+(?:\[(\d+):(\d+)\]\s*)?({IDENT})\s*;", re.M)
ASSIGN = re.compile(r"^\s*assign\s+([^=]+?)\s*=\s*([^;]+?)\s*;", re.M)
INSTANCE = re.compile(rf"^\s*(\w+)\s+(?:{IDENT})\s*\((.*?)\);", re.M | re.S)
PIN = re.compile(r"\.(\w+)\s*\(([^()]*)\)")
REF = re.compile(rf"\s*({IDENT})\s*(?:\[(\d+)(?::(\d+))?\])?\s*")
CELL_PIN = re.compile(r"^C\s+(\w+),(\w+),", re.M)


class Nets:
    """Union-find over net bits. An alias and the net it names end up in one class."""

    def __init__(self):
        self.parent = {}

    def find(self, key):
        self.parent.setdefault(key, key)
        root = key
        while self.parent[root] != root:
            root = self.parent[root]
        while self.parent[key] != root:
            self.parent[key], key = root, self.parent[key]
        return root

    def union(self, first, second):
        self.parent[self.find(second)] = self.find(first)


def net_bits(base, width):
    if width is None:
        return [(base, None)]
    return [(base, index) for index in range(width[0], width[1] - 1, -1)]


def expand(text, widths):
    """Returns the net bits named by a reference or a concatenation, most significant first."""
    inner = text.strip()
    if inner.startswith("{"):
        inner = inner[1:-1]
    keys = []
    for part in inner.split(","):
        match = REF.fullmatch(part)
        if match is None:
            sys.exit(f"cannot read the net reference {part.strip()!r}")
        base = match.group(1).removeprefix("\\")
        if base not in widths:
            sys.exit(f"net {base} is used but never declared")
        msb, lsb = match.group(2), match.group(3)
        width = widths[base]
        if msb is None:
            keys.extend(net_bits(base, width))
            continue
        if width is None:
            sys.exit(f"net {base} is a scalar and cannot be indexed")
        high = int(msb)
        low = high if lsb is None else int(lsb)
        keys.extend((base, index) for index in range(high, low - 1, -1))
    return keys


def cell_pins(cell_dir, cell, cache):
    """Returns the pins of an sxlib cell in declaration order, mapped to IN or OUT."""
    if cell not in cache:
        path = cell_dir / f"{cell}.al"
        if not path.is_file():
            sys.exit(f"no Alliance cell {cell} in {cell_dir}")
        pins = {}
        for match in CELL_PIN.finditer(path.read_text()):
            pin, direction = match.groups()
            if direction not in ("IN", "OUT"):
                sys.exit(f"{cell}.{pin} has direction {direction}, which this flow does not map")
            pins[pin] = direction
        cache[cell] = pins
    return cache[cell]


def vst_type(width):
    if width is None:
        return "bit"
    return f"bit_vector({width[0]} downto {width[1]})"


def main(argv):
    if len(argv) != 4:
        sys.exit("usage: netlist_to_vst.py <netlist.v> <sxlib cell dir> <output.vst>")
    netlist, cell_dir, output = Path(argv[1]), Path(argv[2]), Path(argv[3])
    text = netlist.read_text()
    module = MODULE.search(text)
    if module is None:
        sys.exit(f"{netlist}: no module declaration")
    name = module.group(1)
    body = text[module.end() :]

    widths = {}
    ports = {}
    for match in DECLARATION.finditer(body):
        kind, msb, lsb, ident = match.groups()
        base = ident.removeprefix("\\")
        # Yosys declares a port twice, as `input x;` and then `wire x;`, so a wire only has to
        # agree with the width of the port it repeats.
        width = None if msb is None else (int(msb), int(lsb))
        if widths.setdefault(base, width) != width:
            sys.exit(f"net {base} is declared with two widths")
        if kind != "wire" and ports.setdefault(base, kind) != kind:
            sys.exit(f"port {base} is declared as both input and output")
    for supply in SUPPLIES:
        if supply in widths:
            sys.exit(f"the netlist already declares {supply}")
        widths[supply] = None
        ports[supply] = "input"

    cache = {}
    instances = []
    for match in INSTANCE.finditer(body):
        cell, connections = match.groups()
        pins = cell_pins(cell_dir, cell, cache)
        bound = {}
        for pin_match in PIN.finditer(connections):
            pin, net = pin_match.groups()
            if pin not in pins:
                sys.exit(f"cell {cell} has no pin {pin}")
            keys = expand(net, widths)
            if len(keys) != 1:
                sys.exit(f"pin {cell}.{pin} is connected to {len(keys)} nets")
            bound[pin] = keys[0]
        instances.append((cell, bound))

    unconnected = 0
    rows = []
    for cell, bound in instances:
        row = []
        for pin, direction in cache[cell].items():
            if pin in bound:
                key = bound[pin]
            elif pin in SUPPLIES:
                key = (pin, None)
            elif direction == "IN":
                sys.exit(f"input {cell}.{pin} is not connected")
            else:
                key = (f"unconnected_{unconnected}", None)
                widths[key[0]] = None
                unconnected += 1
            row.append((pin, direction, key))
        rows.append((cell, row))

    union = Nets()
    for match in ASSIGN.finditer(body):
        left = expand(match.group(1), widths)
        right = expand(match.group(2), widths)
        if len(left) != len(right):
            sys.exit(f"assign widths differ: {match.group(0).strip()}")
        for first, second in zip(left, right):
            union.union(first, second)

    members = defaultdict(list)
    for base, width in widths.items():
        for key in net_bits(base, width):
            members[union.find(key)].append(key)
    canon = {}
    for keys in members.values():
        # A port is the name of its net, so the port wins over the internal names it aliases.
        # VST has no way to tie two ports together, so such a net is an error, not a choice.
        port_bits = sorted({key for key in keys if key[0] in ports}, key=str)
        if len(port_bits) > 1:
            sys.exit(f"ports {port_bits} are one net")
        representative = min(
            keys, key=lambda k: (k[0] not in ports, k[0], k[1] is not None, k[1] or 0)
        )
        for key in keys:
            canon[key] = representative

    connected = []
    for cell, row in rows:
        ordered = [(pin, canon[key]) for pin, _, key in row]
        connected.append((cell, ordered))

    # An output that the design also reads, such as a register feeding its own next value,
    # stays `out`. Coriolis counts an `inout` port as a second driver of its net, and Katana
    # then cannot route that net.
    modes = {base: "in" if kind == "input" else "out" for base, kind in ports.items()}

    internal = sorted({net for _, ordered in connected for _, net in ordered if net[0] not in ports})
    signal_names = {}
    taken = {port.lower() for port in ports}
    for base, index in internal:
        text_name = base if index is None else f"{base}_{index}"
        candidate = "n_" + re.sub(r"[^0-9a-z]+", "_", text_name.lower()).strip("_")
        unique, suffix = candidate, 1
        while unique in taken:
            suffix += 1
            unique = f"{candidate}_{suffix}"
        taken.add(unique)
        signal_names[(base, index)] = unique

    def vst_name(net):
        base, index = net
        if base in ports:
            return base if index is None else f"{base}({index})"
        return signal_names[net]

    lines = [f"entity {name} is", "   port ("]
    port_lines = []
    for base, kind in ports.items():
        port_lines.append(f"      {base} : {modes[base]:<8}{vst_type(widths[base])}")
    lines.append(";\n".join(port_lines))
    lines += [" );", f"end {name};", "", f"architecture structural of {name} is"]

    for cell in sorted({cell for cell, _ in connected}):
        lines.append(f"Component {cell}")
        lines.append("   port (")
        pin_lines = [
            f"      {pin} : {'in' if direction == 'IN' else 'out':<8}bit"
            for pin, direction in cache[cell].items()
        ]
        lines.append(";\n".join(pin_lines))
        lines += [" );", "end component;", ""]

    for net in internal:
        lines.append(f"signal {signal_names[net]} : bit;")
    lines += ["", "begin", ""]

    for index, (cell, ordered) in enumerate(connected):
        lines.append(f"{cell}_{index} : {cell}")
        lines.append("   port map (")
        lines.append(",\n".join(f"      {pin} => {vst_name(net)}" for pin, net in ordered))
        lines += ["   );", ""]
    lines.append("end structural;")

    output.write_text("\n".join(lines) + "\n")
    print(
        f"{output}: {len(connected)} instances, {len(internal)} signals, "
        f"{len(ports)} ports, {unconnected} unused outputs"
    )


if __name__ == "__main__":
    main(sys.argv)
