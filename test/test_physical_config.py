# SPDX-License-Identifier: Apache-2.0

# Static guards, not a replacement for PDN/placement or signoff.
# Core checks use the spec's SRAM and 8x4-tile die dimensions.
# Only test_optional_local_pdk_consistency reads an installed PDK.
# Run from the repo root:
# python3 -B -m unittest discover -s test -p test_physical_config.py

import json
import math
import os
import re
import unittest
from copy import deepcopy
from itertools import combinations
from pathlib import Path, PurePosixPath
from typing import Any, cast
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "tiny_tapeout" / "src"
CONFIG_PATH = SOURCE / "config.json"
MACRO = "RM_IHPSG13_1P_64x16_c2"
INSTANCES = tuple(
    f"brick/fabric/g_bridge[{index}].bridge/sram/u_macro" for index in range(4)
)
MACRO_SIZE = (236.8, 64.36)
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
Config = dict[str, Any]


def sram(config: Config) -> Config:
    macros = config.get("MACROS")
    assert isinstance(macros, dict), "MACROS must declare the hard SRAM"
    macro = macros.get(MACRO)
    assert isinstance(macro, dict), f"MACROS is missing SRAM {MACRO}"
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
    boxes = {}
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
        boxes[name] = box
    for (left, a), (right, b) in combinations(boxes.items(), 2):
        overlap = max(a[0], b[0]) < min(a[2], b[2]) and max(a[1], b[1]) < min(
            a[3], b[3]
        )
        assert not overlap, f"SRAM overlap: {left} {a} and {right} {b}"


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
    assert not missing, f"SRAM lib: missing corners {sorted(missing)}"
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
    pdn = SOURCE / portable_path(config.get("PDN_CFG"), "dir::", "PDN_CFG")
    assert pdn.is_file(), f"PDN_CFG: missing asset {pdn}"


def instance_spellings(name: str) -> tuple[str, str]:
    # OpenDB retains backslashes around the Yosys generate index.
    return name, name.replace("[", r"\[").replace("]", r"\]")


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
        for spelling, label in zip(
            instance_spellings(name), ("config", "escaped OpenDB"), strict=True
        ):
            mapped = {
                pins
                for regex, pins in connections
                if regex.fullmatch(spelling)
            }
            for pin in ("VDD!", "VDDARRAY!"):
                expected = ("VPWR", "VGND", pin, "VSS!")
                assert expected in mapped, (
                    f"PDN_MACRO_CONNECTIONS: {label} instance {spelling!r} "
                    f"missing mapping {' '.join(expected)}; "
                    f"matched {sorted(mapped)}"
                )


def check_pdn_grid(config: Config) -> None:
    assert config.get("PDN_MULTILAYER") == 1, (
        "PDN_MULTILAYER must be enabled for SRAM supplies"
    )
    pitch = number(config.get("PDN_HPITCH"), "PDN_HPITCH")
    width = number(config.get("PDN_HWIDTH"), "PDN_HWIDTH")
    offset = number(config.get("PDN_HOFFSET"), "PDN_HOFFSET")
    # A density guard, not proof of supply-band landing/connectivity.
    # Permit retuning instead of freezing the present 20 um pitch.
    assert 0 < pitch <= MACRO_SIZE[1] / 2, (
        f"PDN_HPITCH {pitch} is too sparse for the {MACRO_SIZE[1]} um SRAM; "
        "require two or more horizontal pitches per macro height"
    )
    assert 0 < width < pitch, (
        "PDN_HWIDTH must be positive and below PDN_HPITCH"
    )
    assert 0 <= offset < pitch, "PDN_HOFFSET must lie within one PDN_HPITCH"


def check_capacity(config: Config) -> None:
    instances = sram(config).get("instances", {})
    words = len(instances) * (1 << PORTS["A_ADDR"][1])
    assert words == 256, f"SRAM capacity must remain 256 words, got {words}"


def check_config(config: Config) -> None:
    clock = number(config.get("CLOCK_PERIOD"), "CLOCK_PERIOD")
    assert math.isclose(clock, 10.4, rel_tol=0, abs_tol=1e-9), (
        f"CLOCK_PERIOD must remain 10.4 ns, got {config.get('CLOCK_PERIOD')!r}"
    )
    check_capacity(config)
    check_geometry(config)
    check_views(config)
    check_supply_connections(config)
    check_pdn_grid(config)


class ConfigTestCase(unittest.TestCase):
    def setUp(self) -> None:
        self.config = deepcopy(
            json.loads(CONFIG_PATH.read_text(encoding="utf-8"))
        )

    def reject(self, config: Config, message: str) -> None:
        with self.assertRaisesRegex(AssertionError, message):
            check_config(config)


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
                self.reject(config, "SRAM capacity must remain 256 words")
                with self.assertRaisesRegex(
                    AssertionError, "missing.*g_bridge"
                ):
                    placements(config)

    def test_wrong_instance_names_are_rejected(self) -> None:
        for name in INSTANCES:
            for wrong in (
                name.removeprefix("brick/"),
                name.replace("fabric/", ""),
                name.replace(".bridge/", "/"),
                name.replace("u_macro", "macro"),
            ):
                with self.subTest(instance=name, wrong=wrong):
                    config = deepcopy(self.config)
                    instances = sram(config)["instances"]
                    instances[wrong] = instances.pop(name)
                    self.reject(
                        config, "SRAM instance names: missing.*unexpected"
                    )

    def test_overlapping_macros_are_rejected(self) -> None:
        for left, right in combinations(INSTANCES, 2):
            with self.subTest(left=left, right=right):
                config = deepcopy(self.config)
                instances = placements(config)
                instances[right]["location"] = instances[left]["location"][:]
                self.reject(config, "SRAM overlap:.*g_bridge")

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
                self.reject(config, "g_bridge.*outside die")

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

    def test_safe_placement_and_pitch_changes_are_allowed(self) -> None:
        for name, x in zip(INSTANCES, (100, 400, 700, 1000), strict=True):
            placements(self.config)[name] = {
                "location": [x, 100],
                "orientation": "S",
            }
        self.config.update(PDN_HPITCH=24, PDN_HOFFSET=12, PDN_HWIDTH=2.4)
        check_config(self.config)

    def test_touching_macro_edges_are_not_overlap(self) -> None:
        for index, name in enumerate(INSTANCES):
            placements(self.config)[name] = {
                "location": [index * MACRO_SIZE[0], 0],
                "orientation": "N",
            }
        check_config(self.config)


class MacroViewTests(ConfigTestCase):
    def test_missing_macro_views_are_rejected(self) -> None:
        for view in ("gds", "lef", "vh", "lib"):
            with self.subTest(view=view):
                config = deepcopy(self.config)
                del sram(config)[view]
                self.reject(config, f"SRAM {view}:")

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
                        re.escape(spelling)
                        for name in INSTANCES
                        if name != omitted
                        for spelling in instance_spellings(name)
                    )
                    + ")"
                )
                config["PDN_MACRO_CONNECTIONS"] = [
                    f"{pattern} VPWR VGND {pin} VSS!"
                    for pin in ("VDD!", "VDDARRAY!")
                ]
                self.reject(config, "missing mapping")

    def test_hooks_must_match_escaped_opendb_spelling(self) -> None:
        self.assertEqual(
            instance_spellings(INSTANCES[0])[1],
            r"brick/fabric/g_bridge\[0\].bridge/sram/u_macro",
        )
        self.config["PDN_MACRO_CONNECTIONS"] = [
            f"{re.escape(name)} VPWR VGND {pin} VSS!"
            for name in INSTANCES
            for pin in ("VDD!", "VDDARRAY!")
        ]
        self.reject(self.config, "escaped OpenDB instance.*missing mapping")

    def test_malformed_hook_regex_is_descriptive(self) -> None:
        self.config["PDN_MACRO_CONNECTIONS"] = ["[ VPWR VGND VDD! VSS!"]
        self.reject(self.config, "PDN_MACRO_CONNECTIONS: invalid regex")

    def test_malformed_hook_fields_are_descriptive(self) -> None:
        self.config["PDN_MACRO_CONNECTIONS"] = [".* VPWR VGND VDD!"]
        self.reject(self.config, "expected regex and four net/pin names")

    def test_disabled_multilayer_grid_is_rejected(self) -> None:
        for value in (None, 0):
            with self.subTest(value=value):
                config = deepcopy(self.config)
                config["PDN_MULTILAYER"] = value
                self.reject(config, "PDN_MULTILAYER must be enabled")

    def test_missing_grid_settings_are_rejected(self) -> None:
        for key in ("PDN_HPITCH", "PDN_HWIDTH", "PDN_HOFFSET"):
            with self.subTest(key=key):
                config = deepcopy(self.config)
                del config[key]
                self.reject(config, f"{key} must be a finite number")

    def test_sparse_or_invalid_grid_is_rejected(self) -> None:
        for key, value in (
            ("PDN_HPITCH", 75),
            ("PDN_HPITCH", 0),
            ("PDN_HWIDTH", 0),
            ("PDN_HWIDTH", self.config["PDN_HPITCH"]),
            ("PDN_HOFFSET", -1),
            ("PDN_HOFFSET", self.config["PDN_HPITCH"]),
        ):
            with self.subTest(key=key, value=value):
                config = deepcopy(self.config)
                config[key] = value
                self.reject(config, key)


class ProductionContractTests(ConfigTestCase):
    def test_clock_target_is_preserved(self) -> None:
        self.config["CLOCK_PERIOD"] = 20
        self.reject(self.config, "CLOCK_PERIOD must remain 10.4 ns")

    def test_256_sram_words_are_preserved(self) -> None:
        check_capacity(self.config)
        instances = sram(self.config)["instances"]
        instances["extra_sram"] = deepcopy(instances[INSTANCES[0]])
        self.reject(
            self.config, "SRAM capacity must remain 256 words, got 320"
        )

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
