# SPDX-License-Identifier: Apache-2.0

# Static guards and macro elaboration checks, not signoff.
# The wrapper places one 64x16 SRAM and eleven hardened blocks (eight
# nibbles, the instruction memory, the eFPGA and the eTPU) on the fixed
# staged 8x4-tile die.
# Only test_optional_local_pdk_consistency reads an installed PDK.
# Macro elaboration tests skip when Verilator is unavailable.
# Run from the repo root:
# python3 -B -m unittest discover -s test -p test_physical_config.py

import itertools
import json
import math
import os
import re
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- argv only
import unittest
from copy import deepcopy
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import Any, cast
from unittest.mock import patch

from scripts.librelane.staged import configure, physical_config

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "tiny_tapeout" / "src"
CONFIG_PATH = (ROOT / "src" / "config.json").resolve(strict=True)
MACRO = "RM_IHPSG13_1P_64x16_c2"
HARDENED = ("pe_nibble", "pe_instruction_memory", "br_efpga", "etpu_single")
MASTERS = (MACRO, *HARDENED)
SOURCE_INSTANCE = "brick/data_sram/u_macro"
SRAM_INSTANCE = "brick.data_sram.u_macro"
# Hardened sizes are the LEF SIZE of each block (see check_lef).
MACRO_SIZES = {
    MACRO: (236.8, 64.36),
    "pe_nibble": (100.8, 230.58),
    "pe_instruction_memory": (270.72, 559.44),
    "br_efpga": (299.52, 260.82),
    "etpu_single": (310.08, 540.54),
}
MACRO_SIZE = MACRO_SIZES[MACRO]
MACRO_ORIGIN = (60.48, 80.64)
MACRO_HALO = 10
SRAM_REGION = (30, 40, 400, 340)
CORRIDOR = 24
DIE_SIZE = (1724.16, 710.64)
ORIENTATIONS = {"N", "S", "E", "W", "FN", "FS", "FE", "FW"}
# pdn_macros.tcl ties block straps that keep their x: R0 (N) or MX (FS).
HARDENED_ORIENTATIONS = {"N", "FS"}
# PDN placement rule of the hardened blocks: x on the Metal2 pitch, with
# x mod 50 inside the window so block straps keep at least 2.8 um from
# the top grid's, and y on the standard-cell row grid.
METAL2_PITCH = 0.48
ROW_HEIGHT = 3.78
STRAP_PITCH = 50
STRAP_WINDOW = (10, 41)
Box = tuple[float, float, float, float]


@dataclass(frozen=True, slots=True)
class Placement:
    master: str
    origin: tuple[float, float]
    orientation: str


def nibble(index: int) -> str:
    return f"brick.cpu.u_core.g_nib[{index}].u_nib"


# Tiny CPUs 0 and 1 on the top row; 3 and 2 below them, mirrored so
# every nibble's pins face the control channel between the rows.
NIBBLE_X = (729.12, 830.88, 936.48, 1038.24)
PLACEMENTS: dict[str, Placement] = {
    SRAM_INSTANCE: Placement(MACRO, MACRO_ORIGIN, "N"),
    **{
        nibble(index): Placement("pe_nibble", (x, 427.14), "N")
        for index, x in enumerate(NIBBLE_X)
    },
    **{
        nibble(7 - index): Placement("pe_nibble", (x, 52.92), "FS")
        for index, x in enumerate(NIBBLE_X)
    },
    "brick.cpu.u_core.u_imem": Placement(
        "pe_instruction_memory", (379.68, 75.6), "N"
    ),
    "brick.fabric": Placement("br_efpga", (60.48, 389.34), "N"),
    "brick.accelerator": Placement("etpu_single", (1370.4, 83.16), "N"),
}
INSTANCES = tuple(PLACEMENTS)
# One instance of each master, for the per-master negative cases.
SAMPLES = (
    SRAM_INSTANCE,
    nibble(4),
    "brick.cpu.u_core.u_imem",
    "brick.fabric",
    "brick.accelerator",
)
CORNERS = {
    "nom_typ_1p20V_25C",
    "nom_fast_1p32V_m40C",
    "nom_slow_1p08V_125C",
}
PORTS = {
    "A_CLK": ("input", 1),
    "A_MEN": ("input", 1),
    "A_WEN": ("input", 1),
    "A_REN": ("input", 1),
    "A_ADDR": ("input", 6),
    "A_DIN": ("input", 16),
    "A_DLY": ("input", 1),
    "A_DOUT": ("output", 16),
}
SUPPLIES = {"VDD!", "VDDARRAY!", "VSS!"}
HARD_SUPPLIES = ("VPWR", "VGND")
MACRO_VIEWS = {
    view: [f"pdk_dir::libs.ref/sg13cmos5l_sram/{view}/{MACRO}.{view}"]
    for view in ("gds", "lef")
}
MACRO_VIEWS["vh"] = [f"dir::{MACRO}.v"]
LIB_VIEWS = {
    corner: [f"pdk_dir::libs.ref/sg13cmos5l_sram/lib/{MACRO}_{suffix}.lib"]
    for corner, suffix in (
        ("nom_typ_1p20V_25C", "typ_1p20V_25C"),
        ("nom_fast_1p32V_m40C", "fast_1p32V_m55C"),
        ("nom_slow_1p08V_125C", "slow_1p08V_125C"),
    )
}
VIEW_SUFFIXES = {"gds": ".gds", "lef": ".lef", "nl": ".nl.v", "pnl": ".pnl.v"}
# Macro supply pin and ground pin tied to VPWR and VGND, per master.
SUPPLY_PINS: dict[str, tuple[tuple[str, str], ...]] = {
    MACRO: (("VDD!", "VSS!"), ("VDDARRAY!", "VSS!")),
    **dict.fromkeys(HARDENED, (HARD_SUPPLIES,)),
}
SUPPLY_HOOKS = [
    *(
        f"^brick[.]data_sram[.]u_macro$ VPWR VGND {pin} VSS!"
        for pin in ("VDD!", "VDDARRAY!")
    ),
    "^brick[.]cpu[.]u_core[.]g_nib.*[.]u_nib$ VPWR VGND VPWR VGND",
    "^brick[.]cpu[.]u_core[.]u_imem$ VPWR VGND VPWR VGND",
    "^brick[.]fabric$ VPWR VGND VPWR VGND",
    "^brick[.]accelerator$ VPWR VGND VPWR VGND",
]
TIMING_GUARDS = {
    "CLOCK_PERIOD": 10.4,
    "CLOCK_UNCERTAINTY_CONSTRAINT": 0.25,
    "PL_RESIZER_HOLD_SLACK_MARGIN": 0.1,
    "PL_RESIZER_SETUP_SLACK_MARGIN": 0.05,
    "GRT_RESIZER_HOLD_SLACK_MARGIN": 0.05,
    "PL_MAX_DISPLACEMENT_X": 500,
    "PL_MAX_DISPLACEMENT_Y": 100,
    "MAX_FANOUT_CONSTRAINT": 8,
}
# LibreLane v2 configs reject legacy integer spellings for these flags.
BOOLEAN_GUARDS = {
    "ERROR_ON_UNMAPPED_CELLS": True,
    "ERROR_ON_SYNTH_CHECKS": True,
    "RUN_CTS": True,
    "RUN_KLAYOUT_XOR": False,
    "RUN_KLAYOUT_DRC": True,
    "RUN_LINTER": True,
    "LINTER_INCLUDE_PDK_MODELS": True,
    "PDN_CORE_RING": False,
    "PDN_MULTILAYER": False,
    "RUN_POST_GRT_RESIZER_TIMING": True,
    "GRT_ALLOW_CONGESTION": True,
    "DESIGN_REPAIR_BUFFER_OUTPUT_PORTS": False,
    "MAGIC_DEF_LABELS": False,
    "MAGIC_WRITE_LEF_PINONLY": True,
}
KLAYOUT_DRC_RUNSET = "pdk_dir::libs.tech/klayout/tech/drc/ihp-sg13cmos5l.drc"
# Keep signal routes off the abstract SRAM view's edges for Magic.
ROUTING_OBSTRUCTIONS = [
    "Metal2 59.78 79.94 60.48 145.7",
    "Metal3 59.78 79.94 60.48 145.7",
    "Metal2 297.28 79.94 297.98 145.7",
    "Metal3 297.28 79.94 297.98 145.7",
    "Metal2 59.78 145.0 297.98 145.7",
    "Metal3 59.78 145.0 297.98 145.7",
    "Metal3 59.78 79.94 297.98 80.64",
    "Metal2 59.78 68.5 297.98 71.2",
]
MAGIC_MAGLEF = "dir::RM_IHPSG13_1P_64x16_c2.mag"
LAYERS_RC = {
    "*": {
        "Metal2": {"res": 0.000517, "cap": 0.00017},
        "Metal3": {"res": 0.000516, "cap": 0.000164},
        "Metal4": {"res": 0.000514, "cap": 0.000165},
    }
}
Config = dict[str, Any]


def label(master: str) -> str:
    return "SRAM" if master == MACRO else master


def opendb_name(name: str) -> str:
    # OpenDB escapes the generate-loop brackets of flattened names.
    return name.replace("[", "\\[").replace("]", "\\]")


def macros(config: Config) -> Config:
    value = config.get("MACROS")
    assert isinstance(value, dict), "MACROS must declare the hard blocks"
    missing = set(MASTERS) - value.keys()
    unexpected = value.keys() - set(MASTERS)
    assert not missing and not unexpected, (
        f"MACROS masters: missing {sorted(missing)}; "
        f"unexpected {sorted(unexpected)}"
    )
    return cast(Config, value)


def macro(config: Config, master: str) -> Config:
    entry = macros(config)[master]
    assert isinstance(entry, dict), f"MACROS {master} must be an object"
    return cast(Config, entry)


def sram(config: Config) -> Config:
    return macro(config, MACRO)


def instances_of(config: Config, master: str) -> Config:
    instances = macro(config, master).get("instances")
    assert isinstance(instances, dict), (
        f"{label(master)} instances must be explicit"
    )
    return cast(Config, instances)


def placements(config: Config) -> Config:
    result: Config = {}
    for master in MASTERS:
        instances = instances_of(config, master)
        expected = {
            name
            for name, placement in PLACEMENTS.items()
            if placement.master == master
        }
        missing = expected - instances.keys()
        unexpected = instances.keys() - expected
        assert not missing and not unexpected, (
            f"{label(master)} instance names: missing {sorted(missing)}; "
            f"unexpected {sorted(unexpected)}"
        )
        result.update(instances)
    return result


def number(value: object, label: str) -> float:
    assert isinstance(value, (int, float)) and not isinstance(value, bool), (
        f"{label} must be a finite number, got {value!r}"
    )
    assert math.isfinite(value), f"{label} must be finite, got {value!r}"
    return float(value)


def instance_box(name: str, placement: object) -> Box:
    assert isinstance(placement, dict), f"{name}: missing placement"
    location = placement.get("location")
    assert isinstance(location, list) and len(location) == 2, (
        f"{name}: location must contain two coordinates"
    )
    x, y = (number(value, f"{name}: location") for value in location)
    orientation = placement.get("orientation")
    assert orientation in ORIENTATIONS, (
        f"{name}: invalid orientation {orientation!r}"
    )
    master = PLACEMENTS[name].master
    assert master == MACRO or orientation in HARDENED_ORIENTATIONS, (
        f"{name}: a hardened block must be N or FS, got {orientation}"
    )
    width, height = MACRO_SIZES[master]
    if orientation in {"E", "W", "FE", "FW"}:
        width, height = height, width
    box = (x, y, x + width, y + height)
    assert x >= 0 and y >= 0, f"{name}: outside die: {box}"
    assert box[2] <= DIE_SIZE[0] and box[3] <= DIE_SIZE[1], (
        f"{name}: outside die {DIE_SIZE}: {box}"
    )
    return box


def pad(box: Box, halo_x: float, halo_y: float) -> Box:
    return (box[0] - halo_x, box[1] - halo_y, box[2] + halo_x, box[3] + halo_y)


def overlaps(first: Box, second: Box) -> bool:
    return (
        first[0] < second[2]
        and second[0] < first[2]
        and first[1] < second[3]
        and second[1] < first[3]
    )


def on_grid(value: float, pitch: float) -> bool:
    steps = value / pitch
    return math.isclose(steps, round(steps), abs_tol=1e-6)


def check_block_grid(name: str, box: Box) -> None:
    x, y = box[:2]
    assert on_grid(x, METAL2_PITCH), (
        f"{name}: x {x} is off the {METAL2_PITCH} um Metal2 pitch"
    )
    offset = round(math.fmod(x, STRAP_PITCH), 6)
    assert STRAP_WINDOW[0] <= offset <= STRAP_WINDOW[1], (
        f"{name}: x mod {STRAP_PITCH} is {offset} um, outside the strap "
        f"window {STRAP_WINDOW}"
    )
    assert on_grid(y, ROW_HEIGHT), (
        f"{name}: y {y} is off the {ROW_HEIGHT} um row grid"
    )


def check_spacing(boxes: dict[str, Box], halo_x: float, halo_y: float) -> None:
    # pdn_sram.tcl reserves the SRAM halo on every layer for its ties.
    sram_halo = pad(boxes[SRAM_INSTANCE], halo_x, halo_y)
    for name, box in boxes.items():
        assert name == SRAM_INSTANCE or not overlaps(box, sram_halo), (
            f"{name}: enters the SRAM halo {sram_halo}"
        )
    # Block straps land on a Metal1 rail past the halo, so blocks
    # stacked in a column leave at least one rail row between halos.
    rail_gap = 2 * halo_y + ROW_HEIGHT
    for (name, box), (other, other_box) in itertools.combinations(
        boxes.items(), 2
    ):
        assert not overlaps(box, other_box), (
            f"{name} overlaps {other}: {box} {other_box}"
        )
        if box[0] < other_box[2] and other_box[0] < box[2]:
            gap = max(other_box[1] - box[3], box[1] - other_box[3])
            assert gap >= rail_gap, (
                f"{name} and {other} are {gap:.2f} um apart, leaving no "
                f"Metal1 rail row between their halos ({rail_gap:.2f} um)"
            )


def check_geometry(config: Config) -> None:
    assert config.get("FP_SIZING") == "absolute", "FP_SIZING must be absolute"
    raw_die = config.get("DIE_AREA")
    assert isinstance(raw_die, list) and len(raw_die) == 4, (
        "DIE_AREA must contain four coordinates"
    )
    die = tuple(number(value, "DIE_AREA") for value in raw_die)
    assert die == (0, 0, *DIE_SIZE), f"DIE_AREA must remain fixed: {die}"
    halo_x = number(config.get("FP_MACRO_HORIZONTAL_HALO"), "horizontal halo")
    halo_y = number(config.get("FP_MACRO_VERTICAL_HALO"), "vertical halo")
    assert halo_x == halo_y == MACRO_HALO, "macro halo must remain 10 um"
    boxes = {
        name: instance_box(name, placement)
        for name, placement in placements(config).items()
    }
    for name, box in boxes.items():
        padded = pad(box, halo_x, halo_y)
        assert (
            padded[0] >= CORRIDOR
            and padded[1] >= CORRIDOR
            and padded[2] <= DIE_SIZE[0] - CORRIDOR
            and padded[3] <= DIE_SIZE[1] - CORRIDOR
        ), f"{name}: halo enters the reserved perimeter: {padded}"
        if name == SRAM_INSTANCE:
            assert all(
                lower <= coordinate <= upper
                for coordinate, lower, upper in zip(
                    padded,
                    SRAM_REGION[:2] * 2,
                    SRAM_REGION[2:] * 2,
                    strict=True,
                )
            ), f"{name}: SRAM halo is outside its staged region: {padded}"
        else:
            check_block_grid(name, box)
    check_spacing(boxes, halo_x, halo_y)


def check_macro_target(config: Config) -> None:
    for name, placement in placements(config).items():
        expected = PLACEMENTS[name]
        assert placement["location"] == list(expected.origin), (
            f"{name}: origin must remain the fixed floorplan origin "
            f"{list(expected.origin)}"
        )
        assert placement["orientation"] == expected.orientation, (
            f"{name}: orientation must remain {expected.orientation}"
        )


def portable_path(value: object, prefix: str, label: str) -> Path:
    assert isinstance(value, str) and value.startswith(prefix), (
        f"{label}: use portable {prefix} paths, got {value!r}"
    )
    suffix = value.removeprefix(prefix)
    path = PurePosixPath(suffix)
    assert (
        suffix
        and not path.is_absolute()
        and ".." not in path.parts
        and not any(character in suffix for character in ("$", "~", "\\", ":"))
    ), f"{label}: unsafe/nonportable path {value!r}"
    return Path(suffix)


def view_kinds(master: str) -> tuple[tuple[str, str], ...]:
    if master == MACRO:
        return (("gds", "pdk_dir::"), ("lef", "pdk_dir::"), ("vh", "dir::"))
    return tuple((view, "dir::") for view in ("gds", "lef", "vh", "nl", "pnl"))


def expected_views(master: str) -> Config:
    if master == MACRO:
        return {**MACRO_VIEWS, "lib": LIB_VIEWS}
    base = f"dir::macros/{master}/{master}"
    return {
        "gds": [f"{base}.gds"],
        "lef": [f"{base}.lef"],
        "vh": [f"{base}.vh"],
        "nl": [f"{base}.nl.v"],
        "pnl": [f"{base}.pnl.v"],
        "lib": {corner: [f"{base}__{corner}.lib"] for corner in CORNERS},
    }


def view_paths(config: Config, master: str) -> list[tuple[str, str, str]]:
    entry = macro(config, master)
    name = label(master)
    kinds = view_kinds(master)
    result: list[tuple[str, str, str]] = []
    for view, prefix in kinds:
        values = entry.get(view)
        assert isinstance(values, list) and values, (
            f"{name} {view}: at least one asset is required"
        )
        result.extend((view, prefix, value) for value in values)
    libraries = entry.get("lib")
    assert isinstance(libraries, dict), (
        f"{name} lib: corner mapping is required"
    )
    missing = CORNERS - libraries.keys()
    unexpected = libraries.keys() - CORNERS
    assert not missing and not unexpected, (
        f"{name} lib: missing corners {sorted(missing)}; "
        f"unexpected corners {sorted(unexpected)}"
    )
    lib_prefix = "pdk_dir::" if master == MACRO else "dir::"
    for corner, values in libraries.items():
        assert isinstance(values, list) and values, (
            f"{name} lib {corner}: at least one asset is required"
        )
        result.extend((f"lib {corner}", lib_prefix, value) for value in values)
    extra = entry.keys() - {view for view, _ in kinds} - {"lib", "instances"}
    assert not extra, f"{name}: unexpected views {sorted(extra)}"
    return result


def without_comments(text: str) -> str:
    return re.sub(r"//[^\n]*|/\*.*?\*/", "", text, flags=re.DOTALL)


def port_signature(text: str) -> dict[str, tuple[str, int]]:
    # Handle the ANSI blackbox and the PDK's non-ANSI declarations.
    declarations = re.findall(
        r"\b(input|output|inout)\s+(?:(?:wire|reg|logic)\s+)?"
        r"(?:\[\s*(\d+)\s*:\s*(\d+)\s*\]\s*)?([A-Za-z_]\w*)",
        without_comments(text),
    )
    return {
        name: (direction, abs(int(msb) - int(lsb)) + 1 if msb else 1)
        for direction, msb, lsb, name in declarations
    }


def port_bits(ports: dict[str, tuple[str, int]]) -> dict[str, str]:
    # Bit-blasted pin names, as LEF and liberty spell bus members.
    return {
        name if width == 1 else f"{name}[{bit}]": direction
        for name, (direction, width) in ports.items()
        for bit in range(width)
    }


def instance_names(text: str, module: str) -> list[str]:
    return re.findall(
        rf"^\s*{re.escape(module)}\b\s*"
        r"(?:#\s*\(.*?\)\s*)?([A-Za-z_]\w*)\s*\(",
        without_comments(text),
        flags=re.MULTILINE | re.DOTALL,
    )


def check_source_hierarchy(
    wrapper: str, brick: str, macro_wrapper: str
) -> None:
    for text, module, expected in (
        (wrapper, "br_brick", ["brick"]),
        (brick, "br_sram_macro", ["data_sram"]),
        (brick, "br_efpga", ["fabric"]),
        (macro_wrapper, MACRO, ["u_macro"]),
    ):
        actual = instance_names(text, module)
        assert actual == expected, (
            f"source hierarchy {module}: expected {expected}, got {actual}"
        )
    assert not re.search(
        r"^\s*(?:br_etpu_grid|br_bridge)\b",
        without_comments(brick),
        flags=re.MULTILINE,
    ), "source hierarchy must not restore the four-bridge fabric"
    assert port_signature(wrapper) == {
        "ui_in": ("input", 8),
        "uo_out": ("output", 8),
        "uio_in": ("input", 8),
        "uio_out": ("output", 8),
        "uio_oe": ("output", 8),
        "ena": ("input", 1),
        "clk": ("input", 1),
        "rst_n": ("input", 1),
    }, "source hierarchy must retain the wrapper's logical ports"
    assert port_signature(macro_wrapper) == {
        "clk": ("input", 1),
        "ce": ("input", 1),
        "we": ("input", 1),
        "addr": ("input", 6),
        "wdata": ("input", 16),
        "rdata": ("output", 16),
    }, "SRAM wrapper ports must remain 64 x 16 bits"
    pins = re.findall(r"\.(A_\w+)\s*\(", without_comments(macro_wrapper))
    assert len(pins) == len(PORTS) and set(pins) == set(PORTS), (
        "SRAM wrapper macro ports must match the port-only view"
    )
    assert re.search(r"\.A_DLY\s*\(\s*1'b1\s*\)", macro_wrapper), (
        "SRAM A_DLY must remain tied high"
    )


def check_block_hierarchy(brick: str, cpu: str, core: str) -> None:
    # The hardened instance names in MACROS follow this RTL hierarchy.
    for text, module, expected in (
        (brick, "pe_cpu32", ["cpu"]),
        (brick, "etpu_single", ["accelerator"]),
        (cpu, "protocol_emulator", ["u_core"]),
        (core, "pe_instruction_memory", ["u_imem"]),
        (core, "pe_nibble", ["u_nib"]),
    ):
        actual = instance_names(text, module)
        assert actual == expected, (
            f"block hierarchy {module}: expected {expected}, got {actual}"
        )
    cpu_body = without_comments(cpu)
    assert re.search(
        r"\blocalparam\s+int\s+SLICES\s*=\s*8\s*;", cpu_body
    ) and re.search(r"\.SLICES\s*\(\s*SLICES\s*\)", cpu_body), (
        "block hierarchy: pe_cpu32 must build eight nibbles"
    )
    assert re.search(
        r"\bbegin\s*:\s*g_nib\s+pe_nibble\s+u_nib\s*\(", without_comments(core)
    ), "block hierarchy: u_nib must be the g_nib generate loop's nibble"


def check_blackbox(text: str, master: str, expected: dict[str, str]) -> None:
    name = label(master)
    body = without_comments(text)
    assert re.search(r"\(\*\s*blackbox(?:\s*=\s*1)?\s*\*\)", body), (
        f"{name} vh: missing blackbox attribute"
    )
    assert re.search(
        rf"\bmodule\s+{re.escape(master)}\s*(?:#\s*\([^;]*?\)\s*)?\(", body
    ), f"{name} vh: missing module {master}"
    actual = port_bits(port_signature(body))
    assert actual == expected, (
        f"{name} vh: ports differ: unexpected "
        f"{sorted(actual.items() - expected.items())}; missing "
        f"{sorted(expected.items() - actual.items())}"
    )
    assert not re.search(r"\b(assign|always\w*|initial)\b", body), (
        f"{name} vh: must be port-only, not a behavioral model"
    )


def check_lef(text: str, master: str) -> dict[str, str]:
    """Check a hardened LEF and return its signal pin directions."""
    assert re.search(rf"(?m)^MACRO\s+{re.escape(master)}\s*$", text), (
        f"{master} lef: missing MACRO {master}"
    )
    assert re.search(r"\bCLASS\s+BLOCK\s*;", text), (
        f"{master} lef: must be CLASS BLOCK"
    )
    size = re.search(r"\bSIZE\s+([\d.]+)\s+BY\s+([\d.]+)\s*;", text)
    actual = tuple(map(float, size.groups())) if size else None
    assert actual == MACRO_SIZES[master], (
        f"{master} lef: SIZE {actual}, expected the floorplan size "
        f"{MACRO_SIZES[master]}"
    )
    pins = {
        pin: direction.lower()
        for pin, direction in re.findall(
            r"(?m)^\s*PIN\s+(\S+)\s+DIRECTION\s+(\w+)\s*;", text
        )
    }
    for supply in HARD_SUPPLIES:
        assert pins.pop(supply, None) == "inout", (
            f"{master} lef: missing supply pin {supply}"
        )
    return pins


def check_netlist(text: str, master: str, view: str) -> None:
    modules = re.findall(r"(?m)^\s*module\s+([A-Za-z_]\w*)", text)
    assert modules == [master], (
        f"{master} {view}: modules {modules}, expected only {master}"
    )


def corner_conditions(corner: str) -> tuple[float, float]:
    found = re.fullmatch(r"nom_[a-z]+_(\d+)p(\d+)V_(m?)(\d+)C", corner)
    assert found is not None, f"unparsed liberty corner {corner}"
    celsius = float(found[4])
    return float(f"{found[1]}.{found[2]}"), -celsius if found[3] else celsius


def check_liberty(text: str, master: str, corner: str) -> None:
    name = f"{master} lib {corner}"
    cells = re.findall(r'(?m)^\s*cell\s*\(\s*"?([^"\s)]+)"?\s*\)', text)
    assert cells == [master], f"{name}: cells {cells}, expected only {master}"
    volts, celsius = corner_conditions(corner)
    for key, expected in (
        ("nom_voltage", volts),
        ("nom_temperature", celsius),
    ):
        found = re.search(rf"(?m)^\s*{key}\s*:\s*(-?[\d.]+)\s*;", text)
        actual = float(found[1]) if found else None
        assert actual == expected, (
            f"{name}: {key} {actual}, expected {expected}"
        )


def check_block_assets(config: Config, master: str) -> None:
    # Kept out of check_config: the netlists and liberty files are MBs.
    entry = macro(config, master)
    for view in ("nl", "pnl"):
        path = SOURCE / portable_path(entry[view][0], "dir::", view)
        check_netlist(path.read_text(encoding="utf-8"), master, view)
    for corner, values in entry["lib"].items():
        path = SOURCE / portable_path(values[0], "dir::", corner)
        check_liberty(path.read_text(encoding="utf-8"), master, corner)


def read_view(config: Config, master: str, view: str) -> str:
    value = macro(config, master)[view][0]
    path = portable_path(value, "dir::", f"{label(master)} {view}")
    return (SOURCE / path).read_text(encoding="utf-8")


def check_macro_views(config: Config, master: str) -> None:
    name = label(master)
    for view, prefix, value in view_paths(config, master):
        path = portable_path(value, prefix, f"{name} {view}")
        if view != "vh":
            extension = (
                ".lib" if view.startswith("lib ") else VIEW_SUFFIXES[view]
            )
            assert path.name.endswith(extension), (
                f"{name} {view}: expected a {extension} asset, got {value!r}"
            )
        if prefix == "dir::":
            asset = SOURCE / path
            assert asset.is_file(), f"{name} {view}: missing asset {asset}"
    entry = macro(config, master)
    for view, expected in expected_views(master).items():
        assert entry[view] == expected, (
            f"{name} {view}: immutable view must remain {expected}"
        )
    vh = read_view(config, master, "vh")
    if master == MACRO:
        check_blackbox(vh, master, port_bits(PORTS))
    else:
        pins = check_lef(read_view(config, master, "lef"), master)
        check_blackbox(vh, master, pins)


def check_views(config: Config) -> None:
    for master in MASTERS:
        check_macro_views(config, master)
    pdn = SOURCE / portable_path(config.get("PDN_CFG"), "dir::", "PDN_CFG")
    assert pdn.is_file(), f"PDN_CFG: missing asset {pdn}"
    assert config["PDN_CFG"] == "dir::pdn_regions.tcl", (
        "PDN_CFG must retain the wrapper's grid hook"
    )
    hook = without_tcl_comments(pdn.read_text(encoding="utf-8"))
    assert "pdn_sram.tcl" in hook and "pdn_cfg.tcl" not in hook, (
        "PDN_CFG must build the grid with pdn_sram.tcl, "
        "not the stock pdn_cfg.tcl"
    )
    assert "pe_regions::members" in hook, (
        "PDN_CFG must check the hard-block inventory first"
    )
    for script in ("pdn_region_helpers.tcl", "pdn_sram.tcl", "pdn_macros.tcl"):
        assert (SOURCE / script).is_file(), f"PDN_CFG: missing {script}"
    maglefs = config.get("MAGIC_DRC_MAGLEFS")
    assert maglefs == [MAGIC_MAGLEF], (
        f"MAGIC_DRC_MAGLEFS must remain [{MAGIC_MAGLEF!r}]"
    )
    maglef = SOURCE / portable_path(maglefs[0], "dir::", "MAGIC_DRC_MAGLEFS")
    assert maglef.is_file(), f"MAGIC_DRC_MAGLEFS: missing asset {maglef}"


def without_tcl_comments(text: str) -> str:
    return re.sub(r"(?m)^\s*#[^\n]*", "", text)


def check_supply_connections(config: Config) -> None:
    hooks = config.get("PDN_MACRO_CONNECTIONS")
    assert isinstance(hooks, list) and hooks, (
        "PDN_MACRO_CONNECTIONS must map every hard-block supply"
    )
    connections = []
    for hook in hooks:
        assert isinstance(hook, str) and len(hook.split()) == 5, (
            "PDN_MACRO_CONNECTIONS: expected regex and four net/pin names: "
            f"{hook!r}"
        )
        pattern, power, ground, power_pin, ground_pin = hook.split()
        try:
            regex = re.compile(pattern)
        except re.error as error:
            message = (
                f"PDN_MACRO_CONNECTIONS: invalid regex {pattern!r}: {error}"
            )
            raise AssertionError(message) from error
        connections.append((regex, (power, ground, power_pin, ground_pin)))
    for name in placements(config):
        expected = {
            ("VPWR", "VGND", pin, ground_pin)
            for pin, ground_pin in SUPPLY_PINS[PLACEMENTS[name].master]
        }
        # The config and the escaped OpenDB spellings must agree.
        for spelling in dict.fromkeys((name, opendb_name(name))):
            mapped = {
                pins
                for regex, pins in connections
                if regex.fullmatch(spelling)
            }
            missing = sorted(expected - mapped)
            unexpected = sorted(mapped - expected)
            assert not missing, (
                f"PDN_MACRO_CONNECTIONS: dotted OpenDB instance {spelling!r} "
                f"missing mapping {' '.join(missing[0])}; "
                f"matched {sorted(mapped)}"
            )
            assert not unexpected, (
                f"PDN_MACRO_CONNECTIONS: dotted OpenDB instance {spelling!r} "
                f"unexpected mapping {' '.join(unexpected[0])}"
            )
    assert hooks == SUPPLY_HOOKS, (
        "PDN_MACRO_CONNECTIONS must target exactly the hard-block supplies"
    )


def check_pdn_grid(config: Config) -> None:
    # pdn_sram.tcl builds the template's Metal4/Metal1 grid; it reads no
    # horizontal strap settings, so stale ones would only mislead.
    assert config.get("PDN_MULTILAYER") is False, (
        "PDN_MULTILAYER must remain the template's single-layer grid"
    )
    for key in ("PDN_HPITCH", "PDN_HWIDTH", "PDN_HOFFSET"):
        assert key not in config, f"{key} is unused by the single-layer grid"
    assert config.get("ERROR_ON_PDN_VIOLATIONS") is True, (
        "ERROR_ON_PDN_VIOLATIONS must remain enabled"
    )
    for key, expected in (("PDN_VPITCH", 50), ("PDN_VWIDTH", 2.1)):
        assert number(config.get(key), key) == expected, (
            f"{key} must retain the template grid value {expected}"
        )


def check_routing(config: Config) -> None:
    assert config.get("ROUTING_OBSTRUCTIONS") == ROUTING_OBSTRUCTIONS, (
        "ROUTING_OBSTRUCTIONS must keep the SRAM edge keep-outs"
    )

    assert config.get("LAYERS_RC") == LAYERS_RC, (
        "LAYERS_RC must remain the values fitted to extracted parasitics"
    )


def check_capacity(config: Config) -> None:
    instances = instances_of(config, MACRO)
    words = len(instances) * (1 << PORTS["A_ADDR"][1])
    assert words == 64, f"SRAM capacity must remain 64 words, got {words}"


ANTENNA_REROUTE_STEPS = {
    "+OpenROAD.RepairAntennas": "OpenROAD.GlobalRouting",
    "+OpenROAD.ResizerTimingPostGRT": "OpenROAD.GlobalRouting",
}
ANTENNA_REROUTE_META = {
    "version": 1,
    "flow": "Classic",
    "substituting_steps": ANTENNA_REROUTE_STEPS,
}


def check_config(config: Config) -> None:
    for key, expected in TIMING_GUARDS.items():
        assert number(config.get(key), key) == expected, (
            f"{key} must remain {expected}"
        )
    assert config.get("CLOCK_PORT") == "clk", "CLOCK_PORT must remain clk"
    assert config.get("SYNTH_HIERARCHY_MODE") == "deferred_flatten", (
        "wrapper hierarchy must use supported deferred_flatten "
        "and dotted paths"
    )
    assert config.get("PL_TARGET_DENSITY_PCT") == 85, (
        "placement density must remain 85 percent"
    )
    assert config.get("RUN_POST_GRT_DESIGN_REPAIR") is True, (
        "post-GRT design repair must remain enabled"
    )
    assert config.get("meta") == ANTENNA_REROUTE_META, (
        "a full global route must follow antenna repair "
        "and post-GRT timing repair, and no other step is substituted"
    )
    assert "PAD_CFG" not in config, (
        "PAD_CFG must stay unset: no block fence is left to drop"
    )
    assert config.get("KLAYOUT_DRC_RUNSET") == KLAYOUT_DRC_RUNSET, (
        "KLAYOUT_DRC_RUNSET must select the foundry DRC deck"
    )
    check_capacity(config)
    check_geometry(config)
    check_macro_target(config)
    check_views(config)
    check_supply_connections(config)
    check_pdn_grid(config)
    check_routing(config)
    for key, boolean in BOOLEAN_GUARDS.items():
        assert config.get(key) is boolean, (
            f"{key} must remain JSON boolean {boolean}"
        )


def run_macro_lint(name: str, override: str) -> tuple[int, str]:
    verilator = shutil.which("verilator")
    assert verilator is not None, "Verilator is required for macro lint"
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- fixed argv
        [
            verilator,
            "--lint-only",
            "-Wall",
            "--Wno-fatal",
            "--top-module",
            name,
            override,
            str(SOURCE / "macros" / name / f"{name}.vh"),
        ],
        capture_output=True,
        text=True,
        check=False,
        timeout=10,
    )
    return result.returncode, result.stdout + result.stderr


def run_fixture(bench: str, script: str, case: str) -> tuple[int, str]:
    tclsh = shutil.which("tclsh")
    assert tclsh is not None, "Tcl is required for the hook fixtures"
    # The fixture validates its closed case list; argv only.
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- fixed fixture argv
        [
            tclsh,
            str(ROOT / "scripts/librelane/staged" / bench),
            str(SOURCE / script),
            case,
        ],
        capture_output=True,
        text=True,
        check=False,
        timeout=10,
    )
    return result.returncode, result.stdout + result.stderr


class ConfigTestCase(unittest.TestCase):
    def setUp(self) -> None:
        self.config = deepcopy(
            json.loads(CONFIG_PATH.read_text(encoding="utf-8"))
        )

    def reject(self, config: Config, message: str) -> None:
        with self.assertRaisesRegex(AssertionError, message):
            check_config(config)


class SourceHierarchyTests(unittest.TestCase):
    def setUp(self) -> None:
        self.wrapper = (SOURCE / "tt_um_protocol_emulator.sv").read_text(
            encoding="utf-8"
        )
        self.brick = (SOURCE / "br_brick.sv").read_text(encoding="utf-8")
        self.macro_wrapper = (SOURCE / "br_sram_macro.sv").read_text(
            encoding="utf-8"
        )
        self.cpu = (SOURCE / "pe_cpu32.sv").read_text(encoding="utf-8")
        self.core = (SOURCE / "protocol_emulator.sv").read_text(
            encoding="utf-8"
        )

    def test_canonical_config_and_rtl_aliases(self) -> None:
        self.assertEqual(CONFIG_PATH, SOURCE / "config.json")
        for name, directory in (
            ("tt_um_protocol_emulator.sv", "tiny_tapeout"),
            ("br_brick.sv", "rtl"),
            ("br_sram_macro.sv", "rtl"),
            ("pe_cpu32.sv", "rtl"),
            ("protocol_emulator.sv", "rtl"),
        ):
            with self.subTest(source=name):
                self.assertEqual(
                    (SOURCE / name).resolve(strict=True),
                    ROOT / "systemverilog" / directory / name,
                    "shuttle aliases must use the actual production sources",
                )

    def test_physical_and_behavioral_source_manifests(self) -> None:
        physical_text = (ROOT / "tiny_tapeout/info.yaml").read_text(
            encoding="utf-8"
        )
        physical = tuple(
            re.findall(
                r'^    - "([A-Za-z0-9_]+[.]sv)"$', physical_text, re.MULTILINE
            )
        )
        behavioral = tuple(
            line
            for line in (ROOT / "tiny_tapeout/behavioral_sources.f")
            .read_text(encoding="utf-8")
            .splitlines()
            if line and not line.startswith("#")
        )
        self.assertEqual(
            physical,
            (
                "pe_pkg.sv",
                "protocol_emulator.sv",
                "pe_cpu32.sv",
                "br_cpu_sram_client.sv",
                "br_efpga_client.sv",
                "br_sram_arbiter.sv",
                "br_sram_macro.sv",
                "br_brick.sv",
                "tt_um_protocol_emulator.sv",
            ),
        )
        self.assertEqual(
            behavioral,
            (
                "pe_pkg.sv",
                "pe_alu_slice.sv",
                "pe_nibble.sv",
                "pe_instruction_memory_bank.sv",
                "pe_instruction_memory.sv",
                "protocol_emulator.sv",
                "pe_cpu32.sv",
                "br_cpu_sram_client.sv",
                "br_efpga.sv",
                "br_efpga_client.sv",
                "br_sram_arbiter.sv",
                "br_sram_macro.sv",
                "etpu.sv",
                "etpu_port.sv",
                "etpu_single.sv",
                "br_brick.sv",
                "tt_um_protocol_emulator.sv",
            ),
        )
        self.assertEqual(
            tuple(name for name in behavioral if name in physical), physical
        )
        self.assertEqual(
            set(behavioral) - set(physical),
            {
                "pe_alu_slice.sv",
                "pe_nibble.sv",
                "pe_instruction_memory_bank.sv",
                "pe_instruction_memory.sv",
                "br_efpga.sv",
                "etpu.sv",
                "etpu_port.sv",
                "etpu_single.sv",
            },
        )
        for name in behavioral:
            with self.subTest(source=name):
                self.assertTrue((SOURCE / name).is_file())
        config = json.loads(CONFIG_PATH.read_text(encoding="utf-8"))
        for name in HARDENED:
            with self.subTest(macro=name):
                self.assertNotIn(f"{name}.sv", physical)
                self.assertEqual(
                    config["MACROS"][name]["vh"],
                    [f"dir::macros/{name}/{name}.vh"],
                )

    def test_macro_parameters_reject_unsupported_overrides(self) -> None:
        cases = {
            "br_efpga": ("N_EXT", "N_LUT", "N_OUT", "N_INT_IN", "N_INT_OUT"),
            "etpu_single": ("ACC_W",),
        }
        for name, parameters in cases.items():
            with self.subTest(macro=name):
                text = (SOURCE / "macros" / name / f"{name}.vh").read_text(
                    encoding="utf-8"
                )
                pattern = r"if \((.*?)\) begin : g_unsupported_config"
                match = re.search(pattern, text, re.DOTALL)
                assert match is not None
                for parameter in parameters:
                    self.assertIn(parameter, match.group(1))
                self.assertIn(
                    f"{name}_unsupported_parameter_override "
                    "u_unsupported_parameter_override ();",
                    text,
                )

    @unittest.skipIf(
        shutil.which("verilator") is None,
        "Verilator is required for macro elaboration checks",
    )
    def test_macro_parameter_override_fails_with_nonfatal_warnings(
        self,
    ) -> None:
        cases = (
            ("br_efpga", "-GN_EXT=7"),
            ("br_efpga", "-GN_LUT=3"),
            ("br_efpga", "-GN_OUT=7"),
            ("br_efpga", "-GN_INT_IN=1"),
            ("br_efpga", "-GN_INT_OUT=2"),
            ("etpu_single", "-GACC_W=16"),
        )
        for name, override in cases:
            with self.subTest(macro=name, override=override):
                returncode, output = run_macro_lint(name, override)
                self.assertNotEqual(
                    returncode,
                    0,
                    "an unsupported macro parameter must fail elaboration "
                    "even when warnings are non-fatal",
                )
                self.assertIn("%Error", output)
                self.assertIn(f"{name}_unsupported_parameter_override", output)

    def test_actual_single_macro_source_hierarchy(self) -> None:
        check_source_hierarchy(self.wrapper, self.brick, self.macro_wrapper)

    def test_hardened_block_instances_follow_rtl_hierarchy(self) -> None:
        check_block_hierarchy(self.brick, self.cpu, self.core)

    def test_host_enabled_wrapper_keeps_default_brick_interface(self) -> None:
        self.assertRegex(
            without_comments(self.wrapper), r"\.SRAM_HOST\s*\(\s*1'b1\s*\)"
        )
        self.assertRegex(
            without_comments(self.brick),
            r"parameter\s+bit\s+SRAM_HOST\s*=\s*1'b0",
        )
        check_source_hierarchy(self.wrapper, self.brick, self.macro_wrapper)

    def test_changed_or_duplicated_hierarchy_is_rejected(self) -> None:
        cases = (
            (
                re.sub(
                    r"\bbrick\s*\(",
                    "other (",
                    without_comments(self.wrapper),
                    count=1,
                ),
                self.brick,
                self.macro_wrapper,
            ),
            (
                self.wrapper,
                re.sub(r"\bdata_sram\s*\(", "other (", self.brick, count=1),
                self.macro_wrapper,
            ),
            (
                self.wrapper + "\nbr_brick extra ();\n",
                self.brick,
                self.macro_wrapper,
            ),
            (
                self.wrapper,
                self.brick + "\nbr_etpu_grid legacy ();\n",
                self.macro_wrapper,
            ),
            (
                self.wrapper,
                self.brick,
                self.macro_wrapper + f"\n{MACRO} extra ();\n",
            ),
        )
        for case, (wrapper, brick, macro_wrapper) in enumerate(cases):
            with (
                self.subTest(case=case),
                self.assertRaisesRegex(AssertionError, "source hierarchy"),
            ):
                check_source_hierarchy(wrapper, brick, macro_wrapper)

    def test_changed_block_hierarchy_is_rejected(self) -> None:
        for brick, cpu, core, message in (
            (
                self.brick.replace(") cpu (", ") other ("),
                self.cpu,
                self.core,
                "pe_cpu32",
            ),
            (
                self.brick.replace(") accelerator (", ") other ("),
                self.cpu,
                self.core,
                "etpu_single",
            ),
            (
                self.brick,
                self.cpu.replace(") u_core (", ") other ("),
                self.core,
                "protocol_emulator",
            ),
            (
                self.brick,
                self.cpu.replace("SLICES = 8;", "SLICES = 4;"),
                self.core,
                "eight nibbles",
            ),
            (
                self.brick,
                self.cpu,
                self.core.replace("u_imem (", "other ("),
                "pe_instruction_memory",
            ),
            (
                self.brick,
                self.cpu,
                self.core.replace("u_nib (", "other ("),
                "pe_nibble",
            ),
            (
                self.brick,
                self.cpu,
                re.sub(r"begin\s*:\s*g_nib\b", "begin : g_slice", self.core),
                "generate loop",
            ),
        ):
            with (
                self.subTest(message=message),
                self.assertRaisesRegex(
                    AssertionError, f"block hierarchy.*{message}"
                ),
            ):
                check_block_hierarchy(brick, cpu, core)

    def test_changed_port_views_or_delay_pin_are_rejected(self) -> None:
        for wrapper, macro_wrapper, message in (
            (
                self.wrapper.replace("uio_oe", "wrong"),
                self.macro_wrapper,
                "logical ports",
            ),
            (
                self.wrapper,
                self.macro_wrapper.replace("[5:0]", "[4:0]"),
                "64 x 16",
            ),
            (
                self.wrapper,
                self.macro_wrapper.replace(".A_REN", ".A_BAD"),
                "macro ports",
            ),
            (
                self.wrapper,
                self.macro_wrapper.replace("1'b1", "1'b0"),
                "A_DLY",
            ),
        ):
            with (
                self.subTest(message=message),
                self.assertRaisesRegex(AssertionError, message),
            ):
                check_source_hierarchy(wrapper, self.brick, macro_wrapper)


class WrapperRegionTests(unittest.TestCase):
    def region_case(self, case: str) -> str:
        code, output = run_fixture(
            "tb_tt_wrapper_regions.tcl", "pdn_region_helpers.tcl", case
        )
        self.assertEqual(code, 0, output)
        self.assertIn(f"PASS {case}", output)
        return output

    def test_inventory_matches_config_macro_instances(self) -> None:
        inventory = {}
        for line in self.region_case("inventory").splitlines():
            if line.startswith("BLOCK "):
                _, block, block_master = line.split()
                inventory[block] = block_master
        config = json.loads(CONFIG_PATH.read_text(encoding="utf-8"))
        self.assertEqual(
            inventory,
            {
                opendb_name(name): master
                for master, entry in config["MACROS"].items()
                for name in entry["instances"]
            },
            "pdn_region_helpers.tcl must list exactly the MACROS instances",
        )

    def test_members_returns_every_hard_block(self) -> None:
        self.region_case("members")

    def test_pdn_entrypoint_checks_inventory_then_builds_grid(self) -> None:
        self.region_case("entrypoint")

    def test_each_missing_block_is_rejected(self) -> None:
        for case in (
            "missing-sram",
            "missing-nibble",
            "missing-imem",
            "missing-efpga",
            "missing-etpu",
        ):
            with self.subTest(case=case):
                self.region_case(case)

    def test_unexpected_or_renamed_block_is_rejected(self) -> None:
        for case in ("extra-macro", "unescaped-nibble", "slash-macro-path"):
            with self.subTest(case=case):
                self.region_case(case)

    def test_wrong_master_or_soft_block_is_rejected(self) -> None:
        for case in ("wrong-master", "soft-macro"):
            with self.subTest(case=case):
                self.region_case(case)

    def test_duplicate_block_is_rejected(self) -> None:
        self.region_case("duplicate")

    def test_missing_block_stops_before_default_grid(self) -> None:
        self.region_case("entrypoint-missing-block")


class PdnSramScriptTests(unittest.TestCase):
    def grid_case(self, case: str) -> None:
        code, output = run_fixture("tb_tt_pdn_sram.tcl", "pdn_sram.tcl", case)
        self.assertEqual(code, 0, output)
        self.assertIn(f"PASS {case}", output)

    def test_template_grid_and_sram_reservations(self) -> None:
        self.grid_case("grid")

    def test_wrong_grid_configuration_stops_before_any_grid(self) -> None:
        for case in ("multilayer", "layers"):
            with self.subTest(case=case):
                self.grid_case(case)

    def test_moved_sram_or_existing_obstruction_stops(self) -> None:
        for case in ("moved-sram", "obstructed"):
            with self.subTest(case=case):
                self.grid_case(case)

    def test_block_cut_fragments_are_dropped_from_exported_pins(self) -> None:
        self.grid_case("export")

    def test_uncut_partial_pin_is_rejected(self) -> None:
        for case in ("uncut-pin", "short-of-halo"):
            with self.subTest(case=case):
                self.grid_case(case)

    def test_export_needs_cut_fragments_and_four_full_pins(self) -> None:
        for case in ("uncut-grid", "few-pins"):
            with self.subTest(case=case):
                self.grid_case(case)

    def test_block_footprints_check_inventory_and_orientation(self) -> None:
        for case in ("block-orientation", "missing-block"):
            with self.subTest(case=case):
                self.grid_case(case)


class PlacementConfigTests(ConfigTestCase):
    def test_production_config(self) -> None:
        check_config(self.config)

    def test_missing_macros_is_rejected(self) -> None:
        del self.config["MACROS"]
        self.reject(self.config, "MACROS must declare")

    def test_each_missing_master_is_rejected(self) -> None:
        for master in MASTERS:
            with self.subTest(master=master):
                config = deepcopy(self.config)
                del config["MACROS"][master]
                self.reject(
                    config, f"MACROS masters: missing \\['{master}'\\]"
                )

    def test_each_missing_placement_is_rejected(self) -> None:
        for name in INSTANCES:
            with self.subTest(instance=name):
                config = deepcopy(self.config)
                instances_of(config, PLACEMENTS[name].master)[name] = {}
                self.reject(config, "location must contain two coordinates")

    def test_each_removed_instance_is_rejected(self) -> None:
        for name in INSTANCES:
            master = PLACEMENTS[name].master
            with self.subTest(instance=name):
                config = deepcopy(self.config)
                del instances_of(config, master)[name]
                self.reject(
                    config,
                    "SRAM capacity must remain 64 words"
                    if master == MACRO
                    else f"{master} instance names: missing",
                )
                with self.assertRaisesRegex(
                    AssertionError, f"missing.*{re.escape(name)}"
                ):
                    placements(config)

    def test_wrong_instance_names_are_rejected(self) -> None:
        for name in INSTANCES:
            master = PLACEMENTS[name].master
            wrongs = {
                name.removeprefix("brick."),
                name.replace(".", "/"),
                opendb_name(name),
                f"{name}_extra",
            } - {name}
            for wrong in sorted(wrongs):
                with self.subTest(instance=name, wrong=wrong):
                    config = deepcopy(self.config)
                    instances = instances_of(config, master)
                    instances[wrong] = instances.pop(name)
                    self.reject(
                        config,
                        f"{label(master)} instance names: missing.*unexpected",
                    )

    def test_extra_macro_master_is_rejected(self) -> None:
        self.config["MACROS"]["obsolete_fabric_macro"] = deepcopy(
            sram(self.config)
        )
        self.reject(self.config, "unexpected \\['obsolete_fabric_macro'\\]")

    def test_obsolete_four_sram_contract_is_rejected(self) -> None:
        placement = deepcopy(placements(self.config)[SRAM_INSTANCE])
        sram(self.config)["instances"] = {
            f"brick/fabric/g_bridge[{index}].bridge/sram/u_macro": deepcopy(
                placement
            )
            for index in range(4)
        }
        self.reject(self.config, "64 words, got 256")

    def test_out_of_die_boxes_are_rejected(self) -> None:
        for name in SAMPLES:
            width, height = MACRO_SIZES[PLACEMENTS[name].master]
            for location in (
                [-0.01, 100],
                [100, -0.01],
                [DIE_SIZE[0] - width + 0.01, 100],
                [100, DIE_SIZE[1] - height + 0.01],
            ):
                with self.subTest(instance=name, location=location):
                    config = deepcopy(self.config)
                    placements(config)[name]["location"] = location
                    placements(config)[name]["orientation"] = "N"
                    self.reject(config, f"{re.escape(name)}: outside die")

    def test_rotated_macro_uses_swapped_dimensions(self) -> None:
        # This fits as N, but extends past the top of the die as E.
        placement = placements(self.config)[SRAM_INSTANCE]
        placement["location"] = [100, DIE_SIZE[1] - MACRO_SIZE[1]]
        placement["orientation"] = "E"
        self.reject(self.config, "outside die")

    def test_invalid_coordinates_are_rejected(self) -> None:
        for name in SAMPLES:
            for location in (
                None,
                [],
                [1],
                [1, 2, 3],
                ["100", 100],
                [True, 100],
                [float("nan"), 100],
                [100, float("inf")],
            ):
                with self.subTest(instance=name, location=location):
                    config = deepcopy(self.config)
                    placements(config)[name]["location"] = location
                    self.reject(config, "location.*(two coordinates|finite)")

    def test_missing_or_invalid_orientation_is_rejected(self) -> None:
        for name in SAMPLES:
            for orientation in (None, "sideways"):
                with self.subTest(instance=name, orientation=orientation):
                    config = deepcopy(self.config)
                    placements(config)[name]["orientation"] = orientation
                    self.reject(config, "invalid orientation")

    def test_macro_origin_and_orientation_are_fixed(self) -> None:
        for name, expected in PLACEMENTS.items():
            x, y = expected.origin
            # One row up stays legal for every block, so only the fixed
            # target rejects it.
            moved = [x, 100] if name == SRAM_INSTANCE else [x, y + ROW_HEIGHT]
            flipped = {"N": "FS", "FS": "N"}[expected.orientation]
            if name == SRAM_INSTANCE:
                flipped = "S"
            for field, value, message in (
                ("location", moved, "origin must remain"),
                ("orientation", flipped, "orientation must remain"),
            ):
                with self.subTest(instance=name, field=field):
                    config = deepcopy(self.config)
                    placements(config)[name][field] = value
                    self.reject(config, f"{re.escape(name)}: {message}")

    def test_die_dimensions_and_sizing_are_fixed(self) -> None:
        for die in (
            [0, 0, DIE_SIZE[0] + 1, DIE_SIZE[1]],
            [0, 0, DIE_SIZE[0], DIE_SIZE[1] + 1],
            [1, 0, *DIE_SIZE],
            [0, 1, *DIE_SIZE],
        ):
            with self.subTest(die=die):
                config = deepcopy(self.config)
                config["DIE_AREA"] = die
                self.reject(config, "DIE_AREA must remain fixed")
        self.config["FP_SIZING"] = "relative"
        self.reject(self.config, "FP_SIZING must be absolute")

    def test_invalid_die_coordinates_are_rejected(self) -> None:
        for die in (None, [], [0, 0, 1], [0, 0, float("inf"), 710.64]):
            with self.subTest(die=die):
                config = deepcopy(self.config)
                config["DIE_AREA"] = die
                self.reject(config, "DIE_AREA.*(four coordinates|finite)")

    def test_macro_halo_is_fixed(self) -> None:
        for key in ("FP_MACRO_HORIZONTAL_HALO", "FP_MACRO_VERTICAL_HALO"):
            for halo in (None, 0, 9, 11):
                with self.subTest(key=key, halo=halo):
                    config = deepcopy(self.config)
                    config[key] = halo
                    self.reject(config, "halo.*(finite number|10 um)")

    def test_halo_geometry_respects_perimeter_and_owner(self) -> None:
        # The halo may touch the fence, not invade its neighbours.
        placement = placements(self.config)[SRAM_INSTANCE]
        placement["location"] = [40, 50]
        check_geometry(self.config)
        for location, message in (
            ([30, 50], "reserved perimeter"),
            ([35, 50], "outside its staged region"),
            ([160, 100], "outside its staged region"),
            ([100, 270], "outside its staged region"),
        ):
            with (
                self.subTest(location=location),
                self.assertRaisesRegex(AssertionError, message),
            ):
                placement["location"] = location
                check_geometry(self.config)


class BlockFloorplanTests(ConfigTestCase):
    def move(self, name: str, x: float, y: float) -> None:
        placements(self.config)[name]["location"] = [x, y]

    def reject_geometry(self, message: str) -> None:
        with self.assertRaisesRegex(AssertionError, message):
            check_geometry(self.config)

    def test_hardened_blocks_keep_strap_preserving_orientations(
        self,
    ) -> None:
        for name in SAMPLES[1:]:
            for orientation in ("S", "FN", "E", "FW"):
                with self.subTest(instance=name, orientation=orientation):
                    config = deepcopy(self.config)
                    placements(config)[name]["orientation"] = orientation
                    self.reject(config, "hardened block must be N or FS")

    def test_block_x_is_on_the_metal2_pitch(self) -> None:
        self.move("brick.accelerator", 1370.4 + 0.24, 83.16)
        self.reject_geometry("accelerator: x .* off the 0.48 um Metal2 pitch")

    def test_block_x_keeps_straps_inside_the_window(self) -> None:
        # 10 is on the Metal2 pitch; 40.72 is the last pitch below 41.
        for x in (1260.0, 1290.72):
            with self.subTest(x=x):
                self.move("brick.accelerator", x, 83.16)
                check_geometry(self.config)
        for x in (1259.52, 1291.2, 1350.24):
            with self.subTest(x=x):
                self.move("brick.accelerator", x, 83.16)
                self.reject_geometry("accelerator: x mod 50 .* strap window")

    def test_block_y_is_on_the_row_grid(self) -> None:
        self.move("brick.cpu.u_core.u_imem", 379.68, 75.6 + ROW_HEIGHT / 2)
        self.reject_geometry("u_imem: y .* off the 3.78 um row grid")

    def test_block_halo_respects_perimeter(self) -> None:
        # The box fits the die, but its halo enters the IO corridor.
        self.move("brick.accelerator", 1390.08, 83.16)
        self.reject_geometry("accelerator: halo enters the reserved perimeter")

    def test_overlapping_blocks_are_rejected(self) -> None:
        self.move(nibble(1), NIBBLE_X[0] + 48, 427.14)
        self.reject_geometry(
            f"{re.escape(nibble(0))} overlaps {re.escape(nibble(1))}"
        )

    def test_stacked_blocks_leave_a_rail_row(self) -> None:
        # The bottom nibble ends at 283.5 um; 302.4 leaves only 18.9 um.
        self.move(nibble(0), NIBBLE_X[0], 302.4)
        self.reject_geometry("leaving no Metal1 rail row")

    def test_no_block_enters_the_sram_halo(self) -> None:
        self.move("brick.fabric", 60.48, 147.42)
        self.reject_geometry("fabric: enters the SRAM halo")


class MacroViewTests(ConfigTestCase):
    def test_missing_macro_views_are_rejected(self) -> None:
        for master in MASTERS:
            for view in (*(kind for kind, _ in view_kinds(master)), "lib"):
                with self.subTest(master=master, view=view):
                    config = deepcopy(self.config)
                    del macro(config, master)[view]
                    self.reject(config, f"{label(master)} {view}:")

    def test_changed_or_extra_view_assets_are_rejected(self) -> None:
        for master in MASTERS:
            entry = macro(self.config, master)
            for view, _ in view_kinds(master):
                for assets in (
                    entry[view] * 2,
                    [entry[view][0].replace("::", "::./", 1)],
                ):
                    with self.subTest(master=master, assets=assets):
                        config = deepcopy(self.config)
                        macro(config, master)[view] = assets
                        self.reject(
                            config, f"{label(master)} {view}: immutable view"
                        )
            with self.subTest(master=master, view="lib"):
                config = deepcopy(self.config)
                libraries = macro(config, master)["lib"]
                typ, fast = "nom_typ_1p20V_25C", "nom_fast_1p32V_m40C"
                libraries[typ], libraries[fast] = (
                    libraries[fast],
                    libraries[typ],
                )
                self.reject(config, f"{label(master)} lib: immutable view")

    def test_unexpected_view_is_rejected(self) -> None:
        for master, view in ((MACRO, "nl"), ("pe_nibble", "spef")):
            with self.subTest(master=master):
                config = deepcopy(self.config)
                macro(config, master)[view] = [f"dir::{master}.{view}"]
                self.reject(config, f"unexpected views \\['{view}'\\]")

    def test_unexpected_liberty_corner_is_rejected(self) -> None:
        for master in MASTERS:
            with self.subTest(master=master):
                config = deepcopy(self.config)
                macro(config, master)["lib"]["uncharacterized_corner"] = [
                    "dir::wrong.lib"
                ]
                self.reject(
                    config, "unexpected corners.*uncharacterized_corner"
                )

    def test_each_missing_liberty_corner_is_rejected(self) -> None:
        for master in MASTERS:
            for corner in sorted(CORNERS):
                with self.subTest(master=master, corner=corner):
                    config = deepcopy(self.config)
                    del macro(config, master)["lib"][corner]
                    self.reject(config, f"missing corners.*{corner}")

    def test_empty_view_or_corner_is_rejected(self) -> None:
        for master in MASTERS:
            views = [kind for kind, _ in view_kinds(master)]
            for view in (*views, *sorted(CORNERS)):
                with self.subTest(master=master, view=view):
                    config = deepcopy(self.config)
                    entry = macro(config, master)
                    target = entry if view in views else entry["lib"]
                    target[view] = []
                    self.reject(config, "at least one asset is required")

    def test_nonportable_macro_paths_are_rejected(self) -> None:
        for master in MASTERS:
            for view, prefix, value in view_paths(self.config, master):
                suffix = value.removeprefix(prefix)
                for bad in (
                    f"/host/{suffix}",
                    suffix,
                    f"{prefix}/{suffix}",
                    f"{prefix}../{suffix}",
                    f"{prefix}$PDK_ROOT/{suffix}",
                ):
                    with self.subTest(master=master, view=view, path=bad):
                        config = deepcopy(self.config)
                        entry = macro(config, master)
                        if view.startswith("lib "):
                            entry["lib"][view.removeprefix("lib ")] = [bad]
                        else:
                            entry[view] = [bad]
                        self.reject(config, "portable|nonportable")

    def test_nonportable_pdn_path_is_rejected(self) -> None:
        self.config["PDN_CFG"] = "/host/pdn_regions.tcl"
        self.reject(self.config, "PDN_CFG: use portable dir::")

    def test_missing_vh_asset_is_rejected(self) -> None:
        with patch.object(Path, "is_file", return_value=False):
            self.reject(self.config, "SRAM vh: missing asset")

    def test_each_missing_hardened_asset_is_rejected(self) -> None:
        is_file = Path.is_file
        for master in HARDENED:
            for view, prefix, value in view_paths(self.config, master):
                asset = SOURCE / portable_path(value, prefix, view)

                def absent(path: Path, asset: Path = asset) -> bool:
                    return path != asset and is_file(path)

                with (
                    self.subTest(master=master, view=view),
                    patch.object(Path, "is_file", absent),
                ):
                    self.reject(self.config, f"{master} {view}: missing asset")

    def test_blackbox_attribute_and_ports_are_checked(self) -> None:
        text = read_view(self.config, MACRO, "vh")
        for bad, message in (
            (text.replace("blackbox", "not_blackbox"), "blackbox attribute"),
            (text.replace(MACRO, "wrong_macro"), "missing module"),
            (text.replace("A_DLY", "WRONG_PORT"), "ports"),
            (re.sub(r"\[\s*5\s*:\s*0\s*\]", "[4:0]", text), "ports"),
            (
                text.replace("endmodule", "assign A_DOUT = 0;\nendmodule"),
                "port-only",
            ),
        ):
            with (
                self.subTest(message=message),
                self.assertRaisesRegex(AssertionError, message),
            ):
                check_blackbox(bad, MACRO, port_bits(PORTS))

    def test_hardened_blackbox_ports_match_lef_pins(self) -> None:
        for master in HARDENED:
            text = read_view(self.config, master, "vh")
            pins = check_lef(read_view(self.config, master, "lef"), master)
            check_blackbox(text, master, pins)
            for bad, expected, message in (
                (text.replace("(* blackbox *)", ""), pins, "blackbox"),
                (
                    text.replace(f"module {master}", "module wrong_block"),
                    pins,
                    "missing module",
                ),
                (text.replace("clk", "clock"), pins, "ports differ"),
                (
                    re.sub(r"\binput(\s+wire\s+)clk\b", r"output\1clk", text),
                    pins,
                    "ports differ",
                ),
                (text, dict(list(pins.items())[1:]), "ports differ"),
                (
                    text.replace("endmodule", "assign x = 0;\nendmodule"),
                    pins,
                    "port-only",
                ),
            ):
                with (
                    self.subTest(master=master, message=message),
                    self.assertRaisesRegex(AssertionError, message),
                ):
                    check_blackbox(bad, master, expected)

    def test_hardened_lef_matches_floorplan(self) -> None:
        for master in HARDENED:
            text = read_view(self.config, master, "lef")
            for bad, message in (
                (
                    text.replace(f"MACRO {master}", "MACRO wrong_block"),
                    "missing MACRO",
                ),
                (
                    text.replace("CLASS BLOCK", "CLASS CORE"),
                    "must be CLASS BLOCK",
                ),
                (re.sub(r"SIZE \S+ BY", "SIZE 1.000 BY", text), "SIZE"),
                (
                    re.sub(r"(PIN VPWR\s+DIRECTION) INOUT", r"\1 INPUT", text),
                    "missing supply pin VPWR",
                ),
                (
                    text.replace("PIN VGND", "PIN VSS"),
                    "missing supply pin VGND",
                ),
            ):
                with (
                    self.subTest(master=master, message=message),
                    self.assertRaisesRegex(
                        AssertionError, f"{master} lef: {message}"
                    ),
                ):
                    check_lef(bad, master)

    def test_hardened_netlists_and_liberty_match_master(self) -> None:
        for master in HARDENED:
            with self.subTest(master=master):
                check_block_assets(self.config, master)

    def test_netlist_with_wrong_or_extra_module_is_rejected(self) -> None:
        text = read_view(self.config, "pe_nibble", "nl")
        for bad in (
            text.replace("module pe_nibble", "module other", 1),
            text + "\nmodule helper ();\nendmodule\n",
        ):
            with (
                self.subTest(bad=bad[-40:]),
                self.assertRaisesRegex(
                    AssertionError, "pe_nibble nl: modules"
                ),
            ):
                check_netlist(bad, "pe_nibble", "nl")

    def test_liberty_with_wrong_cell_or_corner_is_rejected(self) -> None:
        corner = "nom_fast_1p32V_m40C"
        path = macro(self.config, "pe_nibble")["lib"][corner][0]
        text = (SOURCE / portable_path(path, "dir::", corner)).read_text(
            encoding="utf-8"
        )
        check_liberty(text, "pe_nibble", corner)
        for bad, checked, message in (
            (
                text.replace('cell ("pe_nibble")', 'cell ("x")'),
                corner,
                "cells",
            ),
            (
                re.sub(r"(nom_voltage\s*:\s*)1.32", r"\g<1>1.20", text),
                corner,
                "nom_voltage",
            ),
            (
                re.sub(r"(nom_temperature\s*:\s*)-40.0", r"\g<1>25.0", text),
                corner,
                "nom_temperature",
            ),
            (text, "nom_typ_1p20V_25C", "nom_voltage 1.32, expected 1.2"),
        ):
            with (
                self.subTest(message=message),
                self.assertRaisesRegex(AssertionError, message),
            ):
                check_liberty(bad, "pe_nibble", checked)


class PdnConfigTests(ConfigTestCase):
    def test_missing_supply_hooks_are_rejected(self) -> None:
        del self.config["PDN_MACRO_CONNECTIONS"]
        self.reject(self.config, "PDN_MACRO_CONNECTIONS must map")

    def test_each_missing_power_mapping_is_rejected(self) -> None:
        for hook in SUPPLY_HOOKS:
            with self.subTest(hook=hook):
                config = deepcopy(self.config)
                config["PDN_MACRO_CONNECTIONS"] = [
                    other for other in SUPPLY_HOOKS if other != hook
                ]
                mapping = " ".join(hook.split()[1:])
                self.reject(config, re.escape(f"missing mapping {mapping}"))

    def test_wrong_supply_pins_and_nets_are_rejected(self) -> None:
        for old, wrong in (
            ("VSS!", "VSS"),
            ("VDD!", "VDD"),
            ("VDDARRAY!", "VDDARRAY"),
            ("VPWR", "WRONG_POWER"),
            ("VGND", "WRONG_GROUND"),
        ):
            with self.subTest(old=old):
                config = deepcopy(self.config)
                config["PDN_MACRO_CONNECTIONS"] = [
                    hook.replace(old, wrong)
                    for hook in config["PDN_MACRO_CONNECTIONS"]
                ]
                self.reject(config, "missing mapping VPWR VGND")

    def test_hooks_must_cover_every_block(self) -> None:
        def literal(name: str) -> str:
            # Matches both the config and the escaped OpenDB spelling.
            return (
                re.escape(name)
                .replace("\\[", "\\\\?\\[")
                .replace("\\]", "\\\\?\\]")
            )

        for omitted in INSTANCES:
            with self.subTest(omitted=omitted):
                config = deepcopy(self.config)
                config["PDN_MACRO_CONNECTIONS"] = [
                    f"^{literal(name)}$ VPWR VGND {pin} {ground}"
                    for name in INSTANCES
                    if name != omitted
                    for pin, ground in SUPPLY_PINS[PLACEMENTS[name].master]
                ]
                self.reject(
                    config, f"{re.escape(repr(omitted))} missing mapping"
                )

    def test_hooks_must_match_dotted_opendb_spelling(self) -> None:
        self.config["PDN_MACRO_CONNECTIONS"] = [
            hook.replace("[.]", "/") for hook in SUPPLY_HOOKS
        ]
        self.reject(self.config, "dotted OpenDB instance.*missing mapping")

    def test_nibble_hook_must_match_escaped_opendb_names(self) -> None:
        # OpenDB spells the flattened nibbles with escaped brackets.
        self.config["PDN_MACRO_CONNECTIONS"] = [
            hook.replace("g_nib.*", "g_nib\\[[0-7]\\]")
            for hook in SUPPLY_HOOKS
        ]
        self.reject(
            self.config,
            f"{re.escape(repr(opendb_name(nibble(0))))} missing mapping",
        )

    def test_supply_hooks_match_only_the_literal_wrapper_blocks(
        self,
    ) -> None:
        for hook in self.config["PDN_MACRO_CONNECTIONS"]:
            pattern = hook.split()[0]
            matched = {name for name in INSTANCES if re.search(pattern, name)}
            masters = {PLACEMENTS[name].master for name in matched}
            with self.subTest(pattern=pattern):
                self.assertEqual(len(masters), 1, f"{pattern}: {matched}")
                self.assertEqual(
                    matched,
                    {
                        name
                        for name in INSTANCES
                        if PLACEMENTS[name].master in masters
                    },
                )
                for name in matched:
                    self.assertIsNotNone(re.search(pattern, opendb_name(name)))
            for name in INSTANCES:
                for wrong in (
                    name.replace(".", "/"),
                    name.removeprefix("brick."),
                    f"other.{name}",
                    f"{name}_extra",
                    name.replace("brick.", "brickX", 1),
                ):
                    with self.subTest(pattern=pattern, wrong=wrong):
                        self.assertIsNone(re.search(pattern, wrong))

    def test_supply_hooks_cannot_target_extra_or_obsolete_macros(self) -> None:
        for hooks, message in (
            (
                [
                    f".* VPWR VGND {pin} {ground}"
                    for pin, ground in (*SUPPLY_PINS[MACRO], HARD_SUPPLIES)
                ],
                "unexpected mapping",
            ),
            ([*SUPPLY_HOOKS, ".* VPWR VGND VDD! VSS!"], "unexpected mapping"),
            (
                [*SUPPLY_HOOKS[:2], "^brick[.].*$ VPWR VGND VPWR VGND"],
                "unexpected mapping",
            ),
            (
                [hook.replace("[.]", "\\.") for hook in SUPPLY_HOOKS],
                "exactly the hard-block supplies",
            ),
        ):
            with self.subTest(hooks=hooks):
                config = deepcopy(self.config)
                config["PDN_MACRO_CONNECTIONS"] = hooks
                self.reject(config, message)

    def test_power_failure_gate_cannot_be_disabled(self) -> None:
        for value in (None, False, 0):
            with self.subTest(value=value):
                config = deepcopy(self.config)
                config["ERROR_ON_PDN_VIOLATIONS"] = value
                self.reject(config, "ERROR_ON_PDN_VIOLATIONS")

    def test_characterized_grid_cannot_be_retuned_silently(self) -> None:
        for key, value in (("PDN_VPITCH", 60), ("PDN_VWIDTH", 2.2)):
            with self.subTest(key=key):
                config = deepcopy(self.config)
                config[key] = value
                self.reject(config, f"{key} must retain")

    def test_malformed_hook_regex_is_descriptive(self) -> None:
        self.config["PDN_MACRO_CONNECTIONS"] = ["[ VPWR VGND VDD! VSS!"]
        self.reject(self.config, "PDN_MACRO_CONNECTIONS: invalid regex")

    def test_malformed_hook_fields_are_descriptive(self) -> None:
        self.config["PDN_MACRO_CONNECTIONS"] = [".* VPWR VGND VDD!"]
        self.reject(self.config, "expected regex and four net/pin names")

    def test_multilayer_grid_is_rejected(self) -> None:
        for value in (None, True, 1):
            with self.subTest(value=value):
                config = deepcopy(self.config)
                config["PDN_MULTILAYER"] = value
                self.reject(config, "PDN_MULTILAYER must remain")

    def test_stale_horizontal_grid_settings_are_rejected(self) -> None:
        for key, value in (
            ("PDN_HPITCH", 20),
            ("PDN_HWIDTH", 2),
            ("PDN_HOFFSET", 10),
        ):
            with self.subTest(key=key):
                config = deepcopy(self.config)
                config[key] = value
                self.reject(config, f"{key} is unused")

    def hook_text_is(self, text: str, message: str) -> None:
        read_text = Path.read_text

        def hook_text(path: Path, *, encoding: str) -> str:
            if path.name == "pdn_regions.tcl":
                return text
            return read_text(path, encoding=encoding)

        with patch.object(Path, "read_text", hook_text):
            self.reject(self.config, message)

    def test_stock_grid_hook_is_rejected(self) -> None:
        self.hook_text_is(
            "source $::env(SCRIPTS_DIR)/openroad/common/pdn_cfg.tcl\n"
            "pe_regions::members\n",
            "pdn_sram.tcl, not the stock",
        )

    def test_grid_hook_must_check_the_inventory(self) -> None:
        self.hook_text_is(
            "# pe_regions::members\n"
            "source [file join [file dirname [info script]] pdn_sram.tcl]\n",
            "hard-block inventory",
        )

    def test_sram_magic_view_is_required(self) -> None:
        for value in (
            None,
            [],
            ["dir::other.mag"],
            [MAGIC_MAGLEF, MAGIC_MAGLEF],
        ):
            with self.subTest(value=value):
                config = deepcopy(self.config)
                config["MAGIC_DRC_MAGLEFS"] = value
                self.reject(config, "MAGIC_DRC_MAGLEFS must remain")

    def test_sram_edge_keepouts_and_wire_rc_are_preserved(self) -> None:
        for key, value, message in (
            ("ROUTING_OBSTRUCTIONS", None, "ROUTING_OBSTRUCTIONS"),
            (
                "ROUTING_OBSTRUCTIONS",
                ROUTING_OBSTRUCTIONS[:-1],
                "ROUTING_OBSTRUCTIONS",
            ),
            ("LAYERS_RC", None, "LAYERS_RC"),
            ("LAYERS_RC", {"*": {}}, "LAYERS_RC"),
        ):
            with self.subTest(key=key, value=value):
                config = deepcopy(self.config)
                config[key] = value
                self.reject(config, message)


class ProductionContractTests(ConfigTestCase):
    def test_strict_boolean_types_and_values_are_preserved(self) -> None:
        for key, expected in BOOLEAN_GUARDS.items():
            for replacement in (None, 0, 1, "0", "1", not expected):
                with self.subTest(key=key, replacement=replacement):
                    config = deepcopy(self.config)
                    config[key] = replacement
                    self.reject(config, key)

    def test_klayout_drc_runset_is_preserved(self) -> None:
        for replacement in (None, "", 1, "dir::ihp-sg13cmos5l.drc"):
            with self.subTest(replacement=replacement):
                config = deepcopy(self.config)
                config["KLAYOUT_DRC_RUNSET"] = replacement
                self.reject(config, "KLAYOUT_DRC_RUNSET")

    def test_only_supported_deferred_flatten_is_accepted(self) -> None:
        for mode in (None, "keep", "flatten", "deferred-flatten"):
            with self.subTest(mode=mode):
                config = deepcopy(self.config)
                config["SYNTH_HIERARCHY_MODE"] = mode
                self.reject(config, "wrapper hierarchy")

    def test_clock_target_is_preserved(self) -> None:
        self.config["CLOCK_PERIOD"] = 20
        self.reject(self.config, "CLOCK_PERIOD must remain 10.4")

    def test_timing_displacement_and_repair_guards_are_preserved(self) -> None:
        for key, value in TIMING_GUARDS.items():
            for replacement in (None, value + 1):
                with self.subTest(key=key, replacement=replacement):
                    config = deepcopy(self.config)
                    config[key] = replacement
                    self.reject(config, f"{key} must (remain|be a finite)")
        for key, replacement_value, message in (
            ("CLOCK_PORT", "other", "CLOCK_PORT"),
            ("SYNTH_HIERARCHY_MODE", "flatten", "wrapper hierarchy"),
            ("PL_TARGET_DENSITY_PCT", 86, "placement density"),
            ("RUN_POST_GRT_DESIGN_REPAIR", False, "post-GRT design repair"),
            ("meta", None, "full global route must follow antenna repair"),
            (
                "meta",
                {"version": 1, "flow": "Classic"},
                "full global route must follow antenna repair",
            ),
            (
                "meta",
                {
                    "version": 1,
                    "flow": "Classic",
                    "substituting_steps": {
                        "+OpenROAD.RepairAntennas": "OpenROAD.GlobalRouting"
                    },
                },
                "post-GRT timing repair",
            ),
            (
                "meta",
                {
                    **ANTENNA_REROUTE_META,
                    "substituting_steps": {
                        **ANTENNA_REROUTE_STEPS,
                        "+OpenROAD.GlobalPlacement": "OpenROAD.PadRing",
                    },
                },
                "no other step is substituted",
            ),
            ("PAD_CFG", "dir::pe_drop_regions.tcl", "PAD_CFG must stay unset"),
        ):
            with self.subTest(key=key):
                config = deepcopy(self.config)
                config[key] = replacement_value
                self.reject(config, message)

    def test_macro_geometry_and_power_match_current_staged_target(
        self,
    ) -> None:
        target = physical_config.load_target(
            ROOT, physical_config.Variant.STANDALONE
        )
        source_path = f"brick/{target.plan['sram_instance']}"
        self.assertEqual(source_path, SOURCE_INSTANCE)
        self.assertEqual(SRAM_INSTANCE, source_path.replace("/", "."))
        self.assertEqual(target.plan["sram_master"], MACRO)
        self.assertEqual(target.plan["sram_origin"], list(MACRO_ORIGIN))
        self.assertEqual(target.plan["sram_size"], list(MACRO_SIZE))
        self.assertEqual(target.plan["sram_halo_um"], MACRO_HALO)
        self.assertEqual(target.plan["corridor_um"], CORRIDOR)
        self.assertEqual(target.plan["die"], self.config["DIE_AREA"])
        self.assertEqual(
            target.plan["clock_period_ns"], self.config["CLOCK_PERIOD"]
        )
        self.assertEqual(target.plan["max_region_utilization"], 0.85)
        regions = cast(Config, target.plan["regions"])
        self.assertEqual(regions["sram"]["rect"], list(SRAM_REGION))
        self.assertEqual(
            [
                hook
                for hook in self.config["PDN_MACRO_CONNECTIONS"]
                if hook.startswith("^brick[.]data_sram[.]")
            ],
            [
                f"^brick[.]{hook.split()[0].replace('[./]', '[.]')}$ "
                + " ".join(hook.split()[1:])
                for hook in cast(
                    list[str], target.plan["pdn_macro_connections"]
                )
            ],
        )

    def test_macro_views_match_staged_public_configuration(self) -> None:
        pdk_root = ROOT / "target" / "uninstalled-contract-pdk"
        staged, _ = configure.make_config(
            root=ROOT,
            pdk_root=pdk_root,
            stage="bridge",
            plan=configure.load_plan(),
        )
        # The staged bridge config carries only the SRAM macro.
        staged_sram = cast(Config, staged["MACROS"][MACRO])
        for view, prefix, value in view_paths(self.config, MACRO):
            with self.subTest(view=view):
                relative = portable_path(value, prefix, view)
                if view == "vh":
                    reference = Path(staged_sram[view][0])
                    self.assertEqual(
                        port_signature(reference.read_text(encoding="utf-8")),
                        PORTS,
                    )
                    self.assertEqual(reference.name, relative.name)
                else:
                    reference_paths = (
                        staged_sram["lib"][view.removeprefix("lib ")]
                        if view.startswith("lib ")
                        else staged_sram[view]
                    )
                    self.assertEqual(
                        reference_paths,
                        [str(pdk_root / "ihp-sg13cmos5l" / relative)],
                    )

    def test_exactly_64_sram_words_are_preserved(self) -> None:
        check_capacity(self.config)
        instances = sram(self.config)["instances"]
        instances["extra_sram"] = deepcopy(instances[SRAM_INSTANCE])
        self.reject(self.config, "SRAM capacity must remain 64 words, got 128")

    def test_core_validation_does_not_probe_pdk_files(self) -> None:
        is_file = Path.is_file
        read_text = Path.read_text

        def local_is_file(path: Path) -> bool:
            self.assertTrue(path.is_relative_to(SOURCE), f"PDK probe: {path}")
            return is_file(path)

        def local_read_text(path: Path, *, encoding: str) -> str:
            self.assertTrue(path.is_relative_to(SOURCE), f"PDK read: {path}")
            return read_text(path, encoding=encoding)

        with (
            patch.object(Path, "is_file", local_is_file),
            patch.object(Path, "read_text", local_read_text),
        ):
            check_config(self.config)

    def test_optional_local_pdk_consistency(self) -> None:
        pdk_root = Path(os.environ.get("PDK_ROOT", ROOT / "target" / "pdk"))
        pdk = pdk_root / "ihp-sg13cmos5l"
        if not pdk.is_dir():
            self.skipTest(
                f"optional local IHP PDK absent at {pdk}; "
                "set PDK_ROOT to its parent to check files and ports"
            )
        resolved = {}
        for view, prefix, value in view_paths(self.config, MACRO):
            if prefix == "pdk_dir::":
                asset = pdk / portable_path(value, prefix, view)
                self.assertTrue(
                    asset.is_file(), f"PDK {view}: missing {asset}"
                )
                resolved[view] = asset
        lef = resolved["lef"].read_text(encoding="utf-8")
        size = re.search(r"\bSIZE\s+([\d.]+)\s+BY\s+([\d.]+)\s*;", lef)
        self.assertIsNotNone(size, "PDK LEF: missing SRAM SIZE")
        assert size is not None
        self.assertEqual(tuple(map(float, size.groups())), MACRO_SIZE)
        self.assertEqual(
            set(re.findall(r"(?m)^\s*PIN\s+(\S+)", lef)),
            SUPPLIES | port_bits(PORTS).keys(),
            "PDK LEF: signal/supply pins differ from the vh contract",
        )
        model = pdk / "libs.ref" / "sg13cmos5l_sram" / "verilog" / f"{MACRO}.v"
        self.assertTrue(model.is_file(), f"PDK Verilog: missing {model}")
        self.assertEqual(
            port_signature(model.read_text(encoding="utf-8")),
            PORTS,
            "PDK Verilog: ports differ from the vh contract",
        )


if __name__ == "__main__":
    unittest.main()
