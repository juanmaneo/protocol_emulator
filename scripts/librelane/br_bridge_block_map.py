#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Colour placed br_bridge standard cells by RTL block as an SVG map.

Yosys flattens the design and renames every cell, but register nets
keep their hierarchical names (`fabric.*`, `g_cpu_cache.cpu_cache.*`,
`arbiter.*`). The drivers of those nets, the SRAM macro and the
top-level pins seed the labels; every other cell takes the label of the
nearest seeded cell through signal nets (clock/reset-like nets with a
large fanout are ignored). The map shows whether the placement kept the
blocks grouped.

Usage: br_bridge_block_map.py <run-dir> <out.svg>
"""

import json
import re
import sys
from collections import Counter, deque
from collections.abc import Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import NamedTuple

BLOCKS = {
    "br_efpga": "#e6550d",
    "br_cache": "#3182bd",
    "br_sram_arbiter": "#31a354",
    "br_bridge": "#756bb1",
    "br_sram_macro": "#636363",
}
MACRO_BLOCK = "br_sram_macro"
UNLABELLED = "unlabelled"
DEFAULT_COLOUR = "#cccccc"
PIN_BLOCK = [
    (
        re.compile(r"^(ext_in|ext_out|cfg_shift|cfg_in|cfg_update)\b"),
        "br_efpga",
    ),
    (re.compile(r"^(req_|rsp_|snoop_)"), "br_sram_arbiter"),
]
NET_BLOCK = [
    (re.compile(r"^fabric\."), "br_efpga"),
    (re.compile(r"^g_cpu_cache\.cpu_cache\."), "br_cache"),
    (re.compile(r"^arbiter\."), "br_sram_arbiter"),
    (re.compile(r"^(arb_|g_cpu_cache\.)"), "br_bridge"),
]
OUTPUT_PINS = {"X", "Y", "Q", "Q_N", "QN"}
MAX_FANOUT = 40
SKIP_CELL = re.compile(r"^(FILLER|TAP|PHY|DECAP|fill|tap)", re.IGNORECASE)

UNITS_RX = re.compile(r"UNITS DISTANCE MICRONS (\d+)")
DIEAREA_RX = re.compile(r"DIEAREA \( (\S+) (\S+) \) \( (\S+) (\S+) \)")
COMPONENTS_RX = re.compile(r"\nCOMPONENTS \d+ ;(.*?)\nEND COMPONENTS", re.S)
COMPONENT_RX = re.compile(
    r"- (\S+) (\S+) .*?\+ (?:PLACED|FIXED) \( (-?\d+) (-?\d+) \) (\S+)"
)
NETS_RX = re.compile(r"\nNETS \d+ ;(.*?)\nEND NETS", re.S)
NET_SPLIT_RX = re.compile(r"\n\s*- ")
NET_MEMBER_RX = re.compile(r"\( (\S+) (\S+) \)")
MACRO_RX = re.compile(r"MACRO (\S+)(.*?)END \1", re.S)
SIZE_RX = re.compile(r"SIZE (\S+) BY (\S+) ;")

ARGC = 3
SCALE = 2.0
LEGEND_WIDTH = 200
LEGEND_BOX_X = 10
LEGEND_TEXT_X = 30
LEGEND_BOX_Y = 20
LEGEND_TEXT_Y = 32
LEGEND_STEP = 25
LEGEND_BOX = 15
LEGEND_FONT = 13


class Cell(NamedTuple):
    """A placed component: LEF master and lower-left corner (um)."""

    master: str
    x: float
    y: float


@dataclass
class BlockStat:
    """Cell count, area and area-weighted centroid sums of a block."""

    cells: int = 0
    area: float = 0.0
    sx: float = 0.0
    sy: float = 0.0


Size = tuple[float, float]
Member = tuple[str, str]
Net = tuple[str, list[Member]]
Drawn = tuple[Cell, Size, str]


class DefFormatError(ValueError):
    """Raised when the DEF file lacks a required section or value."""

    def __init__(self, what: str) -> None:
        """Record which DEF element could not be found."""
        super().__init__(f"DEF file lacks {what}")


def emit(line: str) -> None:
    """Write one line of the report to stdout."""
    sys.stdout.write(f"{line}\n")


def must_match(rx: re.Pattern[str], text: str, what: str) -> re.Match[str]:
    """Return the first match of ``rx`` in ``text`` or raise."""
    m = rx.search(text)
    if m is None:
        raise DefFormatError(what)
    return m


def parse_components(sec: str, units: int) -> dict[str, Cell]:
    """Parse the DEF COMPONENTS section into placed cells by name."""
    return {
        m.group(1).replace("\\", ""): Cell(
            m.group(2), int(m.group(3)) / units, int(m.group(4)) / units
        )
        for m in COMPONENT_RX.finditer(sec)
    }


def parse_nets(sec: str) -> list[Net]:
    """Parse the DEF NETS section into (net, [(cell, pin)]) pairs."""
    nets: list[Net] = []
    for block in NET_SPLIT_RX.split(sec)[1:]:
        name, _, rest = block.strip().partition(" ")
        conn = rest.split("+ ROUTED")[0].split("+ USE")[0]
        members = [
            (a.replace("\\", ""), b) for a, b in NET_MEMBER_RX.findall(conn)
        ]
        nets.append((name.replace("\\", ""), members))
    return nets


def parse_def(path: Path) -> tuple[list[float], dict[str, Cell], list[Net]]:
    """Read a DEF file and return the die area, components and nets."""
    text = path.read_text(encoding="utf-8")
    units = int(must_match(UNITS_RX, text, "UNITS").group(1))
    die = [
        int(v) / units
        for v in must_match(DIEAREA_RX, text, "DIEAREA").groups()
    ]
    comps = parse_components(
        must_match(COMPONENTS_RX, text, "COMPONENTS").group(1), units
    )
    nets = parse_nets(must_match(NETS_RX, text, "NETS").group(1))
    return die, comps, nets


def macro_sizes(lef_paths: Iterable[str]) -> dict[str, Size]:
    """Collect the SIZE of every MACRO defined in the LEF files."""
    sizes: dict[str, Size] = {}
    for path in lef_paths:
        text = Path(path).read_text(encoding="utf-8")
        for m in MACRO_RX.finditer(text):
            size = SIZE_RX.search(m.group(2))
            if size is not None:
                sizes[m.group(1)] = (
                    float(size.group(1)),
                    float(size.group(2)),
                )
    return sizes


def find_def(run: Path) -> Path:
    """Pick the final DEF of a run, or the latest OpenROAD DEF."""
    defs = sorted(run.glob("final/def/*.def")) or sorted(
        run.glob("*-openroad-*/*.def")
    )
    return defs[-1]


def load_resolved(run: Path) -> tuple[list[str], set[str]]:
    """Return the LEF paths and macro names from resolved.json."""
    resolved = json.loads((run / "resolved.json").read_text(encoding="utf-8"))
    lefs: list[str] = list(resolved["CELL_LEFS"])
    macros: dict[str, dict[str, list[str]]] = resolved["MACROS"]
    for macro in macros.values():
        lefs += macro["lef"]
    return lefs, set(macros)


def net_block(name: str) -> str | None:
    """Return the block a hierarchical net name belongs to, if any."""
    return next((b for rx, b in NET_BLOCK if rx.match(name)), None)


def pin_block(pin: str) -> str | None:
    """Return the block a top-level pin name belongs to, if any."""
    return next((b for rx, b in PIN_BLOCK if rx.match(pin)), None)


def seed_labels(
    comps: dict[str, Cell], nets: list[Net], macros: set[str]
) -> dict[str, str]:
    """Label macro instances and the drivers of hierarchical nets."""
    label = {
        name: MACRO_BLOCK
        for name, cell in comps.items()
        if cell.master in macros
    }
    for name, members in nets:
        block = net_block(name)
        if block is None:
            continue
        for c, pin in members:
            if c in comps and pin in OUTPUT_PINS:
                label.setdefault(c, block)
    return label


def connect(
    comps: dict[str, Cell], nets: list[Net], label: dict[str, str]
) -> dict[str, set[str]]:
    """Label cells on top-level pin nets and build cell adjacency."""
    adjacency: dict[str, set[str]] = {}
    for _, members in nets:
        cells = [c for c, _ in members if c != "PIN" and c in comps]
        pins = [p for c, p in members if c == "PIN"]
        if len(cells) > MAX_FANOUT:
            continue
        for pin in pins:
            block = pin_block(pin)
            if block is None:
                continue
            for c in cells:
                label.setdefault(c, block)
        for c in cells:
            adjacency.setdefault(c, set()).update(cells)
    return adjacency


def propagate(label: dict[str, str], adjacency: dict[str, set[str]]) -> None:
    """Flood every seeded label to the nearest unlabelled neighbours."""
    queue = deque(c for c, b in label.items() if b != MACRO_BLOCK)
    while queue:
        c = queue.popleft()
        for n in adjacency.get(c, ()):
            if n not in label and not SKIP_CELL.match(n):
                label[n] = label[c]
                queue.append(n)


def drawn_cells(
    comps: dict[str, Cell], sizes: dict[str, Size], label: dict[str, str]
) -> Iterator[Drawn]:
    """Yield (cell, size, block) for every cell that gets drawn."""
    for name, cell in comps.items():
        if SKIP_CELL.match(name) or cell.master not in sizes:
            continue
        yield cell, sizes[cell.master], label.get(name, UNLABELLED)


def rect_svg(cell: Cell, size: Size, block: str, h: float) -> str:
    """Render one cell as an SVG rectangle (y axis flipped)."""
    cw, ch = size
    colour = BLOCKS.get(block, DEFAULT_COLOUR)
    fill = "none" if block == MACRO_BLOCK else colour
    stroke = colour if fill == "none" else "none"
    return (
        f'<rect x="{cell.x * SCALE:.1f}" y="{h - (cell.y + ch) * SCALE:.1f}" '
        f'width="{cw * SCALE:.1f}" height="{ch * SCALE:.1f}" '
        f'fill="{fill}" stroke="{stroke}"/>'
    )


def legend_svg(w: float) -> Iterator[str]:
    """Yield the legend swatches and labels right of the die."""
    for i, (block, colour) in enumerate(BLOCKS.items()):
        yield (
            f'<rect x="{w + LEGEND_BOX_X:.0f}" '
            f'y="{LEGEND_BOX_Y + LEGEND_STEP * i}" '
            f'width="{LEGEND_BOX}" height="{LEGEND_BOX}" fill="{colour}"/>'
        )
        yield (
            f'<text x="{w + LEGEND_TEXT_X:.0f}" '
            f'y="{LEGEND_TEXT_Y + LEGEND_STEP * i}" '
            f'font-size="{LEGEND_FONT}">{block}</text>'
        )


def write_svg(out: Path, die: list[float], cells: list[Drawn]) -> None:
    """Write the block map SVG for the given drawn cells."""
    w, h = die[2] * SCALE, die[3] * SCALE
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" '
        f'width="{w + LEGEND_WIDTH:.0f}" height="{h:.0f}">',
        f'<rect x="0" y="0" width="{w:.1f}" height="{h:.1f}" '
        f'fill="white" stroke="black"/>',
    ]
    parts.extend(rect_svg(cell, size, block, h) for cell, size, block in cells)
    parts.extend(legend_svg(w))
    parts.append("</svg>")
    out.write_text("\n".join(parts) + "\n", encoding="utf-8")


def block_stats(cells: list[Drawn]) -> dict[str, BlockStat]:
    """Accumulate count, area and centroid sums per block."""
    stats: dict[str, BlockStat] = {}
    for cell, (cw, ch), block in cells:
        s = stats.setdefault(block, BlockStat())
        area = cw * ch
        s.cells += 1
        s.area += area
        s.sx += (cell.x + cw / 2) * area
        s.sy += (cell.y + ch / 2) * area
    return stats


def report(stats: dict[str, BlockStat], counts: Counter[str]) -> None:
    """Print the per-block table and the labelled/unlabelled totals."""
    emit(f"{'block':18} {'cells':>6} {'area_um2':>10} {'centroid_um':>16}")
    for block, s in sorted(stats.items()):
        emit(
            f"{block:18} {s.cells:6d} {s.area:10.0f} "
            f"({s.sx / s.area:6.1f},{s.sy / s.area:6.1f})"
        )
    labelled = sum(v for k, v in counts.items() if k != UNLABELLED)
    emit(f"labelled/unlabelled: {labelled}/{counts[UNLABELLED]}")


def main() -> int:
    """Run the block map for ``sys.argv``: ``<run-dir> <out.svg>``."""
    if len(sys.argv) != ARGC:
        sys.stderr.write(f"{__doc__}\n")
        return 2
    run = Path(sys.argv[1])
    out = Path(sys.argv[2])
    die, comps, nets = parse_def(find_def(run))
    lefs, macros = load_resolved(run)
    sizes = macro_sizes(lefs)

    label = seed_labels(comps, nets, macros)
    adjacency = connect(comps, nets, label)
    propagate(label, adjacency)

    cells = list(drawn_cells(comps, sizes, label))
    write_svg(out, die, cells)
    counts = Counter(
        label.get(n, UNLABELLED) for n in comps if not SKIP_CELL.match(n)
    )
    report(block_stats(cells), counts)
    return 0


if __name__ == "__main__":
    sys.exit(main())
