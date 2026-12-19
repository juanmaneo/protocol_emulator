# SPDX-License-Identifier: Apache-2.0

"""Static checks for the standalone SRAM-wrapper qualification harness.

The configuration reuses the bridge harness geometry. These tests do not
run LibreLane and are not evidence of timing, DRC, LVS, or corridor
qualification.
"""

import json
import unittest
from pathlib import Path
from typing import Any, cast

ROOT = Path(__file__).resolve().parent.parent
CONFIG_DIR = ROOT / "scripts" / "librelane"
CONFIG_PATH = CONFIG_DIR / "br_sram_macro.json"
BRIDGE_CONFIG_PATH = CONFIG_DIR / "br_bridge.json"
PINS_PATH = CONFIG_DIR / "br_sram_macro_pins.cfg"
MACRO = "RM_IHPSG13_1P_64x16_c2"
Config = dict[str, Any]


def load_config(path: Path = CONFIG_PATH) -> Config:
    return cast(Config, json.loads(path.read_text(encoding="utf-8")))


def macro(config: Config) -> Config:
    value = config["MACROS"][MACRO]
    assert isinstance(value, dict)
    return value


class SramPhysicalConfigTests(unittest.TestCase):
    def test_wrapper_sources_and_timing_constraints(self) -> None:
        config = load_config()
        self.assertEqual(config["DESIGN_NAME"], "br_sram_macro")
        self.assertEqual(
            config["VERILOG_FILES"],
            ["dir::../../systemverilog/rtl/br_sram_macro.sv"],
        )
        self.assertEqual(config["PNR_SDC_FILE"], "dir::tt_macro.sdc")
        self.assertEqual(config["SIGNOFF_SDC_FILE"], "dir::tt_macro.sdc")
        self.assertEqual(config["CLOCK_PERIOD"], 10.4)

    def test_bridge_geometry_and_power_harness_are_reused(self) -> None:
        config = load_config()
        bridge = load_config(BRIDGE_CONFIG_PATH)
        for key in (
            "DIE_AREA",
            "ROUTING_OBSTRUCTIONS",
            "PL_TARGET_DENSITY_PCT",
            "VSRC_LOC_FILES",
            "MAGIC_DRC_MAGLEFS",
        ):
            with self.subTest(key=key):
                self.assertEqual(config[key], bridge[key])

        bridge_macro = macro(bridge)
        sram_macro = macro(config)
        for key in ("gds", "lef", "vh", "lib"):
            with self.subTest(key=key):
                self.assertEqual(sram_macro[key], bridge_macro[key])
        self.assertEqual(
            sram_macro["instances"],
            {"u_macro": bridge_macro["instances"]["sram.u_macro"]},
        )

    def test_pdn_connections_target_the_top_level_macro(self) -> None:
        config = load_config()
        self.assertEqual(
            config["PDN_MACRO_CONNECTIONS"],
            [
                "u_macro VPWR VGND VDD! VSS!",
                "u_macro VPWR VGND VDDARRAY! VSS!",
            ],
        )
        self.assertNotIn("FP_DEF_TEMPLATE", config)
        self.assertNotIn("PAD_CFG", config)

    def test_pin_file_matches_wrapper_ports_not_bridge_ports(self) -> None:
        self.assertEqual(
            PINS_PATH.read_text(encoding="utf-8").splitlines(),
            [
                "#W",
                "$20",
                "clk",
                "ce",
                "we",
                "addr.*",
                "wdata.*",
                "#E",
                "$40",
                "rdata.*",
            ],
        )
        self.assertEqual(
            load_config()["IO_PIN_ORDER_CFG"],
            "dir::br_sram_macro_pins.cfg",
        )

    def test_local_file_references_exist(self) -> None:
        config = load_config()
        references = [
            *config["VERILOG_FILES"],
            config["PNR_SDC_FILE"],
            config["SIGNOFF_SDC_FILE"],
            config["IO_PIN_ORDER_CFG"],
            *config["MAGIC_DRC_MAGLEFS"],
            *config["VSRC_LOC_FILES"].values(),
        ]
        sram_macro = macro(config)
        for key in ("gds", "lef", "vh"):
            references.extend(sram_macro[key])
        for corner in sram_macro["lib"].values():
            references.extend(corner)

        for reference in references:
            with self.subTest(reference=reference):
                self.assertTrue(reference.startswith("dir::"))
                path = CONFIG_DIR / reference.removeprefix("dir::")
                self.assertTrue(path.is_file(), path)


if __name__ == "__main__":
    unittest.main()
