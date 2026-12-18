# SPDX-License-Identifier: Apache-2.0
"""Check host-enabled TT integration through the physical generator."""

from __future__ import annotations

import importlib
import json
import re
import shutil
from copy import deepcopy
from pathlib import Path
from typing import Any, cast

from scripts.librelane.staged import configure, physical_config
from scripts.librelane.staged.test_physical_config import PhysicalFixture

HARD_BLOCKS = (
    "br_efpga",
    "etpu_single",
    "pe_instruction_memory",
    "pe_nibble",
)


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
        # Hardened block views that config.json names as dir::macros/.
        shutil.copytree(
            configure.ROOT / "tiny_tapeout/src/macros", source / "macros"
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

    def edit_canonical(self, config: dict[str, Any]) -> None:
        """Replace the copied canonical wrapper configuration."""
        canonical = self.root / "tiny_tapeout/src/config.json"
        canonical.write_text(json.dumps(config), encoding="utf-8")

    def canonical(self) -> dict[str, Any]:
        """Load the copied canonical wrapper configuration."""
        canonical = self.root / "tiny_tapeout/src/config.json"
        return cast(
            "dict[str, Any]",
            json.loads(canonical.read_text(encoding="utf-8")),
        )

    def assert_hard_blocks_rejected(
        self, masters: tuple[str, ...] = HARD_BLOCKS
    ) -> None:
        """Reject hardened blocks before writing any physical output."""
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError,
            re.escape(
                f"TT config.json has hardened blocks ({', '.join(masters)}); "
                "the staged physical flow only supports the single-SRAM "
                "soft-fence floorplan"
            ),
        ):
            self.generate()
        self.assertFalse(
            (self.root / "target/physical-brick").exists(),
            "a rejected wrapper must not leave physical output",
        )

    def test_hardened_tt_config_is_rejected(self) -> None:
        """The hierarchical floorplan has no staged physical port."""
        self.assertEqual(
            sorted(self.canonical()["MACROS"]),
            sorted((*HARD_BLOCKS, configure.SRAM)),
        )
        self.assert_hard_blocks_rejected()

    def test_each_hardened_master_is_rejected(self) -> None:
        """Any single block beside the SRAM is enough to reject."""
        canonical = self.canonical()
        for master in HARD_BLOCKS:
            with self.subTest(master=master):
                config = deepcopy(canonical)
                config["MACROS"] = {
                    name: view
                    for name, view in canonical["MACROS"].items()
                    if name in {configure.SRAM, master}
                }
                self.edit_canonical(config)
                self.assert_hard_blocks_rejected((master,))

    def test_harness_overrides_do_not_bypass_rejection(self) -> None:
        """Harness defaults, even an empty MACROS, cannot bypass it."""
        for key in (
            "MAX_SLEW_VIOLATION_CORNERS",
            "MAX_CAP_VIOLATION_CORNERS",
        ):
            self.harness[key] = [""]
        self.tt_config.write_text(
            json.dumps({**self.harness, "MACROS": {}}), encoding="utf-8"
        )
        self.assert_hard_blocks_rejected()

    def test_row_reservation_does_not_bypass_rejection(self) -> None:
        """The ECO row reservation opt-in does not bypass it."""
        self.plan["physical_target"]["eco_row_reservation"] = 1
        self.save_plan()
        self.assert_hard_blocks_rejected()

    def test_explicit_strategy_does_not_bypass_rejection(self) -> None:
        """Canonical wrapper overrides do not hide hard blocks."""
        config = self.canonical()
        config["SYNTH_STRATEGY"] = "DELAY 3"
        self.edit_canonical(config)
        self.assert_hard_blocks_rejected()

    def test_rejection_writes_no_tcl_or_manifest(self) -> None:
        """No plan, hook or manifest exists for later verification."""
        self.assert_hard_blocks_rejected()
        self.assertEqual(
            sorted(
                path.name
                for path in (self.root / "target").rglob("*")
                if path.suffix in {".tcl", ".json"}
                and path.name != self.tt_config.name
            ),
            [],
        )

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
