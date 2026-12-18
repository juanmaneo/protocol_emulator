# SPDX-License-Identifier: Apache-2.0

# Static guards, not a replacement for PDN/placement or signoff.
# The wrapper uses one 64x16 SRAM and the fixed staged 8x4-tile die.
# Only test_optional_local_pdk_consistency reads an installed PDK.
# Run from the repo root:
# python3 -B -m unittest discover -s test -p test_physical_config.py

import json
import math
import os
import re
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- argv only
import unittest
from copy import deepcopy
from pathlib import Path, PurePosixPath
from typing import Any, cast
from unittest.mock import patch

from scripts.librelane.staged import configure, physical_config

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "tiny_tapeout" / "src"
CONFIG_PATH = (ROOT / "src" / "config.json").resolve(strict=True)
MACRO = "RM_IHPSG13_1P_64x16_c2"
SOURCE_INSTANCE = "brick/data_sram/u_macro"
INSTANCES = ("brick.data_sram.u_macro",)
MACRO_SIZE = (236.8, 64.36)
MACRO_ORIGIN = (60.48, 80.64)
MACRO_HALO = 10
SRAM_REGION = (30, 40, 400, 340)
CORRIDOR = 24
DIE_SIZE = (1724.16, 710.64)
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
SUPPLY_HOOKS = [
    f"^brick[.]data_sram[.]u_macro$ VPWR VGND {pin} VSS!"
    for pin in ("VDD!", "VDDARRAY!")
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
    "RUN_KLAYOUT_DRC": False,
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


def sram(config: Config) -> Config:
    macros = config.get("MACROS")
    assert isinstance(macros, dict), "MACROS must declare the hard SRAM"
    macro = macros.get(MACRO)
    assert isinstance(macro, dict), f"MACROS is missing SRAM {MACRO}"
    assert set(macros) == {MACRO}, "exactly one hard SRAM master is required"
    return cast(Config, macro)


def placements(config: Config) -> Config:
    instances = sram(config).get("instances")
    assert isinstance(instances, dict), "SRAM instances must be explicit"
    missing = set(INSTANCES) - instances.keys()
    unexpected = instances.keys() - set(INSTANCES)
    assert not missing and not unexpected, (
        f"SRAM instance names: missing {sorted(missing)}; "
        f"unexpected {sorted(unexpected)}"
    )
    return cast(Config, instances)


def number(value: object, label: str) -> float:
    assert isinstance(value, (int, float)) and not isinstance(value, bool), (
        f"{label} must be a finite number, got {value!r}"
    )
    assert math.isfinite(value), f"{label} must be finite, got {value!r}"
    return float(value)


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
    assert halo_x == halo_y == MACRO_HALO, "SRAM halo must remain 10 um"
    for name, placement in placements(config).items():
        assert isinstance(placement, dict), f"{name}: missing placement"
        location = placement.get("location")
        assert isinstance(location, list) and len(location) == 2, (
            f"{name}: location must contain two coordinates"
        )
        x, y = (number(value, f"{name}: location") for value in location)
        orientation = placement.get("orientation")
        assert orientation in {"N", "S", "E", "W", "FN", "FS", "FE", "FW"}, (
            f"{name}: invalid orientation {orientation!r}"
        )
        width, height = MACRO_SIZE
        if orientation in {"E", "W", "FE", "FW"}:
            width, height = height, width
        box = (x, y, x + width, y + height)
        assert x >= 0 and y >= 0, f"{name}: outside die: {box}"
        assert box[2] <= DIE_SIZE[0] and box[3] <= DIE_SIZE[1], (
            f"{name}: outside die {DIE_SIZE}: {box}"
        )
        padded = (x - halo_x, y - halo_y, box[2] + halo_x, box[3] + halo_y)
        assert (
            padded[0] >= CORRIDOR
            and padded[1] >= CORRIDOR
            and padded[2] <= DIE_SIZE[0] - CORRIDOR
            and padded[3] <= DIE_SIZE[1] - CORRIDOR
        ), f"{name}: SRAM halo enters the reserved perimeter: {padded}"
        assert all(
            lower <= coordinate <= upper
            for coordinate, lower, upper in zip(
                padded,
                SRAM_REGION[:2] * 2,
                SRAM_REGION[2:] * 2,
                strict=True,
            )
        ), f"{name}: SRAM halo is outside its staged region: {padded}"


def check_macro_target(config: Config) -> None:
    placement = placements(config)[INSTANCES[0]]
    assert placement["location"] == list(MACRO_ORIGIN), (
        "SRAM origin must remain the fixed staged origin"
    )
    assert placement["orientation"] == "N", "SRAM orientation must remain N"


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


def view_paths(config: Config) -> list[tuple[str, str, str]]:
    macro = sram(config)
    result: list[tuple[str, str, str]] = []
    for view, prefix in (
        ("gds", "pdk_dir::"),
        ("lef", "pdk_dir::"),
        ("vh", "dir::"),
    ):
        values = macro.get(view)
        assert isinstance(values, list) and values, (
            f"SRAM {view}: at least one asset is required"
        )
        result.extend((view, prefix, value) for value in values)
    libraries = macro.get("lib")
    assert isinstance(libraries, dict), "SRAM lib: corner mapping is required"
    missing = CORNERS - libraries.keys()
    unexpected = libraries.keys() - CORNERS
    assert not missing and not unexpected, (
        f"SRAM lib: missing corners {sorted(missing)}; "
        f"unexpected corners {sorted(unexpected)}"
    )
    for corner, values in libraries.items():
        assert isinstance(values, list) and values, (
            f"SRAM lib {corner}: at least one asset is required"
        )
        result.extend(
            (f"lib {corner}", "pdk_dir::", value) for value in values
        )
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


def check_source_hierarchy(
    wrapper: str, brick: str, macro_wrapper: str
) -> None:
    for text, module, expected in (
        (wrapper, "br_brick", ["brick"]),
        (brick, "br_sram_macro", ["data_sram"]),
        (brick, "br_efpga", ["fabric"]),
        (macro_wrapper, MACRO, ["u_macro"]),
    ):
        actual = re.findall(
            rf"^\s*{re.escape(module)}\s*"
            r"(?:#\s*\(.*?\)\s*)?([A-Za-z_]\w*)\s*\(",
            without_comments(text),
            flags=re.MULTILINE | re.DOTALL,
        )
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


def check_blackbox(text: str) -> None:
    text = without_comments(text)
    assert re.search(r"\(\*\s*blackbox(?:\s*=\s*1)?\s*\*\)", text), (
        "SRAM vh: missing blackbox attribute"
    )
    assert re.search(rf"\bmodule\s+{re.escape(MACRO)}\s*\(", text), (
        f"SRAM vh: missing module {MACRO}"
    )
    actual = port_signature(text)
    assert actual == PORTS, f"SRAM vh: ports {actual!r}, expected {PORTS!r}"
    assert not re.search(r"\b(assign|always\w*|initial)\b", text), (
        "SRAM vh: must be port-only, not a behavioral SRAM model"
    )


def check_views(config: Config) -> None:
    for label, prefix, value in view_paths(config):
        path = portable_path(value, prefix, f"SRAM {label}")
        if label == "vh":
            asset = SOURCE / path
            assert asset.is_file(), f"SRAM vh: missing asset {asset}"
            check_blackbox(asset.read_text(encoding="utf-8"))
        else:
            extension = ".lib" if label.startswith("lib ") else f".{label}"
            assert path.suffix == extension, (
                f"SRAM {label}: expected a {extension} asset, got {value!r}"
            )
    for view, expected in MACRO_VIEWS.items():
        assert sram(config)[view] == expected, (
            f"SRAM {view}: immutable single-macro view must remain {expected}"
        )
    assert sram(config)["lib"] == LIB_VIEWS, (
        "SRAM lib: immutable single-macro views must retain all three assets"
    )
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
    assert (SOURCE / "pdn_sram.tcl").is_file(), "PDN_CFG: missing pdn_sram.tcl"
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
        "PDN_MACRO_CONNECTIONS must map VDD!, VDDARRAY! and VSS!"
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
        mapped = {pins for regex, pins in connections if regex.fullmatch(name)}
        for pin in ("VDD!", "VDDARRAY!"):
            expected = ("VPWR", "VGND", pin, "VSS!")
            assert expected in mapped, (
                f"PDN_MACRO_CONNECTIONS: dotted OpenDB instance {name!r} "
                f"missing mapping {' '.join(expected)}; "
                f"matched {sorted(mapped)}"
            )
    assert hooks == SUPPLY_HOOKS, (
        "PDN_MACRO_CONNECTIONS must target exactly the single SRAM supplies"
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
    instances = sram(config).get("instances")
    assert isinstance(instances, dict), "SRAM instances must be explicit"
    words = len(instances) * (1 << PORTS["A_ADDR"][1])
    assert words == 64, f"SRAM capacity must remain 64 words, got {words}"


ANTENNA_REROUTE_META = {
    "version": 1,
    "flow": "Classic",
    "substituting_steps": {
        "+OpenROAD.RepairAntennas": "OpenROAD.GlobalRouting",
        "+OpenROAD.ResizerTimingPostGRT": "OpenROAD.GlobalRouting",
        "+OpenROAD.GlobalPlacement": "OpenROAD.PadRing",
    },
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
        "and post-GRT timing repair, and the fences must be dropped "
        "after global placement"
    )
    assert config.get("PAD_CFG") == "dir::pe_drop_regions.tcl", (
        "PAD_CFG must drop the block fences after global placement"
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
    assert (SOURCE / "pe_drop_regions.tcl").is_file(), (
        "PAD_CFG: missing pe_drop_regions.tcl"
    )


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

    def test_canonical_config_and_rtl_aliases(self) -> None:
        self.assertEqual(CONFIG_PATH, SOURCE / "config.json")
        for name, directory in (
            ("tt_um_protocol_emulator.sv", "tiny_tapeout"),
            ("br_brick.sv", "rtl"),
            ("br_sram_macro.sv", "rtl"),
        ):
            with self.subTest(source=name):
                self.assertEqual(
                    (SOURCE / name).resolve(strict=True),
                    ROOT / "systemverilog" / directory / name,
                    "shuttle aliases must use the actual production sources",
                )

    def test_actual_single_macro_source_hierarchy(self) -> None:
        check_source_hierarchy(self.wrapper, self.brick, self.macro_wrapper)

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
    def region_case(self, case: str) -> None:
        tclsh = shutil.which("tclsh")
        self.assertIsNotNone(tclsh, "Tcl is required for wrapper hook tests")
        assert tclsh is not None
        # The fixture validates its closed case list; argv only.
        result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- fixed fixture argv
            [
                tclsh,
                str(
                    ROOT / "scripts/librelane/staged/tb_tt_wrapper_regions.tcl"
                ),
                str(SOURCE / "pdn_region_helpers.tcl"),
                case,
            ],
            capture_output=True,
            text=True,
            check=False,
            timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(f"PASS {case}", result.stdout)

    def test_literal_dotted_wrapper_edge_selectors(self) -> None:
        self.region_case("members")

    def test_edge_fences_preserve_members_and_geometry_policy(self) -> None:
        self.region_case("create")

    def test_pdn_entrypoint_keeps_default_grid_and_edge_fences(self) -> None:
        self.region_case("entrypoint")

    def test_edge_fences_match_staged_plan(self) -> None:
        helper = (SOURCE / "pdn_region_helpers.tcl").read_text(
            encoding="utf-8"
        )
        found = re.search(r"variable rects \[dict create ([^\]]*)\]", helper)
        self.assertIsNotNone(
            found, "pdn_region_helpers.tcl must declare rects"
        )
        assert found is not None
        rects = {
            name: [int(value) for value in rect.split()]
            for name, rect in re.findall(r"(\w+) \{([^}]*)\}", found.group(1))
        }
        plan = json.loads(
            (ROOT / "scripts/librelane/staged/plan.json").read_text(
                encoding="utf-8"
            )
        )
        regions = plan["physical_target"]["regions"]
        self.assertEqual(
            rects,
            {name: regions[name]["rect"] for name in ("efpga", "etpu")},
        )

    def test_macro_inventory_fails_closed(self) -> None:
        for case in (
            "missing-macro",
            "extra-macro",
            "wrong-macro-path",
            "slash-macro-path",
            "wrong-master",
            "soft-macro",
        ):
            with self.subTest(case=case):
                self.region_case(case)

    def test_missing_block_is_not_a_silent_fence_omission(self) -> None:
        for case in ("missing-efpga", "missing-etpu"):
            with self.subTest(case=case):
                self.region_case(case)

    def test_missing_block_stops_before_default_grid(self) -> None:
        self.region_case("entrypoint-missing-etpu")

    def test_no_rows_stops_before_fence_creation(self) -> None:
        self.region_case("no-rows")

    def test_full_region_stops_instead_of_omitting_fence(self) -> None:
        self.region_case("too-full")

    def test_region_outside_core_stops_before_any_fence(self) -> None:
        self.region_case("outside-core")


class PdnSramScriptTests(unittest.TestCase):
    def grid_case(self, case: str) -> None:
        tclsh = shutil.which("tclsh")
        self.assertIsNotNone(tclsh, "Tcl is required for grid script tests")
        assert tclsh is not None
        # The fixture validates its closed case list; argv only.
        result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- fixed fixture argv
            [
                tclsh,
                str(ROOT / "scripts/librelane/staged/tb_tt_pdn_sram.tcl"),
                str(SOURCE / "pdn_sram.tcl"),
                case,
            ],
            capture_output=True,
            text=True,
            check=False,
            timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(f"PASS {case}", result.stdout)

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


class PlacementConfigTests(ConfigTestCase):
    def test_production_config(self) -> None:
        check_config(self.config)

    def test_missing_macros_is_rejected(self) -> None:
        del self.config["MACROS"]
        self.reject(self.config, "MACROS must declare")

    def test_missing_sram_macro_is_rejected(self) -> None:
        del self.config["MACROS"][MACRO]
        self.reject(self.config, "MACROS is missing SRAM")

    def test_each_missing_placement_is_rejected(self) -> None:
        for name in INSTANCES:
            with self.subTest(instance=name):
                config = deepcopy(self.config)
                sram(config)["instances"][name] = {}
                self.reject(config, "location must contain two coordinates")

    def test_each_removed_instance_is_rejected(self) -> None:
        for name in INSTANCES:
            with self.subTest(instance=name):
                config = deepcopy(self.config)
                del sram(config)["instances"][name]
                self.reject(config, "SRAM capacity must remain 64 words")
                with self.assertRaisesRegex(
                    AssertionError, "missing.*data_sram"
                ):
                    placements(config)

    def test_wrong_instance_names_are_rejected(self) -> None:
        for name in INSTANCES:
            for wrong in (
                name.removeprefix("brick."),
                name.replace("data_sram", "fabric.g_bridge[0].bridge.sram"),
                name.replace(".", "/"),
                name.replace("u_macro", "macro"),
            ):
                with self.subTest(instance=name, wrong=wrong):
                    config = deepcopy(self.config)
                    instances = sram(config)["instances"]
                    instances[wrong] = instances.pop(name)
                    self.reject(
                        config, "SRAM instance names: missing.*unexpected"
                    )

    def test_extra_macro_master_is_rejected(self) -> None:
        self.config["MACROS"]["obsolete_fabric_macro"] = deepcopy(
            sram(self.config)
        )
        self.reject(self.config, "exactly one hard SRAM master")

    def test_obsolete_four_sram_contract_is_rejected(self) -> None:
        placement = deepcopy(placements(self.config)[INSTANCES[0]])
        sram(self.config)["instances"] = {
            f"brick/fabric/g_bridge[{index}].bridge/sram/u_macro": deepcopy(
                placement
            )
            for index in range(4)
        }
        self.reject(self.config, "64 words, got 256")

    def test_out_of_die_boxes_are_rejected(self) -> None:
        for location in (
            [-0.01, 100],
            [100, -0.01],
            [DIE_SIZE[0] - MACRO_SIZE[0] + 0.01, 100],
            [100, DIE_SIZE[1] - MACRO_SIZE[1] + 0.01],
        ):
            with self.subTest(location=location):
                config = deepcopy(self.config)
                placements(config)[INSTANCES[0]]["location"] = location
                self.reject(config, "data_sram.*outside die")

    def test_rotated_macro_uses_swapped_dimensions(self) -> None:
        # This fits as N, but extends past the top of the die as E.
        placement = placements(self.config)[INSTANCES[0]]
        placement["location"] = [100, DIE_SIZE[1] - MACRO_SIZE[1]]
        placement["orientation"] = "E"
        self.reject(self.config, "outside die")

    def test_invalid_coordinates_are_rejected(self) -> None:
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
            with self.subTest(location=location):
                config = deepcopy(self.config)
                placements(config)[INSTANCES[0]]["location"] = location
                self.reject(config, "location.*(two coordinates|finite)")

    def test_missing_or_invalid_orientation_is_rejected(self) -> None:
        for orientation in (None, "sideways"):
            with self.subTest(orientation=orientation):
                config = deepcopy(self.config)
                placements(config)[INSTANCES[0]]["orientation"] = orientation
                self.reject(config, "invalid orientation")

    def test_macro_origin_and_orientation_are_fixed(self) -> None:
        for field, value, message in (
            ("location", [100, 100], "fixed staged origin"),
            ("orientation", "S", "orientation must remain N"),
        ):
            with self.subTest(field=field):
                config = deepcopy(self.config)
                placements(config)[INSTANCES[0]][field] = value
                self.reject(config, message)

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
        placement = placements(self.config)[INSTANCES[0]]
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


class MacroViewTests(ConfigTestCase):
    def test_missing_macro_views_are_rejected(self) -> None:
        for view in ("gds", "lef", "vh", "lib"):
            with self.subTest(view=view):
                config = deepcopy(self.config)
                del sram(config)[view]
                self.reject(config, f"SRAM {view}:")

    def test_changed_or_extra_view_assets_are_rejected(self) -> None:
        for view in MACRO_VIEWS:
            for assets in (
                sram(self.config)[view] * 2,
                [sram(self.config)[view][0].replace("::", "::./", 1)],
            ):
                with self.subTest(view=view, assets=assets):
                    config = deepcopy(self.config)
                    sram(config)[view] = assets
                    self.reject(config, "immutable single-macro view")
        for corner in sorted(CORNERS):
            config = deepcopy(self.config)
            sram(config)["lib"][corner][0] = (
                "pdk_dir::libs.ref/sg13cmos5l_sram/lib/wrong_macro.lib"
            )
            with self.subTest(corner=corner):
                self.reject(config, "immutable single-macro views")

    def test_unexpected_liberty_corner_is_rejected(self) -> None:
        sram(self.config)["lib"]["uncharacterized_corner"] = [
            "pdk_dir::libs.ref/sg13cmos5l_sram/lib/wrong.lib"
        ]
        self.reject(self.config, "unexpected corners.*uncharacterized_corner")

    def test_each_missing_liberty_corner_is_rejected(self) -> None:
        for corner in sorted(CORNERS):
            with self.subTest(corner=corner):
                config = deepcopy(self.config)
                del sram(config)["lib"][corner]
                self.reject(config, f"missing corners.*{corner}")

    def test_empty_view_or_corner_is_rejected(self) -> None:
        for view in ("gds", "lef", "vh", *sorted(CORNERS)):
            with self.subTest(view=view):
                config = deepcopy(self.config)
                target = (
                    sram(config)
                    if view in {"gds", "lef", "vh"}
                    else sram(config)["lib"]
                )
                target[view] = []
                self.reject(config, "at least one asset is required")

    def test_nonportable_macro_paths_are_rejected(self) -> None:
        for label, prefix, value in view_paths(self.config):
            suffix = value.removeprefix(prefix)
            for bad in (
                f"/host/{suffix}",
                suffix,
                f"{prefix}/{suffix}",
                f"{prefix}../{suffix}",
                f"{prefix}$PDK_ROOT/{suffix}",
            ):
                with self.subTest(view=label, path=bad):
                    config = deepcopy(self.config)
                    if label.startswith("lib "):
                        sram(config)["lib"][label.removeprefix("lib ")] = [bad]
                    else:
                        sram(config)[label] = [bad]
                    self.reject(config, "portable|nonportable")

    def test_nonportable_pdn_path_is_rejected(self) -> None:
        self.config["PDN_CFG"] = "/host/pdn_regions.tcl"
        self.reject(self.config, "PDN_CFG: use portable dir::")

    def test_missing_vh_asset_is_rejected(self) -> None:
        with patch.object(Path, "is_file", return_value=False):
            self.reject(self.config, "SRAM vh: missing asset")

    def test_blackbox_attribute_and_ports_are_checked(self) -> None:
        text = (
            SOURCE / sram(self.config)["vh"][0].removeprefix("dir::")
        ).read_text(encoding="utf-8")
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
                check_blackbox(bad)


class PdnConfigTests(ConfigTestCase):
    def test_missing_supply_hooks_are_rejected(self) -> None:
        del self.config["PDN_MACRO_CONNECTIONS"]
        self.reject(self.config, "PDN_MACRO_CONNECTIONS must map")

    def test_each_missing_power_mapping_is_rejected(self) -> None:
        for pin in ("VDD!", "VDDARRAY!"):
            with self.subTest(pin=pin):
                config = deepcopy(self.config)
                config["PDN_MACRO_CONNECTIONS"] = [
                    hook
                    for hook in config["PDN_MACRO_CONNECTIONS"]
                    if hook.split()[3] != pin
                ]
                self.reject(config, f"missing mapping VPWR VGND {pin} VSS!")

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
                self.reject(config, "missing mapping VPWR VGND.*VSS!")

    def test_hooks_must_cover_every_sram(self) -> None:
        for omitted in INSTANCES:
            with self.subTest(omitted=omitted):
                config = deepcopy(self.config)
                pattern = (
                    "(?:"
                    + "|".join(
                        re.escape(name)
                        for name in INSTANCES
                        if name != omitted
                    )
                    + ")"
                )
                config["PDN_MACRO_CONNECTIONS"] = [
                    f"{pattern} VPWR VGND {pin} VSS!"
                    for pin in ("VDD!", "VDDARRAY!")
                ]
                self.reject(config, "missing mapping")

    def test_hooks_must_match_dotted_opendb_spelling(self) -> None:
        self.assertEqual(INSTANCES, ("brick.data_sram.u_macro",))
        slash_name = re.escape(SOURCE_INSTANCE)
        self.config["PDN_MACRO_CONNECTIONS"] = [
            f"{slash_name} VPWR VGND {pin} VSS!"
            for pin in ("VDD!", "VDDARRAY!")
        ]
        self.reject(self.config, "dotted OpenDB instance.*missing mapping")

    def test_supply_hooks_match_only_the_literal_wrapper_macro(self) -> None:
        for hook in self.config["PDN_MACRO_CONNECTIONS"]:
            pattern = hook.split()[0]
            self.assertIsNotNone(re.search(pattern, INSTANCES[0]))
            for wrong in (
                SOURCE_INSTANCE,
                "data_sram.u_macro",
                "other.brick.data_sram.u_macro",
                "brick.data_sram.u_macro_extra",
                "brickXdata_sramYu_macro",
                "brick.fabric.g_bridge[0].bridge.sram.u_macro",
            ):
                with self.subTest(pattern=pattern, wrong=wrong):
                    self.assertIsNone(re.search(pattern, wrong))

    def test_supply_hooks_cannot_target_extra_or_obsolete_macros(self) -> None:
        for hooks in (
            [f".* VPWR VGND {pin} VSS!" for pin in ("VDD!", "VDDARRAY!")],
            [*SUPPLY_HOOKS, ".* VPWR VGND VDD! VSS!"],
            [
                f"brick/fabric/g_bridge.*/sram/u_macro VPWR VGND {pin} VSS!"
                for pin in ("VDD!", "VDDARRAY!")
            ],
        ):
            with self.subTest(hooks=hooks):
                config = deepcopy(self.config)
                config["PDN_MACRO_CONNECTIONS"] = hooks
                self.reject(config, "exactly the single SRAM|missing mapping")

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

    def test_stock_grid_hook_is_rejected(self) -> None:
        read_text = Path.read_text
        stock = (
            "source $::env(SCRIPTS_DIR)/openroad/common/pdn_cfg.tcl\n"
            "pe_regions::create\n"
        )

        def hook_text(path: Path, *, encoding: str) -> str:
            if path.name == "pdn_regions.tcl":
                return stock
            return read_text(path, encoding=encoding)

        with patch.object(Path, "read_text", hook_text):
            self.reject(self.config, "pdn_sram.tcl, not the stock")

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
                        "+OpenROAD.RepairAntennas": "OpenROAD.GlobalRouting",
                        "+OpenROAD.ResizerTimingPostGRT": (
                            "OpenROAD.GlobalRouting"
                        ),
                    },
                },
                "fences must be dropped after global placement",
            ),
            ("PAD_CFG", None, "PAD_CFG must drop the block fences"),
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
        self.assertEqual(INSTANCES, (source_path.replace("/", "."),))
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
            self.config["PDN_MACRO_CONNECTIONS"],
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
        for label, prefix, value in view_paths(self.config):
            with self.subTest(view=label):
                relative = portable_path(value, prefix, label)
                if label == "vh":
                    reference = Path(sram(staged)[label][0])
                    self.assertEqual(
                        port_signature(reference.read_text(encoding="utf-8")),
                        PORTS,
                    )
                    self.assertEqual(reference.name, relative.name)
                else:
                    reference_paths = (
                        sram(staged)["lib"][label.removeprefix("lib ")]
                        if label.startswith("lib ")
                        else sram(staged)[label]
                    )
                    self.assertEqual(
                        reference_paths,
                        [str(pdk_root / "ihp-sg13cmos5l" / relative)],
                    )

    def test_exactly_64_sram_words_are_preserved(self) -> None:
        check_capacity(self.config)
        instances = sram(self.config)["instances"]
        instances["extra_sram"] = deepcopy(instances[INSTANCES[0]])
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
        for label, prefix, value in view_paths(self.config):
            if prefix == "pdk_dir::":
                asset = pdk / portable_path(value, prefix, label)
                self.assertTrue(
                    asset.is_file(), f"PDK {label}: missing {asset}"
                )
                resolved[label] = asset
        lef = resolved["lef"].read_text(encoding="utf-8")
        size = re.search(r"\bSIZE\s+([\d.]+)\s+BY\s+([\d.]+)\s*;", lef)
        self.assertIsNotNone(size, "PDK LEF: missing SRAM SIZE")
        assert size is not None
        self.assertEqual(tuple(map(float, size.groups())), MACRO_SIZE)
        expected_pins = set(SUPPLIES)
        for name, (_, width) in PORTS.items():
            expected_pins.update(
                [name]
                if width == 1
                else [f"{name}[{i}]" for i in range(width)]
            )
        self.assertEqual(
            set(re.findall(r"(?m)^\s*PIN\s+(\S+)", lef)),
            expected_pins,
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
