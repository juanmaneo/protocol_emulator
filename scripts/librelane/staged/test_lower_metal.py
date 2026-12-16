# SPDX-License-Identifier: Apache-2.0
"""Test lower-metal guide repair, not native routing acceptance."""

from __future__ import annotations

import importlib
import tempfile
import unittest
from pathlib import Path

from scripts.librelane.staged import configure


class LowerMetalTests(unittest.TestCase):
    """Exercise the public API with native commands faked below it."""

    def setUp(self) -> None:
        """Create isolated evidence and a minimal external router."""
        tkinter = importlib.import_module("tkinter")
        self.interp = tkinter.Tcl()
        self.tcl_error = tkinter.TclError
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = Path(self.temporary.name)
        self.before = self.directory / "before.guide"
        self.after = self.directory / "after.guide"
        self.original = (
            "victim\n(\n0 0 10 10 Metal4\n)\nother\n(\n20 20 30 30 Metal4\n)\n"
        )
        self.lower = self.original.replace(
            "0 0 10 10 Metal4", "0 0 10 10 Metal3"
        )
        self.before.write_text(self.original, encoding="utf-8")
        self.after.write_text(self.lower, encoding="utf-8")
        self.interp.call("source", str(configure.HERE / "lower_metal.tcl"))
        self.interp.eval(
            "namespace eval ord {proc get_db_block {} {return block}}\n"
            "namespace eval sta {proc sta_to_db_net {net} {return $net}}\n"
            "namespace eval odb {proc dbWire_destroy {wire} {\n"
            " lappend ::destroyed $wire}}\n"
            "namespace eval physical {\n"
            " proc locations {} {return {cell {1 2}}}\n"
            " proc audit_unchanged {before} {\n"
            "  if {$before ne [locations]} {error {cell moved}}}\n"
            " proc antenna_diode {name master} {return $::has_diode}\n"
            " proc check_antenna_diode {inst} {\n"
            "  if {!$::valid_diode} {error {invalid diode}}}\n"
            "}\n"
            "proc block {method {name {}}} {\n"
            " if {$method eq {getGCellGrid}} {return $::grid}\n"
            " if {$method eq {getNets}} {return $::native_nets}\n"
            " if {$name eq $::selected_name} {return net}; return NULL}\n"
            "proc grid {method} {return $::coordinates}\n"
            "set ::grid grid; set ::coordinates {0 10 20 30}\n"
            "set ::native_nets net; set ::selected_name victim\n"
            "proc wired {method} {return wire}\n"
            "proc net {method} {\n"
            " switch -- $method {\n"
            "  getSigType {return $::signal}\n"
            "  getWire {return $::wire}\n"
            "  getSWires {return $::special}\n"
            "  getITerms {return terminal}\n"
            " }}\n"
            "proc terminal {method} {return instance}\n"
            "proc instance {method} {\n"
            " if {$method eq {getName}} {return ANTENNA_1}; return master}\n"
            "proc master {method} {return sg13cmos5l_antennanp}\n"
            "proc get_nets {names} {\n"
            " set ::lookup_names $names; return $::resolved}\n"
            "proc set_nets_to_route {names} {set ::selected $names}\n"
            "proc set_routing_layers {args} {\n"
            " set ::layers $args; lappend ::layer_history $args}\n"
            "set ::layer_history {}\n"
            "proc global_route {args} {set ::current $::lower}\n"
            "proc write_guides {path} {\n"
            " set stream [open $path w]\n"
            " puts -nonewline $stream $::current; close $stream}\n"
            "set ::destroyed {}; set ::signal SIGNAL; set ::wire wire\n"
            "set ::special {}; set ::resolved net; set ::has_diode 1\n"
            "set ::valid_diode 1; set ::env(RT_MAX_LAYER) Metal4\n"
        )
        self.interp.setvar("current", self.original)
        self.interp.setvar("lower", self.lower)
        common = self.directory / "openroad/common"
        common.mkdir(parents=True)
        (common / "grt.tcl").write_text("global_route\n", encoding="utf-8")
        (common / "set_routing_layers.tcl").write_text(
            "set_routing_layers -signal Metal2-Metal4\n", encoding="utf-8"
        )
        self.interp.setvar("env(SCRIPTS_DIR)", str(self.directory))

    def test_prepares_only_selected_lower_guides(self) -> None:
        """Narrow guides and restore the native command and ceiling."""
        output = self.directory / "prepared.guide"
        original_command = self.interp.call("info", "body", "global_route")
        self.interp.call("physical_lower::prepare", "victim", str(output))
        self.assertEqual(output.read_text(encoding="utf-8"), self.lower)
        self.assertEqual(self.interp.eval("set ::destroyed"), "wire")
        self.assertEqual(self.interp.eval("set ::selected"), "victim")
        self.assertEqual(
            self.interp.eval("lindex $::layer_history 0"),
            "-signal Metal2-Metal3 -clock Metal2-Metal3",
            "Selected SIGNAL guides need a combined native M3 maximum",
        )
        self.assertEqual(
            self.interp.call("info", "body", "global_route"), original_command
        )
        self.assertEqual(
            self.interp.eval("set ::layers"), "-signal Metal2-Metal4"
        )

    def test_global_input_preserves_cells_and_existing_guide_census(
        self,
    ) -> None:
        """Allow new ECO nets before any detailed wire exists."""
        self.interp.setvar("wire", "NULL")
        output = self.directory / "global.guide"
        self.interp.call(
            "physical_lower::prepare", "victim", str(output), "global"
        )
        self.assertEqual(output.read_text(encoding="utf-8"), self.lower)
        self.assertEqual(self.interp.eval("set ::destroyed"), "")
        self.assertEqual(
            self.interp.eval("set ::layers"), "-signal Metal2-Metal4"
        )

    def test_escaped_array_names_resolve_exact_native_objects(self) -> None:
        """Translate guide names but retain exact selection checks."""
        name = r"victim\[0\]"
        self.interp.setvar("selected_name", name)
        self.interp.setvar("wire", "NULL")
        self.interp.setvar("current", self.original.replace("victim", name))
        self.interp.setvar("lower", self.lower.replace("victim", name))
        output = self.directory / "array.guide"
        self.interp.call(
            "physical_lower::prepare", (name,), str(output), "global"
        )
        for variable in ("lookup_names", "selected"):
            self.assertEqual(
                self.interp.splitlist(self.interp.getvar(variable)),
                ("victim[0]",),
                "STA lookups must use native array names, not guide escapes",
            )
        self.assertIn(name, output.read_text(encoding="utf-8"))

    def test_global_input_rejects_any_retained_ordinary_wire(self) -> None:
        """Do not mix changed ECO topology with old detailed routing."""
        self.interp.setvar("wire", "NULL")
        self.interp.setvar("native_nets", "net wired")
        with self.assertRaisesRegex(self.tcl_error, "retains ordinary wires"):
            self.interp.call(
                "physical_lower::prepare",
                "victim",
                str(self.directory / "mixed.guide"),
                "global",
            )
        self.assertEqual(self.interp.eval("set ::destroyed"), "")

    def test_rejects_unknown_input_state(self) -> None:
        """Reject misspelled state rather than weakening validation."""
        with self.assertRaisesRegex(self.tcl_error, "detailed or global"):
            self.interp.call(
                "physical_lower::prepare",
                "victim",
                str(self.directory / "unknown.guide"),
                "unknown",
            )
        self.assertEqual(self.interp.eval("set ::destroyed"), "")

    def test_pin_access_uses_original_native_gcells(self) -> None:
        """Split pin-access hints into valid original grid cells."""
        shifted = self.lower.replace("0 0 10 10 Metal3", "6 6 12 12 Metal1")
        self.interp.setvar("lower", shifted)
        output = self.directory / "snapped.guide"
        self.interp.call("physical_lower::prepare", "victim", str(output))
        text = output.read_text(encoding="utf-8")
        for rectangle in (
            "0 0 10 10 Metal1",
            "0 10 10 20 Metal1",
            "10 0 20 10 Metal1",
            "10 10 20 20 Metal1",
        ):
            self.assertIn(rectangle, text)
        self.assertIn("20 20 30 30 Metal4", text)

    def test_signal_guides_use_single_gcell_centerlines(self) -> None:
        """Avoid centerlines between the original grid's pin cells."""
        cases = (
            (
                "Metal2",
                "6 6 12 32 Metal2",
                ("0 0 10 40 Metal2", "10 0 20 40 Metal2"),
            ),
            (
                "Metal3",
                "6 6 32 12 Metal3",
                ("0 0 40 10 Metal3", "0 10 40 20 Metal3"),
            ),
        )
        for layer, raw, expected in cases:
            with self.subTest(layer=layer):
                self.interp.setvar(
                    "lower", self.lower.replace("0 0 10 10 Metal3", raw)
                )
                output = self.directory / f"{layer}.guide"
                self.interp.call(
                    "physical_lower::prepare", "victim", str(output)
                )
                text = output.read_text(encoding="utf-8")
                for rectangle in expected:
                    self.assertIn(
                        rectangle,
                        text,
                        "Every signal guide must use original GCell lines",
                    )

    def test_remapped_strips_have_cross_layer_connections(self) -> None:
        """Connect original-grid columns split from one native GCell."""
        self.interp.setvar(
            "lower",
            self.lower.replace("0 0 10 10 Metal3", "6 6 12 12 Metal2"),
        )
        output = self.directory / "connected.guide"
        self.interp.call("physical_lower::prepare", "victim", str(output))
        text = output.read_text(encoding="utf-8")
        for rectangle in (
            "0 0 10 20 Metal2",
            "10 0 20 20 Metal2",
            "0 0 20 10 Metal3",
            "0 10 20 20 Metal3",
        ):
            self.assertIn(
                rectangle,
                text,
                "Remapped columns require M3 access to remain connected",
            )

    def test_rejects_invalid_native_grid_before_mutation(self) -> None:
        """Fail rather than inventing the original guide grid."""
        for coordinates, message in (
            ("", "missing native"),
            ("0 0", "pitch"),
            ("0 10 21", "nonuniform"),
        ):
            with self.subTest(coordinates=coordinates):
                self.interp.setvar("coordinates", coordinates)
                with self.assertRaisesRegex(self.tcl_error, message):
                    self.interp.call(
                        "physical_lower::prepare",
                        "victim",
                        str(self.directory / "bad-grid.guide"),
                    )
                self.assertEqual(self.interp.eval("set ::destroyed"), "")

    def test_does_not_invent_a_diode_requirement(self) -> None:
        """A lower route may reach diffusion without a diode cell."""
        self.interp.setvar("has_diode", "0")
        output = self.directory / "without-diode.guide"
        self.interp.call("physical_lower::prepare", "victim", str(output))
        self.assertTrue(output.is_file())

    def test_rejects_invalid_selection_before_mutation(self) -> None:
        """Bad inputs never remove any native wire."""
        cases = (
            ("", None, None, "nonempty"),
            ("victim victim", None, None, "unique"),
            ("missing", None, None, "exact signal"),
            ("victim missing", None, None, "exact signal"),
            ("victim", "signal", "POWER", "exact signal"),
            ("victim", "signal", "CLOCK", "exact signal"),
            ("victim", "wire", "NULL", "not detailed-routed"),
            ("victim", "special", "special", "special wires"),
            ("victim", "valid_diode", "0", "invalid diode"),
            ("victim", "resolved", "net extra", "exact selection"),
            ("victim", "env(RT_MAX_LAYER)", "Metal5", "Metal4 ceiling"),
        )
        for selection, variable, value, message in cases:
            with self.subTest(selection=selection, variable=variable):
                old = self.interp.getvar(variable) if variable else None
                if variable:
                    self.interp.setvar(variable, value)
                with self.assertRaisesRegex(self.tcl_error, message):
                    self.interp.call(
                        "physical_lower::prepare",
                        selection,
                        str(self.directory / "invalid.guide"),
                    )
                if variable:
                    self.interp.setvar(variable, old)
                self.assertEqual(self.interp.eval("set ::destroyed"), "")

    def test_rejects_existing_evidence(self) -> None:
        """Never overwrite earlier experiment evidence."""
        with self.assertRaisesRegex(self.tcl_error, "overwrite"):
            self.interp.call(
                "physical_lower::prepare", "victim", str(self.before)
            )

    def test_rejects_nested_router(self) -> None:
        """Never overwrite a previously captured native command."""
        self.interp.eval("proc physical_lower::native_global_route {} {}")
        with self.assertRaisesRegex(self.tcl_error, "nested"):
            self.interp.call(
                "physical_lower::prepare",
                "victim",
                str(self.directory / "nested.guide"),
            )

    def test_router_failure_restores_command_and_layers(self) -> None:
        """Propagate native failure without leaking narrowed state."""
        self.interp.setvar("lower", self.original)
        original_command = self.interp.call("info", "body", "global_route")
        with self.assertRaisesRegex(self.tcl_error, "exceeds Metal3"):
            self.interp.call(
                "physical_lower::prepare",
                "victim",
                str(self.directory / "failed.guide"),
            )
        self.assertEqual(
            self.interp.call("info", "body", "global_route"), original_command
        )
        self.assertEqual(
            self.interp.eval("set ::layers"), "-signal Metal2-Metal4"
        )

    def test_rejects_bad_or_changed_guides(self) -> None:
        """Require complete syntax and unchanged non-target guides."""
        cases = (
            ("", "incomplete"),
            ("victim\n", "incomplete"),
            ("victim\n[\n", "opening delimiter"),
            ("victim\n(\n)\n", "empty guide"),
            ("victim\n(\n0 0 0 10 Metal3\n)\n", "nonpositive"),
            ("victim\n(\n0 0 10 10 Metal5\n)\n", "invalid guide"),
            (self.lower + self.lower, "duplicate net"),
            (self.original, "exceeds Metal3"),
            (self.lower.replace("20 20 30 30", "21 20 30 30"), "unselected"),
            (self.lower.replace("other", "third"), "census"),
        )
        for text, message in cases:
            with self.subTest(message=message):
                self.after.write_text(text, encoding="utf-8")
                with self.assertRaisesRegex(self.tcl_error, message):
                    self.interp.call(
                        "physical_lower::audit_guides",
                        str(self.before),
                        str(self.after),
                        "victim",
                    )

    def test_rejects_selected_net_without_guides(self) -> None:
        """Do not report success when a requested victim was absent."""
        with self.assertRaisesRegex(self.tcl_error, "no guide"):
            self.interp.call(
                "physical_lower::audit_guides",
                str(self.before),
                str(self.after),
                "missing",
            )


if __name__ == "__main__":
    unittest.main()
