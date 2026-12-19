# SPDX-License-Identifier: Apache-2.0

"""Static guards for the focused pe_instruction_memory physical replay.

These checks preserve the configuration validated by focused CTS/antenna
replays and a fresh standalone LibreLane run; they are not top-level
signoff.
"""

import json
import unittest
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any, cast
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent.parent
CONFIG_DIR = ROOT / "scripts" / "librelane"
CONFIG_PATH = CONFIG_DIR / "tt_pe_imem.json"
EXPECTED_SDC_FILE = "dir::tt_macro.sdc"
SIGNOFF_SDC_PATH = CONFIG_DIR / EXPECTED_SDC_FILE.removeprefix("dir::")
SIGNOFF_FANOUT_CONSTRAINT = "set_max_fanout 8 [current_design]"
Config = dict[str, Any]


def load_config() -> Config:
    return cast(Config, json.loads(CONFIG_PATH.read_text(encoding="utf-8")))


def check_signoff_sdc(sdc: str) -> None:
    constraints = [
        line.strip()
        for line in sdc.splitlines()
        if line.strip().startswith("set_max_fanout")
    ]
    assert constraints == [SIGNOFF_FANOUT_CONSTRAINT], (
        "the PnR/signoff SDC must contain exactly one fanout limit of 8"
    )


def check_config(config: Config) -> None:
    for key in ("PNR_SDC_FILE", "SIGNOFF_SDC_FILE"):
        assert config.get(key) == EXPECTED_SDC_FILE, (
            f"{key} must remain exactly {EXPECTED_SDC_FILE}"
        )
    signoff_sdc_reference = cast(str, config["SIGNOFF_SDC_FILE"])
    signoff_sdc_path = CONFIG_PATH.parent / signoff_sdc_reference.removeprefix(
        "dir::"
    )
    assert config.get("MAX_FANOUT_CONSTRAINT") == 7, (
        "synthesis must leave one load of headroom for antenna repair"
    )
    check_signoff_sdc(signoff_sdc_path.read_text(encoding="utf-8"))
    assert config.get("CTS_DISTANCE_BETWEEN_BUFFERS") == 100, (
        "CTS spacing must retain the replayed root-fanout mitigation"
    )
    assert config.get("GRT_ANTENNA_REPAIR_DIODE_ONLY") is False, (
        "antenna repair must be allowed to use jumpers for high-fanout nets"
    )
    assert config.get("GRT_ANTENNA_REPAIR_JUMPER_ONLY", False) is False, (
        "jumper-only repair leaves antenna violations in the focused replay"
    )
    assert config.get("DRT_ANTENNA_REPAIR_JUMPER_ONLY") is False, (
        "detailed-route antenna repair must explicitly allow diodes"
    )
    assert config.get("DRT_ANTENNA_REPAIR_DIODE_ONLY") is False, (
        "detailed-route antenna repair must explicitly allow jumpers"
    )
    assert config.get("GRT_DESIGN_REPAIR_MAX_WIRE_LENGTH", 0) == 0, (
        "a global wire-length threshold is not a targeted diode-fanout fix"
    )


class InstructionMemoryPhysicalConfigTests(unittest.TestCase):
    def reject(self, config: Config, message: str) -> None:
        with self.assertRaises(AssertionError, msg=message):
            check_config(config)

    def test_replayed_physical_mitigations_are_selected(self) -> None:
        config = load_config()
        self.assertEqual(config["DESIGN_NAME"], "pe_instruction_memory")
        check_config(config)

    def test_sdc_file_paths_are_preserved(self) -> None:
        for key in ("PNR_SDC_FILE", "SIGNOFF_SDC_FILE"):
            for replacement in (None, "dir::other.sdc", "tt_macro.sdc"):
                with self.subTest(key=key, replacement=replacement):
                    config = deepcopy(load_config())
                    config[key] = replacement
                    self.reject(config, key)

    def test_configured_signoff_file_is_inspected(self) -> None:
        config = load_config()
        with TemporaryDirectory() as temporary_directory:
            config_directory = Path(temporary_directory)
            (config_directory / "tt_macro.sdc").write_text(
                "# Deliberately missing the required fanout constraint.\n",
                encoding="utf-8",
            )
            with patch(
                f"{__name__}.CONFIG_PATH", config_directory / "config.json"
            ):
                self.reject(config, "configured SIGNOFF_SDC_FILE")

    def test_cts_spacing_is_preserved(self) -> None:
        for replacement in (None, 0, 99, 101, "100"):
            with self.subTest(replacement=replacement):
                config = deepcopy(load_config())
                config["CTS_DISTANCE_BETWEEN_BUFFERS"] = replacement
                self.reject(config, "CTS_DISTANCE_BETWEEN_BUFFERS")

    def test_diode_only_and_jumper_only_are_rejected(self) -> None:
        for key, replacement in (
            ("GRT_ANTENNA_REPAIR_DIODE_ONLY", True),
            ("GRT_ANTENNA_REPAIR_DIODE_ONLY", 1),
            ("GRT_ANTENNA_REPAIR_JUMPER_ONLY", True),
            ("DRT_ANTENNA_REPAIR_DIODE_ONLY", None),
            ("DRT_ANTENNA_REPAIR_DIODE_ONLY", True),
            ("DRT_ANTENNA_REPAIR_DIODE_ONLY", 1),
            ("DRT_ANTENNA_REPAIR_JUMPER_ONLY", None),
            ("DRT_ANTENNA_REPAIR_JUMPER_ONLY", True),
            ("DRT_ANTENNA_REPAIR_JUMPER_ONLY", 1),
        ):
            with self.subTest(key=key, replacement=replacement):
                config = deepcopy(load_config())
                config[key] = replacement
                self.reject(config, key)

    def test_synthesis_headroom_and_signoff_limit_are_preserved(self) -> None:
        for replacement in (None, 6, 8, 9, "7"):
            with self.subTest(replacement=replacement):
                config = deepcopy(load_config())
                config["MAX_FANOUT_CONSTRAINT"] = replacement
                self.reject(config, "MAX_FANOUT_CONSTRAINT")

        original = SIGNOFF_SDC_PATH.read_text(encoding="utf-8")
        for replacement in (7, 9):
            with self.subTest(signoff_limit=replacement):
                relaxed = original.replace(
                    SIGNOFF_FANOUT_CONSTRAINT,
                    f"set_max_fanout {replacement} [current_design]",
                )
                with self.assertRaises(AssertionError):
                    check_signoff_sdc(relaxed)

    def test_signoff_fanout_constraint_cannot_be_removed_or_overridden(
        self,
    ) -> None:
        original = SIGNOFF_SDC_PATH.read_text(encoding="utf-8")
        candidates = {
            "missing": original.replace(SIGNOFF_FANOUT_CONSTRAINT, ""),
            "duplicate": f"{original}\n{SIGNOFF_FANOUT_CONSTRAINT}\n",
            "appended_override": (
                f"{original}\nset_max_fanout 16 [current_design]\n"
            ),
        }
        for name, candidate in candidates.items():
            with (
                self.subTest(case=name),
                self.assertRaises(AssertionError, msg=name),
            ):
                check_signoff_sdc(candidate)

    def test_global_wire_length_workaround_is_rejected(self) -> None:
        config = deepcopy(load_config())
        config["GRT_DESIGN_REPAIR_MAX_WIRE_LENGTH"] = 300
        self.reject(config, "GRT_DESIGN_REPAIR_MAX_WIRE_LENGTH")


if __name__ == "__main__":
    unittest.main()
