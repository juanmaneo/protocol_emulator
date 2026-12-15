# SPDX-License-Identifier: Apache-2.0
"""Exercise the public physical generator and flow without P&R tools."""

from __future__ import annotations

import contextlib
import copy
import importlib
import io
import json
import shutil
import tempfile
import types
import unittest
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import ClassVar, cast
from unittest import mock

from scripts.librelane.staged import configure, physical_config


@dataclass(frozen=True, slots=True)
class State:
    """Represent the metric boundary of the external flow library."""

    metrics: Mapping[str, object]


@dataclass
class ToolStep:
    """Fake the external tool, not production flow gates."""

    config: dict[str, object]
    step_dir: str
    updates: dict[str, object]
    id: ClassVar[str] = "external"
    config_vars: ClassVar[tuple[types.SimpleNamespace, ...]] = ()
    calls: int = 0

    def get_script_path(self) -> str:
        """Supply a tool script path without launching it."""
        return str(self.config.get("SCRIPT", "/tools/original.tcl"))

    def run(
        self, state_in: State, **kwargs: object
    ) -> tuple[dict[str, str], dict[str, object]]:
        """Record a tool invocation and return its measured updates."""
        del state_in, kwargs
        self.calls += 1
        return {}, self.updates


class PhysicalFixture(unittest.TestCase):
    """Provide isolated lightweight input trees."""

    def setUp(self) -> None:
        """Copy source contracts and create tiny PDK fixtures."""
        self.temporary = tempfile.TemporaryDirectory(prefix="physical space ")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.staged = self.root / "scripts/librelane/staged"
        self.staged.mkdir(parents=True)
        for name in (
            "plan.json",
            "physical.tcl",
            "eco_reservation.tcl",
            "floorplan.tcl",
            "staged.sdc",
        ):
            shutil.copyfile(configure.HERE / name, self.staged / name)
        self.plan = configure.load_plan(self.staged / "plan.json")
        self.pdk = self.root / "target/pdk"
        config, _ = configure.make_config(
            root=self.root, pdk_root=self.pdk, stage="bridge", plan=self.plan
        )
        paths = configure.configured_input_files(config)
        paths += [
            self.root / "systemverilog/rtl" / name
            for name in self.plan["physical_target"]["sources"]
        ]
        for path in paths:
            path.parent.mkdir(parents=True, exist_ok=True)
            if not path.exists():
                path.write_text("fixture\n", encoding="utf-8")
        self.lef = Path(config["MACROS"][configure.SRAM]["lef"][0])
        self.lef.write_text("SIZE 236.8 BY 64.36 ;\n", encoding="utf-8")
        stdcell = (
            self.pdk
            / self.plan["pdk"]
            / "libs.ref"
            / self.plan["std_cell_library"]
        )
        stdcell.mkdir(parents=True)
        (stdcell / "cells.lib").write_text("fixture", encoding="utf-8")

    def generate(self) -> Path:
        """Generate the middle variant through the public API."""
        return physical_config.generate(
            physical_config.Variant.MIDDLE, root=self.root, pdk_root=self.pdk
        )

    def save_plan(self) -> None:
        """Persist a test input, never patch the production loader."""
        (self.staged / "plan.json").write_text(
            json.dumps(self.plan), encoding="utf-8"
        )


class PhysicalConfigTests(PhysicalFixture):
    """Check generated sources, views and failure paths."""

    def test_all_variants_have_exact_parameters(self) -> None:
        """Each endpoint is a separate elaboration, not an alias."""
        observed = set()
        for variant in physical_config.Variant:
            path = physical_config.generate(
                variant, root=self.root, pdk_root=self.pdk
            )
            config = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(
                config["SYNTH_PARAMETERS"],
                list(variant.parameters),
                "cascade flags must follow the selected variant",
            )
            observed.add(tuple(config["SYNTH_PARAMETERS"][:2]))
        self.assertEqual(len(observed), len(physical_config.Variant))

    def test_all_variants_check_every_electrical_corner(self) -> None:
        """Native empty selectors must not hide slew/cap violations."""
        for variant in physical_config.Variant:
            path = physical_config.generate(
                variant, root=self.root, pdk_root=self.pdk
            )
            config = json.loads(path.read_text(encoding="utf-8"))
            for key in (
                "MAX_SLEW_VIOLATION_CORNERS",
                "MAX_CAP_VIOLATION_CORNERS",
            ):
                with self.subTest(variant=variant, selector=key):
                    self.assertEqual(
                        config[key],
                        ["*"],
                        "electrical checks must select every timing corner",
                    )

    def test_actual_single_brick_config(self) -> None:
        """Exclude legacy hardware and FPGA SRAM from the config."""
        config = json.loads(self.generate().read_text(encoding="utf-8"))
        self.assertEqual(config["DESIGN_NAME"], "br_brick")
        self.assertEqual(config["meta"]["flow"], "PhysicalClassic")
        self.assertEqual(config["SYNTH_HIERARCHY_MODE"], "deferred_flatten")
        self.assertEqual(config["CLOCK_PERIOD"], 10.4)
        self.assertEqual(list(config["MACROS"]), [configure.SRAM])
        self.assertEqual(
            len(config["MACROS"][configure.SRAM]["lib"]),
            3,
            "all timing corners must be present",
        )
        self.assertEqual(
            config["MACROS"][configure.SRAM]["instances"],
            {
                "data_sram.u_macro": {
                    "location": [60.48, 80.64],
                    "orientation": "N",
                }
            },
        )
        self.assertEqual(
            config["PDN_MACRO_CONNECTIONS"],
            self.plan["physical_target"]["pdn_macro_connections"],
        )
        self.assertNotIn("SYNTH_DEFINES", config)
        self.assertEqual(
            [Path(name).name for name in config["VERILOG_FILES"]],
            self.plan["physical_target"]["sources"],
        )


class PhysicalGridOutputTests(PhysicalFixture):
    """Check the array-supply fix and separate output selection."""

    def test_all_variants_connect_short_array_supply_pins(self) -> None:
        """Override 50 um straps without weakening PDN gates."""
        for variant in physical_config.Variant:
            path = physical_config.generate(
                variant, root=self.root, pdk_root=self.pdk
            )
            config = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(
                config["PDN_HPITCH"],
                20,
                "short SRAM array pins need the characterized strap pitch",
            )
            self.assertTrue(config["ERROR_ON_PDN_VIOLATIONS"])

    def test_unsafe_pdn_pitch_rejected(self) -> None:
        """Reject the disconnected grid pitch and missing fix."""
        for pitch in (None, 0, 50, "20", True):
            with self.subTest(pitch=pitch):
                self.plan["physical_target"]["pdn_hpitch_um"] = pitch
                self.save_plan()
                with self.assertRaisesRegex(
                    physical_config.PhysicalConfigError, "PDN pitch"
                ):
                    self.generate()

    def test_separate_output_root_preserves_previous_generation(self) -> None:
        """A new output parent preserves the old config and runs."""
        previous = self.generate()
        before = previous.read_bytes()
        path = physical_config.generate(
            physical_config.Variant.MIDDLE,
            root=self.root,
            pdk_root=self.pdk,
            output_root=Path("target/physical-brick-pdn20"),
        )
        self.assertEqual(previous.read_bytes(), before)
        self.assertEqual(
            path,
            self.root / "target/physical-brick-pdn20/middle/config.json",
        )
        physical_config.verify_inputs(path)
        wrapper = (path.parent / "floorplan-wrapper.tcl").read_text(
            encoding="utf-8"
        )
        self.assertIn(str(path.parent / "plan.tcl"), wrapper)

    def test_external_output_root_rejected(self) -> None:
        """Output roots cannot escape the target directory."""
        for output in (self.root.parent, Path("../outside"), Path("scripts")):
            with (
                self.subTest(output=output),
                self.assertRaisesRegex(
                    physical_config.PhysicalConfigError, "output escapes"
                ),
            ):
                physical_config.generate(
                    physical_config.Variant.MIDDLE,
                    root=self.root,
                    pdk_root=self.pdk,
                    output_root=output,
                )


class PhysicalBudgetTests(PhysicalFixture):
    """Rebudget tiny-pair slack without spending routing clearance."""

    def test_shared_expansion_is_serialized_for_every_variant(self) -> None:
        """Every cascade uses the same expanded shared-control fence."""
        for variant in physical_config.Variant:
            target = physical_config.load_target(self.root, variant)
            regions = cast(
                "dict[str, dict[str, physical_config.Json]]",
                target.plan["regions"],
            )
            self.assertEqual(
                regions["shared"]["rect"],
                [410, 30, 740, 680],
                "shared rows must cover measured post-CTS repair growth",
            )

    def test_other_footprints_are_preserved(self) -> None:
        """Borrow west tiny-pair slack, not peripheral footprints."""
        target = physical_config.load_target(
            self.root, physical_config.Variant.MIDDLE
        )
        regions = cast(
            "dict[str, dict[str, physical_config.Json]]",
            target.plan["regions"],
        )
        expected = {
            "tiny0": [780, 390, 960, 670],
            "tiny1": [1000, 390, 1270, 670],
            "tiny2": [1000, 40, 1270, 320],
            "tiny3": [780, 40, 960, 320],
            "efpga": [30, 390, 400, 670],
            "sram": [30, 40, 400, 340],
            "etpu": [1310, 40, 1694, 670],
        }
        self.assertEqual(
            {name: regions[name]["rect"] for name in expected},
            expected,
            "only shared and the two west tiny-pair footprints may change",
        )

    def test_expansion_preserves_safety_reservations(self) -> None:
        """Preserve the guard and reserved clearances."""
        target = physical_config.load_target(
            self.root, physical_config.Variant.MIDDLE
        )
        expected = {
            "die": [0, 0, 1724.16, 710.64],
            "max_region_utilization": 0.85,
            "corridor_um": 24,
            "channels": [
                [960, 40, 1000, 670],
                [780, 320, 1270, 390],
                [740, 40, 780, 670],
            ],
            "sram_halo_um": 10,
            "sram_origin": [60.48, 80.64],
        }
        self.assertEqual(
            {name: target.plan[name] for name in expected},
            expected,
            "repair headroom must not come from weaker safety reservations",
        )

    def test_rebalance_preserves_channel_widths(self) -> None:
        """Translate channels without narrowing the routing crossbar."""
        target = physical_config.load_target(
            self.root, physical_config.Variant.MIDDLE
        )
        channels = cast("list[list[float]]", target.plan["channels"])
        widths = [
            channels[0][2] - channels[0][0],
            channels[1][3] - channels[1][1],
            channels[2][2] - channels[2][0],
        ]
        self.assertEqual(
            widths,
            [40, 70, 40],
            "shared capacity must not consume routing-channel width",
        )


class PhysicalInputTests(PhysicalFixture):
    """Check immutable inputs, manifests and unsafe paths."""

    def test_manifest_and_wrappers_are_verified(self) -> None:
        """Plan, helpers, config and input views are fingerprinted."""
        config = self.generate()
        physical_config.verify_inputs(config)
        manifest = json.loads(
            (config.parent / "manifest.json").read_text(encoding="utf-8")
        )
        self.assertIn(
            str(self.staged / "plan.json"), manifest["source_sha256"]
        )
        self.assertIn(
            str(self.staged / "physical.tcl"), manifest["source_sha256"]
        )
        self.assertIn(
            str(self.staged / "floorplan.tcl"), manifest["source_sha256"]
        )
        self.assertIn("floorplan-wrapper.tcl", manifest["generated_sha256"])
        wrapper = (config.parent / "floorplan-wrapper.tcl").read_text(
            encoding="utf-8"
        )
        self.assertIn("physical::apply $::physical_plan", wrapper)
        self.assertIn(
            "source $::env(SCRIPTS_DIR)/openroad/floorplan.tcl", wrapper
        )

    def test_idempotent_generation(self) -> None:
        """Reuse identical generation without altering its files."""
        path = self.generate()
        before = path.stat().st_mtime_ns
        self.assertEqual(self.generate(), path)
        self.assertEqual(path.stat().st_mtime_ns, before)

    def test_differing_output_is_preserved(self) -> None:
        """Preserve differing existing configurations."""
        path = self.generate()
        path.write_text("existing user output", encoding="utf-8")
        with self.assertRaises(configure.StageOutputExistsError):
            self.generate()
        self.assertEqual(
            path.read_text(encoding="utf-8"), "existing user output"
        )

    def test_missing_pdk(self) -> None:
        """An absent PDK fails before outputs are written."""
        with self.assertRaises(FileNotFoundError):
            physical_config.generate(
                physical_config.Variant.MIDDLE,
                root=self.root,
                pdk_root=self.root / "absent",
            )

    def test_missing_source(self) -> None:
        """Require all physical sources, not just the top module."""
        (self.root / "systemverilog/rtl/br_cpu_sram_client.sv").rename(
            self.root / "saved-source.sv"
        )
        with self.assertRaises(FileNotFoundError):
            self.generate()

    def test_missing_macro_view(self) -> None:
        """A missing SRAM LEF is not treated as optional."""
        self.lef.rename(self.root / "saved.lef")
        with self.assertRaises(configure.StageConfigError):
            self.generate()

    def test_incorrect_macro_size(self) -> None:
        """Reject a rotated or substituted macro outline."""
        self.lef.write_text("SIZE 64.36 BY 236.8 ;", encoding="utf-8")
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "views"
        ):
            self.generate()

    def test_both_supplies_required(self) -> None:
        """The array power connection cannot be silently omitted."""
        self.plan["physical_target"]["pdn_macro_connections"].pop()
        self.save_plan()
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "both"
        ):
            self.generate()

    def test_source_escape_rejected(self) -> None:
        """Reject absolute and parent-traversal source paths."""
        for bad in ("../outside.sv", str(self.root / "outside.sv")):
            with self.subTest(path=bad):
                self.plan["physical_target"]["sources"][0] = bad
                self.save_plan()
                with self.assertRaisesRegex(
                    physical_config.PhysicalConfigError, "unsafe input"
                ):
                    self.generate()

    def test_source_symlink_escape_rejected(self) -> None:
        """Check symlinks before trusting the source root."""
        source = self.root / "systemverilog/rtl/pe_pkg.sv"
        saved = self.root / "outside.sv"
        source.rename(saved)
        source.symlink_to(saved)
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "escapes"
        ):
            self.generate()

    def test_output_symlink_escape_rejected(self) -> None:
        """Never write through a redirected output tree."""
        (self.root / "target/physical-brick").symlink_to(self.root)
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "escapes"
        ):
            self.generate()

    def test_legacy_and_duplicate_sources_rejected(self) -> None:
        """Reject caches and repeated source definitions."""
        original = copy.deepcopy(self.plan)
        for name in ("br_cache.sv", "br_brick.sv"):
            self.plan = copy.deepcopy(original)
            self.plan["physical_target"]["sources"].append(name)
            self.save_plan()
            with self.assertRaises(physical_config.PhysicalConfigError):
                self.generate()

    def test_invalid_plan_shapes(self) -> None:
        """Malformed plans fail with a configuration error."""
        original = copy.deepcopy(self.plan)
        for key, value in (
            ("top", "br_stage"),
            ("sources", 0),
            ("regions", []),
        ):
            with self.subTest(field=key):
                self.plan = copy.deepcopy(original)
                self.plan["physical_target"][key] = value
                self.save_plan()
                with self.assertRaises(physical_config.PhysicalConfigError):
                    self.generate()

    def test_overlapping_regions_rejected(self) -> None:
        """An invalid placement cannot become a generated contract."""
        regions = self.plan["physical_target"]["regions"]
        regions["tiny1"]["rect"] = regions["tiny0"]["rect"]
        self.save_plan()
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "region"
        ):
            self.generate()

    def test_stale_input_and_hook_rejected(self) -> None:
        """Reject changed inputs under an old manifest."""
        path = self.generate()
        hook = path.parent / "hooks/physical.tcl"
        hook.write_text("changed", encoding="utf-8")
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "stale"
        ):
            physical_config.verify_inputs(path)

    def test_unlisted_config_rejected(self) -> None:
        """Never load a different config beside a valid manifest."""
        path = self.generate()
        other = path.with_name("other.json")
        other.write_text(path.read_text(encoding="utf-8"), encoding="utf-8")
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "not the generated"
        ):
            physical_config.verify_inputs(other)

    def test_missing_config_hash_rejected(self) -> None:
        """Require the loaded config itself to have a fingerprint."""
        path = self.generate()
        manifest_path = path.with_name("manifest.json")
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        del manifest["generated_sha256"]["config.json"]
        manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "does not hash"
        ):
            physical_config.verify_inputs(path)

    def test_stale_source_rejected(self) -> None:
        """Copied hooks do not hide subsequent RTL edits."""
        path = self.generate()
        source = self.root / "systemverilog/rtl/br_brick.sv"
        source.write_text("changed", encoding="utf-8")
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "stale"
        ):
            physical_config.verify_inputs(path)


class PhysicalContractTests(PhysicalFixture):
    """Check serialized Tcl and CLI boundaries."""

    def test_tcl_round_trip_and_static_contract(self) -> None:
        """Execute all static checks on each serialized variant."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        for variant in physical_config.Variant:
            path = physical_config.generate(
                variant, root=self.root, pdk_root=self.pdk
            )
            interp = tkinter.Tcl()
            interp.call("source", str(path.parent / "plan.tcl"))
            interp.call("source", str(configure.HERE / "tb_physical.tcl"))
            self.assertGreaterEqual(int(interp.getvar("checks")), 80)

    def test_tcl_escaping(self) -> None:
        """Tcl commands inside a data atom are not executed."""
        self.assertEqual(
            physical_config.tcl_value("[error injected]; $bad"),
            "{[error injected]; $bad}",
        )
        for bad in ("bad}", "bad\\", "bad\n", float("nan"), None, True):
            with self.subTest(value=bad), self.assertRaises(ValueError):
                physical_config.tcl_value(bad)

    def test_wrapper_boundaries(self) -> None:
        """CTS gates surround the real script and every legalizer."""
        wrapper = physical_config.wrapper_text(
            self.root, "OpenROAD.CTS", "/tools/cts.tcl"
        )
        self.assertLess(
            wrapper.index("physical::require_zero_pdn"),
            wrapper.index("source {/tools/cts.tcl}"),
        )
        self.assertEqual(wrapper.count("physical::audit_outlines"), 2)
        self.assertIn("physical::require_zero_placement", wrapper)
        self.assertIn("-use_diamond_legalizer", wrapper)
        self.assertLess(
            wrapper.index("physical::repair"),
            wrapper.index("physical_original_placement {*}$options"),
        )

    def test_stock_io_reload_keeps_pre_cts_hook(self) -> None:
        """Re-sourcing io.tcl must not bypass the before-CTS audit."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        output = self.root / "wrapper"
        hooks = output / "hooks"
        common = output / "tools/openroad/common"
        hooks.mkdir(parents=True)
        common.mkdir(parents=True)
        (output / "plan.tcl").write_text(
            "set ::physical_plan [dict create top $::target_top]\n",
            encoding="utf-8",
        )
        (output / "current-metrics.tcl").write_text(
            "set ::physical_metrics {}\n", encoding="utf-8"
        )
        (hooks / "eco_reservation.tcl").write_text(
            "namespace eval physical_eco {proc sync {args} {}}\n",
            encoding="utf-8",
        )
        (hooks / "physical.tcl").write_text(
            "namespace eval physical {\n"
            "proc validate {args} {}\n"
            "proc require_zero_pdn {args} {lappend ::events pdn}\n"
            "proc require_zero_placement {args} {lappend ::events placement}\n"
            "proc repair {args} {lappend ::events repair}\n"
            "proc locations {} {\n"
            "    lappend ::events origins; return {wire {123 456}}\n}\n"
            "proc record_input {args} {lappend ::events record}\n"
            "proc audit_displacement {origins x y} {\n"
            "    if {$origins ne {wire {123 456}} || $x != 500 || "
            "$y != 100} {error {displacement reference changed}}\n"
            "    lappend ::events displacement\n}\n"
            "proc audit_outlines {args} {lappend ::events audit}\n}\n"
            "proc detailed_placement {args} {\n"
            "    set ::legalizer_args $args\n"
            "    lappend ::events legalize\n}\n"
            "proc check_placement {args} {lappend ::events check}\n"
            "proc check_power_grid {args} {\n"
            "    lappend ::events [lindex $args 1]\n}\n"
            "proc write_views {} {lappend ::events write}\n",
            encoding="utf-8",
        )
        (common / "io.tcl").write_text(
            "proc read_current_odb {} {lappend ::events read}\n",
            encoding="utf-8",
        )
        original = output / "cts.tcl"
        original.write_text(
            "source $::env(SCRIPTS_DIR)/openroad/common/io.tcl\n"
            "source $::env(SCRIPTS_DIR)/openroad/common/io.tcl\n"
            "read_current_odb\ndetailed_placement\n",
            encoding="utf-8",
        )
        cts = "OpenROAD.CTS"
        grt = "OpenROAD.RepairDesignPostGRT"
        gpl = "OpenROAD.RepairDesignPostGPL"
        before_cts = ("placement", "read", "audit")
        for top, step, options, before, extra in (
            (
                "br_brick",
                cts,
                ("-use_diamond_legalizer",),
                before_cts,
                (),
            ),
            (
                "tt_um_protocol_emulator",
                cts,
                ("-use_diamond_legalizer",),
                before_cts,
                (),
            ),
            (
                "br_brick",
                "OpenROAD.ResizerTimingPostCTS",
                ("-use_diamond_legalizer",),
                ("read",),
                (),
            ),
            (
                "tt_um_protocol_emulator",
                "OpenROAD.ResizerTimingPostCTS",
                ("-incremental", "-use_diamond_legalizer"),
                ("read",),
                ("legalize", "displacement"),
            ),
            (
                "br_brick",
                gpl,
                ("-use_diamond_legalizer",),
                ("read",),
                (),
            ),
            (
                "tt_um_protocol_emulator",
                gpl,
                ("-incremental", "-use_diamond_legalizer"),
                ("read",),
                ("legalize", "displacement"),
            ),
            (
                "br_brick",
                grt,
                ("-use_diamond_legalizer",),
                ("read",),
                (),
            ),
            (
                "tt_um_protocol_emulator",
                grt,
                ("-incremental", "-use_diamond_legalizer"),
                ("read",),
                ("legalize", "displacement"),
            ),
        ):
            with self.subTest(top=top, step=step):
                interp = tkinter.Tcl()
                interp.setvar("target_top", top)
                interp.setvar("env(SCRIPTS_DIR)", str(output / "tools"))
                interp.setvar("env(PL_MAX_DISPLACEMENT_X)", 500)
                interp.setvar("env(PL_MAX_DISPLACEMENT_Y)", 100)
                interp.setvar("events", ())
                interp.eval(
                    physical_config.wrapper_text(output, step, str(original))
                )
                self.assertEqual(
                    interp.splitlist(interp.getvar("legalizer_args")),
                    options,
                    "CTS uses diamond; TT repair policies stay separate",
                )
                self.assertEqual(
                    interp.splitlist(interp.getvar("events")),
                    (
                        "pdn",
                        *before,
                        "repair",
                        "repair",
                        "origins",
                        "record",
                        "legalize",
                        "displacement",
                        *extra,
                        "repair",
                        "check",
                        "audit",
                        "VPWR",
                        "VGND",
                        "write",
                    ),
                    "stock io reloads must retain the geometry gates",
                )

    def test_unsupported_wrappers(self) -> None:
        """Refuse an unsupported step or a non-Tcl script."""
        for step, script in (("wrong", "x.tcl"), ("OpenROAD.CTS", "x.py")):
            with self.assertRaises(physical_config.PhysicalConfigError):
                physical_config.wrapper_text(self.root, step, script)

    def test_cli_passes_separate_output_root(self) -> None:
        """CLI output selection reaches the real generator API."""
        output = self.root / "target/physical-brick-pdn20"
        with (
            mock.patch.object(
                physical_config, "generate", return_value=output
            ) as generate,
            contextlib.redirect_stdout(io.StringIO()),
        ):
            result = physical_config.main(
                ["middle", "--output-root", str(output)]
            )
        self.assertEqual(result, 0)
        generate.assert_called_once_with(
            physical_config.Variant.MIDDLE,
            pdk_root=None,
            output_root=output,
            tt_config=None,
        )

    def test_cli_is_generate_only(self) -> None:
        """CLI has no --run switch and never invokes a physical tool."""
        with (
            contextlib.redirect_stderr(io.StringIO()),
            self.assertRaises(SystemExit),
        ):
            physical_config.main(["middle", "--run"])


class PhysicalFlowTests(PhysicalFixture):
    """Check real plugin gates against fake external results."""

    @staticmethod
    def make_steps() -> dict[str, type[ToolStep]]:
        """Get production subclasses over fake external tools."""
        identifiers = (
            physical_config.GLOBAL_STEPS
            | (
                physical_config.LEGALIZATION_STEPS
                - {"OpenROAD.DiodeInsertion"}
            )
            | {
                "OpenROAD.Floorplan",
                "OpenROAD.GeneratePDN",
                "Odb.ManualMacroPlacement",
            }
        )
        common = types.SimpleNamespace(name="COMMON")
        dpl = tuple(
            types.SimpleNamespace(name=name)
            for name in ("PL_MAX_DISPLACEMENT_X", "PL_MAX_DISPLACEMENT_Y")
        )
        external = [
            type(
                name,
                (ToolStep,),
                {
                    "id": name,
                    "config_vars": (common,)
                    + (dpl if name == "OpenROAD.DetailedPlacement" else ()),
                },
            )
            for name in identifiers
        ]
        children = [
            type(name, (ToolStep,), {"id": name})
            for name in ("OpenROAD.DiodeInsertion", "OpenROAD.CheckAntennas")
        ]
        external.append(
            type(
                "RepairAntennas",
                (ToolStep,),
                {"id": "OpenROAD.RepairAntennas", "Steps": children},
            )
        )
        classic = type("Classic", (), {"Steps": external})
        module = types.SimpleNamespace(
            Flow=types.SimpleNamespace(
                factory=types.SimpleNamespace(
                    get=mock.Mock(return_value=classic)
                )
            )
        )
        with mock.patch("importlib.import_module", return_value=module):
            flow = physical_config.physical_flow_class()
        steps = {step.id: cast("type[ToolStep]", step) for step in flow.Steps}
        for step in flow.Steps:
            for child in getattr(step, "Steps", ()):
                steps[child.id] = cast("type[ToolStep]", child)
        return steps

    def step(self, identifier: str, updates: dict[str, object]) -> ToolStep:
        """Create one runnable boundary using real generated hooks."""
        path = self.generate()
        folder = self.root / "step"
        folder.mkdir(exist_ok=True)
        return self.make_steps()[identifier](
            {"DESIGN_DIR": str(path.parent)}, str(folder), updates
        )

    def test_fixed_sram_is_not_placed_twice(self) -> None:
        """Keep the floorplan hook, not the redundant stock placer."""
        steps = self.make_steps()
        self.assertNotIn("Odb.ManualMacroPlacement", steps)
        self.assertIn("OpenROAD.Floorplan", steps)

    def test_pre_pdn_stop_has_no_fake_metrics(self) -> None:
        """A floorplan-only run returns only actual tool updates."""
        step = self.step("OpenROAD.Floorplan", {})
        self.assertEqual(step.run(State({})), ({}, {}))
        self.assertTrue(
            step.get_script_path().endswith("floorplan-wrapper.tcl")
        )

    def test_pdn_uses_fresh_updates(self) -> None:
        """Reject missing current PDN reports despite prior zeros."""
        zero: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        step = self.step("OpenROAD.GeneratePDN", {})
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State(zero))
        self.assertEqual(step.get_script_path(), "/tools/original.tcl")

    def test_pdn_passes_with_real_zero_updates(self) -> None:
        """Accept complete measured zeros immediately after PDN."""
        zero: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        step = self.step("OpenROAD.GeneratePDN", zero)
        self.assertEqual(step.run(State({}))[1], zero)

    def test_pdn_violation_stops_immediately(self) -> None:
        """Reject a fresh PDN failure before any following step."""
        metrics: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        metrics[physical_config.PDN_KEYS[2]] = 1
        step = self.step("OpenROAD.GeneratePDN", metrics)
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State({}))
        self.assertEqual(step.calls, 1)

    def test_cts_accepts_fresh_legal_result(self) -> None:
        """Fresh legal CTS metrics survive the production boundary."""
        before: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        before[physical_config.PLACEMENT_KEY] = 0
        after: dict[str, object] = {physical_config.PLACEMENT_KEY: 0}
        step = self.step("OpenROAD.CTS", after)
        self.assertEqual(step.run(State(before))[1], after)
        wrapper = Path(step.get_script_path()).read_text(encoding="utf-8")
        self.assertIn("physical::audit_outlines", wrapper)
        self.assertIn("physical::after_source", wrapper)

    def test_post_cts_repair_requires_pdn(self) -> None:
        """Reject missing PDN evidence before timing repair executes."""
        step = self.step("OpenROAD.ResizerTimingPostCTS", {})
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State({physical_config.PLACEMENT_KEY: 0}))
        self.assertEqual(step.calls, 0, "repair must not run without PDN")

    def test_post_cts_repair_requires_fresh_placement(self) -> None:
        """Do not accept inherited CTS legality as repaired legality."""
        before: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        before[physical_config.PLACEMENT_KEY] = 0
        step = self.step("OpenROAD.ResizerTimingPostCTS", {})
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State(before))
        self.assertEqual(step.calls, 1, "fresh repair results must be checked")

    def test_post_cts_repair_rejects_placement_violation(self) -> None:
        """A fresh placement violation must reject repaired output."""
        before: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        before[physical_config.PLACEMENT_KEY] = 0
        step = self.step(
            "OpenROAD.ResizerTimingPostCTS",
            {physical_config.PLACEMENT_KEY: 1},
        )
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State(before))
        self.assertEqual(step.calls, 1, "failing output must not be accepted")

    def test_post_cts_repair_accepts_fresh_placement(self) -> None:
        """Accept repaired output only with a fresh legality counter."""
        before: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        before[physical_config.PLACEMENT_KEY] = 0
        after: dict[str, object] = {physical_config.PLACEMENT_KEY: 0}
        step = self.step("OpenROAD.ResizerTimingPostCTS", after)
        self.assertEqual(
            step.run(State(before))[1], after, "fresh legal repair must pass"
        )

    def test_post_cts_wrapper_preserves_capacity_and_outline_gates(
        self,
    ) -> None:
        """Keep repair growth bounded before and after legalization."""
        wrapper = physical_config.wrapper_text(
            self.root, "OpenROAD.ResizerTimingPostCTS", "/tools/repair.tcl"
        )
        self.assertLess(
            wrapper.index("physical::require_zero_pdn"),
            wrapper.index("source {/tools/repair.tcl}"),
            "PDN evidence must be checked before the tool script",
        )
        self.assertIn(
            "physical::repair $::physical_plan\n"
            "    set origins [physical::locations]\n"
            "    physical::record_input $::physical_plan ",
            wrapper,
            "capacity and ownership must be checked before legalization",
        )
        self.assertTrue(
            wrapper.endswith(
                "physical::repair $::physical_plan\n"
                "check_placement -verbose\n"
                "physical::audit_outlines $::physical_plan\n"
                "check_power_grid -net VPWR\n"
                "check_power_grid -net VGND\nwrite_views\n"
            ),
            "repaired views need final capacity, legality and outline gates",
        )

    def test_incompatible_flow_rejected(self) -> None:
        """Refuse tool versions missing a required boundary."""
        classic = type("Classic", (), {"Steps": []})
        module = types.SimpleNamespace(
            Flow=types.SimpleNamespace(
                factory=types.SimpleNamespace(
                    get=mock.Mock(return_value=classic)
                )
            )
        )
        with (
            mock.patch("importlib.import_module", return_value=module),
            self.assertRaisesRegex(
                physical_config.PhysicalConfigError, "incompatible"
            ),
        ):
            physical_config.physical_flow_class()

    def test_placement_cannot_start_without_pdn(self) -> None:
        """Stop before the next tool when PDN evidence is missing."""
        step = self.step("OpenROAD.GlobalPlacement", {})
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State({}))
        self.assertEqual(step.calls, 0)

    def test_placement_requires_fresh_counter(self) -> None:
        """A prior placement zero is not a current legality check."""
        zero: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        zero[physical_config.PLACEMENT_KEY] = 0
        step = self.step("OpenROAD.DetailedPlacement", {})
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State(zero))

    def test_cts_requires_legal_input(self) -> None:
        """CTS cannot run before a measured placement check."""
        zero: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        step = self.step("OpenROAD.CTS", {})
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State(zero))
        self.assertEqual(step.calls, 0)

    def test_cts_output_gated(self) -> None:
        """Reject CTS output with a failing placement counter."""
        zero: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        zero[physical_config.PLACEMENT_KEY] = 0
        step = self.step("OpenROAD.CTS", {physical_config.PLACEMENT_KEY: 1})
        with self.assertRaises(physical_config.PhysicalGateError):
            step.run(State(zero))
        self.assertEqual(step.calls, 1)

    def test_bad_metric_values(self) -> None:
        """Reject absent, nonnumeric, nonfinite or nonzero counts."""
        for key in physical_config.PDN_KEYS:
            for value in (None, True, "0", -1, 1, float("nan"), float("inf")):
                metrics: dict[str, object] = dict.fromkeys(
                    physical_config.PDN_KEYS, 0
                )
                metrics[key] = value
                with (
                    self.subTest(key=key, value=value),
                    self.assertRaises(physical_config.PhysicalGateError),
                ):
                    physical_config.validate_metrics(metrics)

    def test_extra_net_violation_rejected(self) -> None:
        """Reject other net violations despite aggregate zeros."""
        metrics: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        metrics[physical_config.PDN_KEYS[0] + "__net:OTHER"] = 1
        with self.assertRaises(physical_config.PhysicalGateError):
            physical_config.validate_metrics(metrics)


class PhysicalAntennaFlowTests(PhysicalFixture):
    """Keep nested native antenna repair inside the physical guards."""

    def step(
        self,
        updates: dict[str, object],
        *,
        identifier: str = "OpenROAD.DiodeInsertion",
    ) -> ToolStep:
        """Create the subclass over a fake native tool."""
        path = self.generate()
        folder = self.root / "step"
        folder.mkdir(exist_ok=True)
        return PhysicalFlowTests.make_steps()[identifier](
            {"DESIGN_DIR": str(path.parent)}, str(folder), updates
        )

    def test_requires_fresh_placement(self) -> None:
        """Antenna substeps cannot bypass the staged placement gate."""
        before: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        before[physical_config.PLACEMENT_KEY] = 0
        for identifier in physical_config.ANTENNA_STEPS:
            with self.subTest(identifier=identifier):
                step = self.step({}, identifier=identifier)
                with self.assertRaises(physical_config.PhysicalGateError):
                    step.run(State(before))
                self.assertEqual(step.calls, 1)

    def test_wrapper_orders_repair_and_reroute(self) -> None:
        """Require checked diode owners and fresh routing guides."""
        before: dict[str, object] = dict.fromkeys(physical_config.PDN_KEYS, 0)
        before[physical_config.PLACEMENT_KEY] = 0
        after: dict[str, object] = {physical_config.PLACEMENT_KEY: 0}
        step = self.step(after)
        self.assertEqual(step.run(State(before))[1], after)
        wrapper = Path(step.get_script_path()).read_text(encoding="utf-8")
        self.assertLess(
            wrapper.index("set ::physical_antenna_origins"),
            wrapper.index("source {/tools/original.tcl}"),
        )
        dpl = "source $::env(SCRIPTS_DIR)/openroad/common/dpl.tcl"
        grt = "source $::env(SCRIPTS_DIR)/openroad/common/grt.tcl"
        self.assertLess(
            wrapper.index("physical::audit_antenna_insertion"),
            wrapper.index(dpl),
        )
        self.assertLess(wrapper.index(dpl), wrapper.index(grt))
        self.assertEqual(wrapper.count("set origins [physical::locations]"), 1)
        self.assertEqual(
            wrapper.count("physical::audit_displacement $origins"), 2
        )

    def test_routing_exports_native_placement_variables(self) -> None:
        """Export pinned DPL inputs only on the local subclass."""
        route = PhysicalFlowTests.make_steps()["OpenROAD.DetailedRouting"]
        self.assertEqual(
            [variable.name for variable in route.config_vars],
            ["COMMON", "PL_MAX_DISPLACEMENT_X", "PL_MAX_DISPLACEMENT_Y"],
        )
        native = cast("type[ToolStep]", route.__bases__[0])
        self.assertEqual(
            [variable.name for variable in native.config_vars],
            ["COMMON"],
            "vendor class definitions must not be mutated",
        )

    def routing_fixture(self) -> Path:
        """Provide fake native tools below the real routing wrapper."""
        output = self.root / "routing"
        hooks = output / "hooks"
        common = output / "tools/openroad/common"
        hooks.mkdir(parents=True)
        common.mkdir(parents=True)
        (output / "plan.tcl").write_text(
            "set ::physical_plan {top tt_um_protocol_emulator}\n",
            encoding="utf-8",
        )
        (output / "current-metrics.tcl").write_text(
            "set ::physical_metrics {}\n", encoding="utf-8"
        )
        (hooks / "eco_reservation.tcl").write_text(
            "namespace eval physical_eco {proc sync {args} {}}\n",
            encoding="utf-8",
        )
        (hooks / "physical.tcl").write_text(
            "namespace eval physical {\n"
            "proc validate {args} {}\n"
            "proc require_zero_pdn {args} {}\n"
            "proc require_zero_placement {args} {}\n"
            "proc repair {args} {lappend ::events repair}\n"
            "proc ripup_signals {} {\n"
            "    lappend ::events ripup; set ::has_routes 0\n}\n"
            "proc audit_outlines {args} {lappend ::events outlines}\n"
            "proc locations {} {return $::positions}\n"
            "proc record_input {plan path origins} {\n"
            "    lappend ::records [list [file tail $path] $origins]\n}\n"
            "proc audit_antenna_insertion {origins x y} {\n"
            "    if {$::failure eq {insertion}} {error insertion}\n"
            "    dict for {name origin} $::positions {\n"
            "        if {![dict exists $origins $name]} {\n"
            "            dict set origins $name $origin\n"
            "        }\n    }\n"
            "    audit_displacement $origins $x $y\n"
            "    return $origins\n}\n"
            "proc audit_unchanged {origins} {\n"
            "    if {$origins ne $::positions} {error unexpected_move}\n"
            "    lappend ::events unchanged\n}\n"
            "proc audit_displacement {origins x y} {\n"
            "    if {$::failure eq {displacement}} {error displacement}\n"
            "    if {[dict get $origins wire] ne {123 456} || "
            "$x != 500 || $y != 100} {error rebase}\n"
            "    if {[dict exists $origins ANTENNA_1] && "
            "[dict get $origins ANTENNA_1] ne {777 888}} {error rebase}\n"
            "    lappend ::events displacement\n}\n}\n"
            "proc detailed_placement {args} {\n"
            "    if {$::has_routes} {error {old routed wires remain}}\n"
            "    lappend ::events legalize\n"
            "    lappend ::placement_options $args\n"
            "    if {$::failure eq {legalize}} {error legalize}\n"
            "    if {$::failure eq {finish} && "
            "[llength $::placement_options] == 2} {error finish}\n"
            "    dict set ::positions wire {140 456}\n"
            "    dict set ::positions ANTENNA_1 {780 888}\n}\n"
            "proc repair_antennas {args} {\n"
            "    incr ::iteration\n"
            "    set ::connected 0; set ::has_routes 1\n"
            "    lappend ::events native\n"
            "    if {$::iteration == 1} {\n"
            "        dict set ::positions ANTENNA_1 {777 888}\n"
            "    } else {dict set ::positions ANTENNA_2 {900 888}}\n"
            "    return 1\n}\n"
            "proc set_global_connections {} {\n"
            "    if {$::env(VDD_NET) ne {VPWR} || "
            "$::env(GND_NET) ne {VGND}} {error supplies}\n"
            "    lappend ::events connect; set ::connected 1\n}\n"
            "proc check_placement {args} {lappend ::events placement}\n"
            "proc check_power_grid {args} {\n"
            "    if {!$::connected} {error {new diode supply missing}}\n"
            "    set net [lindex $args 1]\n"
            "    if {$::failure eq $net} {error $net}\n"
            "    lappend ::events $net\n}\n"
            "proc write_views {} {lappend ::events write}\n",
            encoding="utf-8",
        )
        (common / "io.tcl").write_text(
            "proc read_current_odb {} {}\n", encoding="utf-8"
        )
        (common / "set_power_nets.tcl").write_text(
            "set ::env(VDD_NET) VPWR\nset ::env(GND_NET) VGND\n",
            encoding="utf-8",
        )
        (common / "dpl.tcl").write_text(
            "detailed_placement\n", encoding="utf-8"
        )
        (common / "grt.tcl").write_text(
            "lappend ::events route\n", encoding="utf-8"
        )
        (output / "native.tcl").write_text(
            "source $::env(SCRIPTS_DIR)/openroad/common/io.tcl\n"
            "read_current_odb\n"
            "repair_antennas diode -ratio_margin 10\n"
            "lappend ::events drt\n"
            "repair_antennas diode -ratio_margin 10\n"
            "lappend ::events drt\n",
            encoding="utf-8",
        )
        return output

    def test_zero_diode_repair_preserves_routes(self) -> None:
        """Keep routing when native repair does not insert a diode."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        output = self.routing_fixture()
        native = output / "native.tcl"
        native.write_text(
            "source $::env(SCRIPTS_DIR)/openroad/common/io.tcl\n"
            "read_current_odb\n"
            "repair_antennas diode -ratio_margin 10\n",
            encoding="utf-8",
        )
        hook = output / "hooks/physical.tcl"
        hook.write_text(
            hook.read_text(encoding="utf-8")
            + "proc repair_antennas {args} {\n"
            "    if {$::moved} {dict set ::positions wire {124 456}}\n"
            "    return 0\n}\n",
            encoding="utf-8",
        )
        wrapper = physical_config.wrapper_text(
            output, "OpenROAD.DetailedRouting", str(native)
        )
        for moved in (False, True):
            with self.subTest(moved=moved):
                interp = tkinter.Tcl()
                interp.setvar("env(SCRIPTS_DIR)", str(output / "tools"))
                interp.setvar("env(PL_MAX_DISPLACEMENT_X)", 500)
                interp.setvar("env(PL_MAX_DISPLACEMENT_Y)", 100)
                interp.setvar("failure", "")
                interp.setvar("moved", int(moved))
                interp.eval(
                    "set positions {wire {123 456}}; set events {}; "
                    "set records {}; set connected 1; set has_routes 1"
                )
                if moved:
                    with self.assertRaisesRegex(
                        tkinter.TclError, "unexpected_move"
                    ):
                        interp.eval(wrapper)
                else:
                    interp.eval(wrapper)
                    events = interp.splitlist(interp.getvar("events"))
                    self.assertIn("unchanged", events)
                    self.assertNotIn("legalize", events)
                    self.assertNotIn("route", events)
                    self.assertIn("VPWR", events)
                    self.assertIn("VGND", events)
                self.assertEqual(
                    interp.getvar("has_routes"),
                    "1",
                    "zero-insertion repair must not destroy routed wires",
                )

    def test_routing_initializes_native_supply_aliases(self) -> None:
        """Initialize native supplies before reconnecting diodes."""
        wrapper = physical_config.wrapper_text(
            self.root, "OpenROAD.DetailedRouting", "/tools/drt.tcl"
        )
        initialize = (
            "source $::env(SCRIPTS_DIR)/openroad/common/set_power_nets.tcl"
        )
        self.assertLess(
            wrapper.index(initialize),
            wrapper.index("    set_global_connections\n"),
        )
        self.assertNotIn("set ::env(VDD_NET)", wrapper)
        self.assertNotIn("set ::env(GND_NET)", wrapper)

    def test_detailed_route_uses_incremental_only_for_tt(self) -> None:
        """Keep routed TT legalization incremental, not bare bricks."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        output = self.routing_fixture()
        wrapper = physical_config.wrapper_text(
            output, "OpenROAD.DetailedRouting", str(output / "native.tcl")
        )
        for top in ("tt_um_protocol_emulator", "br_brick"):
            with self.subTest(top=top):
                (output / "plan.tcl").write_text(
                    f"set ::physical_plan {{top {top}}}\n",
                    encoding="utf-8",
                )
                interp = tkinter.Tcl()
                interp.setvar("env(SCRIPTS_DIR)", str(output / "tools"))
                interp.setvar("env(PL_MAX_DISPLACEMENT_X)", 500)
                interp.setvar("env(PL_MAX_DISPLACEMENT_Y)", 100)
                interp.setvar("failure", "")
                interp.eval(
                    "set positions {wire {123 456}}; set events {}; "
                    "set records {}; set iteration 0; set connected 1; "
                    "set has_routes 1; set placement_options {}"
                )
                interp.eval(wrapper)
                actual = [
                    interp.splitlist(options)
                    for options in interp.splitlist(
                        interp.eval("set placement_options")
                    )
                ]
                expected = (
                    [
                        ("-incremental",),
                        ("-incremental", "-use_diamond_legalizer"),
                    ]
                    * 2
                    if top == "tt_um_protocol_emulator"
                    else [("-use_diamond_legalizer",)] * 2
                )
                self.assertEqual(
                    actual,
                    expected,
                    "only TT routed diode repair changes initial mode",
                )

    def test_detailed_route_keeps_first_origins_and_errors(self) -> None:
        """Audit native insertions and rerouting without rebasing."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        output = self.routing_fixture()
        wrapper = physical_config.wrapper_text(
            output, "OpenROAD.DetailedRouting", str(output / "native.tcl")
        )
        for failure in (
            "",
            "insertion",
            "displacement",
            "legalize",
            "finish",
            "VPWR",
            "VGND",
        ):
            with self.subTest(failure=failure):
                interp = tkinter.Tcl()
                interp.setvar("env(SCRIPTS_DIR)", str(output / "tools"))
                interp.setvar("env(PL_MAX_DISPLACEMENT_X)", 500)
                interp.setvar("env(PL_MAX_DISPLACEMENT_Y)", 100)
                interp.setvar("failure", failure)
                interp.eval("unset -nocomplain env(VDD_NET) env(GND_NET)")
                interp.eval(
                    "set positions {wire {123 456}}; set events {}; "
                    "set records {}; set iteration 0; set connected 1; "
                    "set has_routes 1"
                )
                if failure:
                    with self.assertRaisesRegex(tkinter.TclError, failure):
                        interp.eval(wrapper)
                    continue
                interp.eval(wrapper)
                events = interp.splitlist(interp.getvar("events"))
                self.assertEqual(events.count("native"), 2)
                self.assertEqual(events.count("legalize"), 4)
                self.assertEqual(events.count("route"), 2)
                self.assertEqual(events.count("connect"), 2)
                self.assertEqual(events.count("ripup"), 2)
                self.assertEqual(events.count("VPWR"), 3)
                self.assertEqual(events.count("VGND"), 3)
                self.assertEqual(events[-1], "write")
                self.assertEqual(
                    interp.eval("dict get $physical_antenna_origins wire"),
                    "123 456",
                    "native repair and repeated legalizers share one budget",
                )


if __name__ == "__main__":
    unittest.main()
