# SPDX-License-Identifier: Apache-2.0
"""Check opt-in reservation configuration and lifecycle gates."""

from __future__ import annotations

import importlib
import json
import unittest

from scripts.librelane.staged import configure, physical_config
from scripts.librelane.staged.test_physical_config import PhysicalFixture


class EcoConfigTests(PhysicalFixture):
    """Keep reservation opt-in and separate from grid policy."""

    def test_default_does_not_enable_reservation(self) -> None:
        """Fingerprint the capability without changing geometry."""
        path = self.generate()
        manifest = json.loads(path.with_name("manifest.json").read_text())
        self.assertIn(
            "hooks/eco_reservation.tcl", manifest["generated_sha256"]
        )
        plan = path.with_name("plan.tcl").read_text()
        self.assertNotIn("eco_row_reservation", plan)

    def test_invalid_opt_in_rejected(self) -> None:
        """Require integer flags, not Tcl expressions or booleans."""
        invalid: tuple[physical_config.Json, ...] = (
            True,
            1.0,
            2,
            -1,
            "1",
            [],
            {},
        )
        for value in invalid:
            with self.subTest(value=value):
                self.plan["physical_target"]["eco_row_reservation"] = value
                self.save_plan()
                with self.assertRaisesRegex(
                    physical_config.PhysicalConfigError,
                    "eco_row_reservation",
                ):
                    self.generate()

    def test_bare_brick_opt_in_rejected(self) -> None:
        """Do not apply wrapper-only evidence to bare-brick runs."""
        self.plan["physical_target"]["eco_row_reservation"] = 1
        self.save_plan()
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "current TT wrapper"
        ):
            self.generate()

    def test_changed_reservation_hook_rejected(self) -> None:
        """A copied helper must match the immutable-input manifest."""
        path = self.generate()
        hook = path.parent / "hooks/eco_reservation.tcl"
        hook.write_text("changed", encoding="utf-8")
        with self.assertRaisesRegex(
            physical_config.PhysicalConfigError, "stale"
        ):
            physical_config.verify_inputs(path)

    def test_sync_precedes_native_insertion(self) -> None:
        """Release vacancies on database read, before CTS insertion."""
        wrapper = physical_config.wrapper_text(
            self.root, "OpenROAD.CTS", "/tools/cts.tcl"
        )
        self.assertLess(
            wrapper.index("physical_eco::sync $::physical_plan"),
            wrapper.index("source {/tools/cts.tcl}"),
        )
        self.assertIn("{OpenROAD.CTS}", wrapper)
        self.assertIn("eco-reservation-history.tcl-list", wrapper)


class EcoLifecycleTests(unittest.TestCase):
    """Fake OpenDB below the public lifecycle API, not its checks."""

    def test_missing_or_disabled_reservations_fail_closed(self) -> None:
        """Never recreate a lost reservation or adopt one implicitly."""
        try:
            tkinter = importlib.import_module("tkinter")
        except ImportError as error:
            self.skipTest(str(error))
        interp = tkinter.Tcl()
        interp.eval(
            "namespace eval ord {proc get_db_block {} {return block}}\n"
            "namespace eval odb {\n"
            "proc dbStringProperty_find {args} {return $::saved_tag}}\n"
            "namespace eval physical {proc locations {} {return {}}}\n"
            "proc block {method} {\n"
            " switch -- $method {\n"
            "  getDbUnitsPerMicron {return 1000}\n"
            "  getRows {return {}}\n"
            "  default {error {unexpected database mutation}}\n"
            " }\n}\nset ::saved_tag NULL\n"
        )
        interp.call("source", str(configure.HERE / "eco_reservation.tcl"))
        cases = (
            ("NULL", "", "OpenROAD.CTS", None),
            (
                "NULL",
                "eco_row_reservation 1",
                "OpenROAD.GlobalPlacementSkipIO",
                None,
            ),
            ("saved", "", "OpenROAD.CTS", "explicit opt-in"),
            ("saved", "eco_row_reservation 0", "OpenROAD.CTS", "opt-in"),
            ("NULL", "eco_row_reservation 2", "OpenROAD.CTS", "0 or 1"),
            (
                "NULL",
                "eco_row_reservation 1",
                "OpenROAD.CTS",
                "missing persisted",
            ),
            (
                "NULL",
                "eco_row_reservation 1",
                "OpenROAD.GlobalPlacement",
                "no actual sites",
            ),
        )
        for tag, flag, stage, expected in cases:
            with self.subTest(tag=tag, flag=flag, stage=stage):
                interp.setvar("saved_tag", tag)
                plan = f"top tt_um_protocol_emulator {flag}"
                if expected is None:
                    self.assertFalse(
                        interp.call("physical_eco::sync", plan, stage, ""),
                        "pre-IO/disabled calls must return without mutation",
                    )
                else:
                    with self.assertRaisesRegex(tkinter.TclError, expected):
                        interp.call("physical_eco::sync", plan, stage, "")
