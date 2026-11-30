#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Places and routes the sxlib netlist as one Coriolis block. Etesian places the cells, Katana
# routes them, and the core ports are spread along the four sides. Run it in the directory that
# holds protocol_emulator.vst, which place_route.sh prepares. The layout is saved there as
# protocol_emulator_r.*.
import importlib
import sys

from coriolis import CRL, Cfg
from coriolis.Hurricane import DbU
from coriolis.helpers import l
from coriolis.plugins.block.block import Block
from coriolis.plugins.block.configuration import BlockConf, IoPin

# Importing the technology registers the Alliance libraries. Without it, getCell finds no cell.
importlib.import_module("coriolis.technos.symbolic.cmos")

CELL_NAME = "protocol_emulator"
# The 5% default leaves Katana with too little room: it failed to route 7 segments. A 30% margin
# routes every net, at a core of about 3900 L per side.
SPACE_MARGIN = 0.30
# Pins packed at the layer pitch start at the corner, and the pin at a core corner could not be
# routed. One pin every 100 L keeps them off the corners.
PIN_STEP = l(100)


def port(side, name, width=None):
    """One core port, or a vector of `width` ports, on `side`, placed from the side's start."""
    flags = side | IoPin.A_BEGIN
    if width is None:
        return (flags, name, 0, PIN_STEP)
    return (flags, f"{name}({{}})", 0, PIN_STEP, range(width))


PORTS = [
    port(IoPin.WEST, "clk"),
    port(IoPin.WEST, "rst_n"),
    port(IoPin.WEST, "pins_in", 8),
    port(IoPin.WEST, "imem_we"),
    port(IoPin.WEST, "imem_addr", 6),
    port(IoPin.SOUTH, "imem_data", 16),
    port(IoPin.EAST, "pc", 6),
    port(IoPin.EAST, "pins_out", 8),
    port(IoPin.EAST, "trap"),
    port(IoPin.EAST, "trap_pc", 6),
    port(IoPin.NORTH, "trap_word", 16),
]


def report(cell):
    """Prints the core size and the share of it that the logic cells cover.

    Feed cells are left out of the share. Etesian fills every gap in a row with them, so
    counting them would always give 100%.
    """
    feeds = set(Cfg.getParamString("etesian.feedNames").asString().split(","))
    core = cell.getAbutmentBox()
    core_area = DbU.toLambda(core.getWidth()) * DbU.toLambda(core.getHeight())
    logic_count = feed_count = 0
    logic_area = 0.0
    for inst in cell.getInstances():
        master = inst.getMasterCell()
        if master.getName() in feeds:
            feed_count += 1
            continue
        logic_count += 1
        box = master.getAbutmentBox()
        logic_area += DbU.toLambda(box.getWidth()) * DbU.toLambda(box.getHeight())
    print(f"core: {DbU.getValueString(core.getWidth())} x {DbU.getValueString(core.getHeight())}")
    print(f"logic cells: {logic_count}, feed cells: {feed_count}")
    print(f"utilization: {100.0 * logic_area / core_area:.1f}% of the core")


def main():
    framework = CRL.AllianceFramework.get()
    cell = framework.getCell(CELL_NAME, CRL.Catalog.State.Logical)
    if cell is None:
        raise SystemExit(f"{CELL_NAME}.vst is not in the working directory")

    # sxlib defines no latch-up rule, so 0 turns latch-up feed cells off. The parameter is
    # declared as an integer first, because BlockConf otherwise creates it as a string and the
    # read fails.
    Cfg.getParamInt("etesian.latchUpDistance").setInt(0)
    conf = BlockConf(cell, ioPins=PORTS)
    # No spare buffers: the technology sets block.spareSide to 10 DbU, which is too small to
    # build them, and the design has no clock tree yet.
    conf.useSpares = False
    conf.cfg.etesian.spaceMargin = SPACE_MARGIN
    block = Block(conf)
    if not block.doPnR():
        raise SystemExit("place and route did not complete")
    report(cell)
    block.save()
    print(f"saved: {CELL_NAME}_r")


if __name__ == "__main__":
    sys.exit(main())
