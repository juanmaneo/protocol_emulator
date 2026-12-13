"""Test pin inventories, exact coverage, and physical rotations."""

import unittest
from contextlib import redirect_stdout
from io import StringIO

from scripts.librelane.rotatable import validate as v

BRIDGE_LEF = (
    v.ROOT / "target/librelane/runs/br_bridge_B7/final/lef/br_bridge.lef"
)
ETPU_LEF = (
    v.ROOT / "target/librelane/runs/S_etpu_dual_1/final/lef/etpu_dual.lef"
)


def config(name: str) -> v.PinConfig:
    return v.PinConfig.parse((v.HERE / name).read_text())


def rtl(name: str) -> list[str]:
    source = v.RTL_DIR / f"{name}.sv"
    return v.rtl_signal_pins(source.read_text(encoding="utf-8"))


class InventoryTests(unittest.TestCase):
    def test_rtl_counts_and_yosys_flattening(self) -> None:
        bridge, etpu = set(rtl("br_bridge")), set(rtl("etpu_dual"))
        self.assertEqual(len(bridge), 125)
        self.assertEqual(len(etpu), 114)
        self.assertEqual(
            {p for p in bridge if p.startswith("req_addr")},
            v.bus("req_addr", 18),
        )
        self.assertEqual(
            {p for p in bridge if p.startswith("req_wdata")},
            v.bus("req_wdata", 48),
        )
        self.assertNotIn("req_addr[1][0]", bridge)
        self.assertIn("a_rsp_data[15]", etpu)

    def test_rtl_parameter_bounds_and_one_bit_vector(self) -> None:
        text = """module sample #(parameter int W = 2) (
        input logic [1:0][W-1:0] data,
        output logic [0:0] valid,
        input logic clk
        );"""
        self.assertEqual(
            set(v.rtl_signal_pins(text)),
            v.bus("data", 4) | {"valid[0]", "clk"},
        )

    def test_unsupported_rtl_fails_closed(self) -> None:
        for declaration in (
            "input wire clk",
            "input logic [7:4] data",
            "input logic a, b",
            "input logic [5] data",
        ):
            with (
                self.subTest(declaration=declaration),
                self.assertRaises(ValueError),
            ):
                v.rtl_signal_pins(f"module m (\n{declaration}\n);")

    def test_lef_excludes_supplies_by_use_not_name(self) -> None:
        text = """MACRO demo
        PIN odd_supply
          USE POWER ;
        END odd_supply
        PIN another_supply
          USE GROUND ;
        END another_supply
        PIN VPWR
          USE SIGNAL ;
        END VPWR
        PIN bus[0]
          USE SIGNAL ;
          PORT
            LAYER Metal3 ;
            RECT 0 0 1 1 ;
          END
        END bus[0]
        END demo
        """
        self.assertEqual(v.lef_signal_pins(text, "demo"), ["VPWR", "bus[0]"])

    def test_bad_lef_inventories_fail(self) -> None:
        for body in ("", "PIN p\nEND p\nPIN p\nEND p", "PIN p"):
            with self.subTest(body=body), self.assertRaises(ValueError):
                v.lef_signal_pins(f"MACRO m\n{body}\nEND m", "m")
        with self.assertRaisesRegex(ValueError, "not found"):
            v.lef_signal_pins("MACRO other\nEND other", "m")

    @unittest.skipUnless(
        BRIDGE_LEF.is_file(), "optional ignored B7 output absent"
    )
    def test_actual_b7_lef_matches_rtl_and_config(self) -> None:
        pins = v.lef_signal_pins(BRIDGE_LEF.read_text(), "br_bridge")
        self.assertEqual(set(pins), set(rtl("br_bridge")))
        v.validate_classes(
            config("bridge_pins.cfg").assign(pins), v.bridge_classes()
        )

    @unittest.skipUnless(
        ETPU_LEF.is_file(), "optional ignored etpu_dual output absent"
    )
    def test_actual_etpu_lef_matches_rtl_and_config(self) -> None:
        pins = v.lef_signal_pins(ETPU_LEF.read_text(), "etpu_dual")
        self.assertEqual(set(pins), set(rtl("etpu_dual")))
        v.validate_classes(
            config("etpu_pins.cfg").assign(pins), v.etpu_classes()
        )


class PinClassTests(unittest.TestCase):
    def test_bridge_classes_cover_exactly_once(self) -> None:
        assignments = config("bridge_pins.cfg").assign(rtl("br_bridge"))
        v.validate_classes(assignments, v.bridge_classes())
        self.assertEqual(
            [len(c.pins) for c in v.bridge_classes()], [21, 52, 26, 26]
        )
        self.assertEqual(assignments["rsp_valid[3]"], "E")
        self.assertTrue(
            all(assignments[p] == "E" for p in v.bus("rsp_data", 16))
        )

    def test_all_flattened_client_boundaries(self) -> None:
        assignments = config("bridge_pins.cfg").assign(rtl("br_bridge"))
        for client, side in enumerate(("E", "N", "S")):
            for pin in v.bus("req_addr", 6, 6 * client) | v.bus(
                "req_wdata", 16, 16 * client
            ):
                with self.subTest(pin=pin):
                    self.assertEqual(assignments[pin], side)

    def test_etpu_classes_cover_exactly_once(self) -> None:
        assignments = config("etpu_pins.cfg").assign(rtl("etpu_dual"))
        v.validate_classes(assignments, v.etpu_classes())
        self.assertEqual(
            [len(c.pins) for c in v.etpu_classes()], [42, 42, 28, 2]
        )

    def test_missing_scalar_and_bus_bit_fail(self) -> None:
        text = (v.HERE / "bridge_pins.cfg").read_text()
        for broken in (
            text.replace("clk\n", ""),
            text.replace("ext_in\\[[0-7]", "ext_in\\[[0-6]"),
        ):
            with (
                self.subTest(broken=broken),
                self.assertRaisesRegex(ValueError, "missing pins"),
            ):
                v.PinConfig.parse(broken).assign(rtl("br_bridge"))

    def test_missing_entire_etpu_port_fails(self) -> None:
        text = (v.HERE / "etpu_pins.cfg").read_text().split("#S", 1)[1]
        with self.assertRaisesRegex(ValueError, "missing pins: a_"):
            v.PinConfig.parse("#S" + text).assign(rtl("etpu_dual"))

    def test_duplicate_same_or_different_side_fails(self) -> None:
        for text in ("#N\nclk\nclk", "#N\nclk\n#S\nclk"):
            with (
                self.subTest(text=text),
                self.assertRaisesRegex(ValueError, "duplicate pin clk"),
            ):
                v.PinConfig.parse(text).assign(["clk"])

    def test_overlapping_bus_patterns_fail(self) -> None:
        with self.assertRaisesRegex(ValueError, "duplicate pin data\\[1\\]"):
            v.PinConfig.parse("#W\ndata\\[[0-3]\\]\ndata\\[1\\]").assign(
                v.bus("data", 4)
            )

    def test_unmatched_rule_and_wrong_flatten_spelling_fail(self) -> None:
        for pattern in ("ghost", r"req_addr\[1\]\[0\]"):
            with (
                self.subTest(pattern=pattern),
                self.assertRaisesRegex(ValueError, "unmatched rule"),
            ):
                v.PinConfig.parse("#N\n" + pattern).assign(["req_addr[6]"])

    def test_regexes_are_anchored(self) -> None:
        with self.assertRaisesRegex(ValueError, "missing pins: clk_extra"):
            v.PinConfig.parse("#N\nclk").assign(["clk", "clk_extra"])

    def test_duplicate_or_empty_inventory_fails(self) -> None:
        for pins in ([], ["clk", "clk"]):
            with (
                self.subTest(pins=pins),
                self.assertRaisesRegex(ValueError, "port inventory"),
            ):
                v.PinConfig.parse("#N\nclk").assign(pins)

    def test_invalid_config_syntax_fails(self) -> None:
        for text in (
            "clk",
            "#X\nclk",
            "#N\n[",
            "#N\nclk\n#N\nrst_n",
            "#N\n$20",
        ):
            with self.subTest(text=text), self.assertRaises(ValueError):
                v.PinConfig.parse(text)

    def test_wrong_side_and_duplicate_class_membership_fail(self) -> None:
        groups = v.bridge_classes()
        assignments = config("bridge_pins.cfg").assign(rtl("br_bridge"))
        assignments["clk"] = "N"
        with self.assertRaisesRegex(ValueError, "class/side mismatch: clk"):
            v.validate_classes(assignments, groups)
        with self.assertRaisesRegex(ValueError, "duplicate class membership"):
            v.validate_classes(assignments, (*groups, groups[0]))

    def test_legacy_production_config_is_not_rotation_classed(self) -> None:
        # Ignore legacy spacing directives, without editing that file.
        text = (v.HERE.parent / "br_bridge_pins.cfg").read_text()
        text = "\n".join(
            line for line in text.splitlines() if not line.startswith("$")
        )
        assignments = v.PinConfig.parse(text).assign(rtl("br_bridge"))
        with self.assertRaisesRegex(ValueError, "class/side mismatch"):
            v.validate_classes(assignments, v.bridge_classes())


class RotationTests(unittest.TestCase):
    def test_clockwise_matrix_and_def_convention(self) -> None:
        self.assertEqual(
            [v.rotate("W", turns) for turns in range(4)], ["W", "N", "E", "S"]
        )
        self.assertEqual(
            [v.rotate("N", turns) for turns in range(4)], ["N", "E", "S", "W"]
        )
        self.assertEqual(
            [v.DEF_ORIENT[v.BRIDGE_TURNS[s]] for s in "WNES"],
            ["N", "E", "S", "W"],
        )
        for side in v.VECTORS:
            self.assertEqual(v.rotate(side, 4), side)
            self.assertEqual(v.rotate(v.rotate(side, 1), -1), side)

    def test_complete_rotation_tables(self) -> None:
        self.assertEqual(v.validate_rotations(), v.ROTATABLE_CLIENTS)
        endpoints = [
            endpoint
            for pair in v.ROTATABLE_CLIENTS.values()
            for endpoint in pair
        ]
        self.assertEqual(
            set(endpoints), {(i, port) for i in range(4) for port in "ab"}
        )

    def test_each_connected_macro_face_is_opposite(self) -> None:
        for bridge, clients in v.ROTATABLE_CLIENTS.items():
            for client, (index, port) in enumerate(clients, 1):
                turns = v.CORNER_TABLE[index][1]
                etpu_face = v.rotate("W" if port == "a" else "S", turns)
                bridge_face = v.BRIDGE_TABLE[bridge][client + 1]
                self.assertEqual(etpu_face, v.rotate(bridge_face, 2))

    def test_wrong_bridge_rotation_or_missing_row_fails(self) -> None:
        broken = dict(v.BRIDGE_TABLE, E=("E", "W", "N", "S"))
        with self.assertRaisesRegex(ValueError, "bridge E rotation mismatch"):
            v.validate_rotations(bridges=broken)
        del broken["E"]
        with self.assertRaisesRegex(ValueError, "missing/extra"):
            v.validate_rotations(bridges=broken)

    def test_nw_se_fixed_production_port_labels_fail_without_mirror(
        self,
    ) -> None:
        for index in (1, 2):
            corner, _, a, b = v.CORNER_TABLE[index]
            for turns in range(4):
                broken = list(v.CORNER_TABLE)
                broken[index] = (corner, turns, b, a)
                with (
                    self.subTest(corner=corner, turns=turns),
                    self.assertRaisesRegex(
                        ValueError, "port/rotation mismatch"
                    ),
                ):
                    v.validate_rotations(corners=tuple(broken))

    def test_missing_corner_or_wrong_client_table_fails(self) -> None:
        with self.assertRaisesRegex(ValueError, "corner rows"):
            v.validate_rotations(corners=v.CORNER_TABLE[:3])
        broken = dict(v.ROTATABLE_CLIENTS, S=((2, "b"), (3, "a")))
        with self.assertRaisesRegex(
            ValueError, "client/corner mapping mismatch"
        ):
            v.validate_rotations(clients=broken)

    def test_production_is_bijective_but_differs_at_six_endpoints(
        self,
    ) -> None:
        production = v.production_clients(
            (v.ROOT / "systemverilog/rtl/br_etpu_grid.sv").read_text()
        )
        self.assertEqual(
            production,
            {
                "N": ((0, "a"), (1, "a")),
                "E": ((0, "b"), (2, "b")),
                "W": ((1, "b"), (3, "b")),
                "S": ((2, "a"), (3, "a")),
            },
        )
        self.assertEqual(
            len({p for pair in production.values() for p in pair}), 8
        )
        self.assertEqual(len(v.mapping_mismatches(production)), 6)
        self.assertEqual(v.mapping_mismatches(v.ROTATABLE_CLIENTS), [])
        with self.assertRaisesRegex(
            ValueError, "client/corner mapping mismatch"
        ):
            v.validate_rotations(clients=production)

    def test_unsupported_production_table_fails_closed(self) -> None:
        with self.assertRaisesRegex(ValueError, "production table"):
            v.production_clients("localparam C1_ETPU = other;")
        for broken in ({}, dict(v.ROTATABLE_CLIENTS, N=((0, "a"),))):
            with (
                self.subTest(broken=broken),
                self.assertRaisesRegex(ValueError, "client endpoints"),
            ):
                v.mapping_mismatches(broken)

    def test_cli_default_reports_and_strict_mode_fails(self) -> None:
        for args, expected in (([], 0), (["--check-production"], 1)):
            output = StringIO()
            with self.subTest(args=args), redirect_stdout(output):
                self.assertEqual(v.main(args), expected)
            self.assertIn(
                "Production mapping: 6/8 endpoints differ", output.getvalue()
            )


if __name__ == "__main__":
    unittest.main()
