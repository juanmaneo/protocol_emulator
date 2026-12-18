# SPDX-License-Identifier: Apache-2.0
"""Check host-enabled TT integration through the physical generator."""

from __future__ import annotations

import importlib
import json
import shutil
from pathlib import Path

from scripts.librelane.staged import configure, physical_config
from scripts.librelane.staged.test_physical_config import PhysicalFixture


class WrapperPhysicalTests(PhysicalFixture):
    """Keep staged guards when applying harness names and pins."""

    def setUp(self) -> None:
        """Supply canonical aliases and an external harness fixture."""
        super().setUp()
        source = self.root / "tiny_tapeout/src"
        source.mkdir(parents=True)
        for name in self.plan["physical_target"]["sources"]:
            (source / name).symlink_to(self.root / "systemverilog/rtl" / name)
        wrapper = (
            self.root / "systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv"
        )
        wrapper.parent.mkdir()
        wrapper.write_text("fixture\n", encoding="utf-8")
        (source / wrapper.name).symlink_to(wrapper)
        for name in (
            "config.json",
            f"{configure.SRAM}.v",
            f"{configure.SRAM}.mag",
        ):
            shutil.copyfile(
                configure.ROOT / "tiny_tapeout/src" / name, source / name
            )
        (source.parent / "info.yaml").write_text("fixture\n", encoding="utf-8")
        self.template = self.root / "target/harness.def"
        self.template.write_text("fixture\n", encoding="utf-8")
        self.harness = {
            "DESIGN_NAME": "tt_um_protocol_emulator",
            "DIE_AREA": "0 0 1724.16 710.64",
            "VERILOG_FILES": [
                str(source / name)
                for name in (
                    *self.plan["physical_target"]["sources"],
                    wrapper.name,
                )
            ],
            "FP_DEF_TEMPLATE": str(self.template),
            "RT_MAX_LAYER": "Metal4",
            "VDD_PIN": "VPWR",
            "GND_PIN": "VGND",
        }
        self.tt_config = self.root / "target/tt-user-config.json"
        self.save_harness()

    def save_harness(self) -> None:
        """Persist the external tool's input configuration."""
        self.tt_config.write_text(json.dumps(self.harness), encoding="utf-8")

    def generate(self) -> Path:
        """Use the public generator with the pinned harness boundary."""
        return physical_config.generate(
            physical_config.Variant.STANDALONE,
            root=self.root,
            pdk_root=self.pdk,
            tt_config=self.tt_config,
        )

    def test_wrapper_preserves_guards_and_harness(self) -> None:
        """Integrate constraints without using the legacy fence."""
        path = self.generate()
        physical_config.verify_inputs(path)
        config = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(config["DESIGN_NAME"], self.harness["DESIGN_NAME"])
        self.assertEqual(config["FP_DEF_TEMPLATE"], str(self.template))
        self.assertEqual(config["RT_MAX_LAYER"], "Metal4")
        self.assertEqual(config["SYNTH_PARAMETERS"], [])
        self.assertNotIn("PDN_CFG", config)
        self.assertNotIn("PAD_CFG", config)
        self.assertNotIn("SYNTH_STRATEGY", config)
        self.assertEqual(config["DIE_AREA"], [0, 0, 1724.16, 710.64])
        self.assertEqual(config["CLOCK_PERIOD"], 10.4)
        self.assertEqual(config["PL_MAX_DISPLACEMENT_X"], 500)
        self.assertEqual(config["PL_MAX_DISPLACEMENT_Y"], 100)
        for key in (
            "ERROR_ON_UNMAPPED_CELLS",
            "ERROR_ON_SYNTH_CHECKS",
            "ERROR_ON_PDN_VIOLATIONS",
            "RUN_KLAYOUT_DRC",
            "RUN_KLAYOUT_XOR",
            "RUN_MAGIC_DRC",
        ):
            self.assertTrue(config[key], f"{key} must remain enabled")
        self.assertEqual(
            list(config["MACROS"][configure.SRAM]["instances"]),
            ["brick.data_sram.u_macro"],
        )
        self.assertEqual(
            config["PDN_MACRO_CONNECTIONS"],
            [
                "^brick[.]data_sram[.]u_macro$ VPWR VGND VDD! VSS!",
                "^brick[.]data_sram[.]u_macro$ VPWR VGND VDDARRAY! VSS!",
            ],
        )

    def test_harness_cannot_disable_electrical_corner_checks(self) -> None:
        """External defaults cannot hide electrical failures."""
        for key in (
            "MAX_SLEW_VIOLATION_CORNERS",
            "MAX_CAP_VIOLATION_CORNERS",
        ):
            self.harness[key] = [""]
        self.save_harness()
        config = json.loads(self.generate().read_text(encoding="utf-8"))
        for key in (
            "MAX_SLEW_VIOLATION_CORNERS",
            "MAX_CAP_VIOLATION_CORNERS",
        ):
            self.assertEqual(
                config[key],
                ["*"],
                "harness defaults must not disable electrical corner checks",
            )

    def test_row_reservation_is_explicit_opt_in(self) -> None:
        """Carry the qualified policy without changing PDN or timing."""
        self.plan["physical_target"]["eco_row_reservation"] = 1
        self.save_plan()
        path = self.generate()
        physical_config.verify_inputs(path)
        self.assertIn(
            "{eco_row_reservation} 1", path.with_name("plan.tcl").read_text()
        )
        config = json.loads(path.read_text())
        self.assertNotIn("PDN_CFG", config)
        self.assertNotIn("PAD_CFG", config)
        self.assertEqual(config["CLOCK_PERIOD"], 10.4)
        self.assertEqual(config["PL_MAX_DISPLACEMENT_Y"], 100)

    def test_explicit_wrapper_strategy_is_preserved(self) -> None:
        """Preserve mapping selected by the canonical wrapper."""
        canonical = self.root / "tiny_tapeout/src/config.json"
        config = json.loads(canonical.read_text(encoding="utf-8"))
        config["SYNTH_STRATEGY"] = "DELAY 3"
        canonical.write_text(json.dumps(config), encoding="utf-8")
        result = json.loads(self.generate().read_text(encoding="utf-8"))
        self.assertEqual(result["SYNTH_STRATEGY"], "DELAY 3")

    def test_template_changes_fail_input_verification(self) -> None:
        """Pin geometry is an immutable physical input."""
        path = self.generate()
        self.template.write_text("changed\n", encoding="utf-8")
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "stale physical input"
        ):
            physical_config.verify_inputs(path)

    def test_wrong_harness_rejected(self) -> None:
        """Reject other top modules or tile allocations."""
        for key in ("DESIGN_NAME", "DIE_AREA"):
            original = self.harness[key]
            self.harness[key] = "wrong"
            self.save_harness()
            with self.assertRaisesRegex(
                physical_config.PhysicalConfigError, "wrong TT harness"
            ):
                self.generate()
            self.harness[key] = original

    def test_partial_sources_rejected(self) -> None:
        """Never qualify an incomplete wrapper or an old netlist."""
        self.harness["VERILOG_FILES"] = self.harness["VERILOG_FILES"][:-1]
        self.save_harness()
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "complete current wrapper"
        ):
            self.generate()

    def test_cascade_wrapper_rejected(self) -> None:
        """Harness elaboration has no unused cascade parameters."""
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "standalone"
        ):
            physical_config.generate(
                physical_config.Variant.MIDDLE,
                root=self.root,
                pdk_root=self.pdk,
                tt_config=self.tt_config,
            )

    def test_raw_displacement_boundaries(self) -> None:
        """Reject raw-origin overruns after legalizer success."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        interp = tkinter.Tcl()
        bench = configure.HERE / "tb_physical_displacement.tcl"
        self.assertEqual(
            interp.eval(f"source {configure.tcl_atom(bench)}"),
            "",
            "raw-origin guards must retain exact inclusive limits",
        )

    def test_fresh_power_failure_blocks_output(self) -> None:
        """A stale zero PDN count cannot waive a fresh grid failure."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        for net in ("VPWR", "VGND"):
            with self.subTest(net=net):
                interp = tkinter.Tcl()
                interp.eval(
                    "namespace eval physical {\n"
                    "proc validate {args} {}\n"
                    "proc require_zero_pdn {args} {}\n"
                    "proc repair {args} {}\n"
                    "proc audit_outlines {args} {}\n}\n"
                    "proc source {args} {}\n"
                    "proc detailed_placement {args} {}\n"
                    "proc check_placement {args} {}\n"
                    "proc check_power_grid {args} {\n"
                    " if {[lindex $args 1] eq $::bad_net} {\n"
                    "  error PSM-failure\n }\n"
                    "}\nproc write_views {} {set ::written 1}\n"
                )
                interp.setvar("env(SCRIPTS_DIR)", "/tools")
                interp.setvar("physical_plan", ())
                interp.setvar("physical_metrics", ())
                interp.setvar("bad_net", net)
                interp.setvar("written", 0)
                wrapper = physical_config.wrapper_text(
                    self.root, "OpenROAD.DetailedPlacement", "/tools/dpl.tcl"
                )
                with self.assertRaisesRegex(tkinter.TclError, "PSM-failure"):
                    interp.eval(wrapper)
                self.assertEqual(
                    interp.getvar("written"),
                    0,
                    "failed power must block views",
                )

    def test_data_helper_electrical_ownership(self) -> None:
        """Trace real endpoint regions without moving input origins."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        target = physical_config.load_target(
            configure.ROOT, physical_config.Variant.STANDALONE
        )
        interp = tkinter.Tcl()
        interp.setvar("data_evidence_path", str(self.root / "inputs.tcl-list"))
        bench = configure.HERE / "tb_physical_data_helpers.tcl"
        result = interp.eval(
            f"set ::physical_plan {physical_config.tcl_value(target.plan)}\n"
            f"source {configure.tcl_atom(bench)}\n"
        )
        self.assertEqual(result, "", "electrical ownership checks must pass")

    def test_wrapper_tcl_ownership(self) -> None:
        """Run public inventory and ownership Tcl checks."""
        path = self.generate()
        bench = configure.HERE / "tb_tt_physical.tcl"
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        interp = tkinter.Tcl()
        result = interp.eval(
            f"source {configure.tcl_atom(path.parent / 'plan.tcl')}\n"
            f"source {configure.tcl_atom(bench)}\n"
        )
        self.assertEqual(result, "", "all Tcl ownership assertions must pass")
