# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0

import os
import shutil
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import TYPE_CHECKING
from unittest.mock import patch

# Discovery resolves siblings; package imports use the repo root.
if TYPE_CHECKING or __package__:
    from test import test as conformance
else:
    import test as conformance


class MemoryDiscoveryFixture(unittest.TestCase):
    def setUp(self) -> None:
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.examples = self.root / "examples"
        self.programs = self.root / "programs"
        shutil.copytree(conformance.EXAMPLES, self.examples)
        shutil.copytree(conformance.PROGRAMS, self.programs)

    def inventory(self) -> dict[str, Path]:
        with (
            patch.object(conformance, "EXAMPLES", self.examples),
            patch.object(conformance, "PROGRAMS", self.programs),
        ):
            return conformance.memory_programs()


class MemoryDiscoveryTests(MemoryDiscoveryFixture):
    def test_all_memory_programs_have_explicit_categories(self) -> None:
        self.assertEqual(
            set(self.inventory()),
            {
                "mem_rw.hex",
                "mem_bridges.hex",
                "mem_repeat.hex",
                "qdf_1001.hex",
                "qdf_1002.hex",
                "qdf_1003.hex",
                "qdf_stream.hex",
                "usb_fs_capture.hex",
                "usb_fs_stream_tx.hex",
                "usb_cpu_tx.hex",
            },
            "discovery must account for every canonical memory program",
        )

    def test_original_programs_keep_independent_event_fixtures(self) -> None:
        self.assertEqual(
            set(conformance.MEMORY_PROGRAMS),
            {"mem_rw.hex", "mem_bridges.hex", "mem_repeat.hex"},
            "QDF must not replace or dilute the independent event fixtures",
        )

    def test_unknown_memory_programs_are_never_prefix_filtered(self) -> None:
        for name in (
            "unclassified.hex",
            "qdf_future.hex",
            "usb_fs_future.hex",
        ):
            with self.subTest(name=name):
                path = self.examples / name
                path.write_text("F000\n", encoding="utf-8")
                with self.assertRaisesRegex(
                    AssertionError, f"unclassified.*{name}"
                ):
                    self.inventory()
                path.rename(path.with_suffix(".disabled"))

    def test_missing_program_in_either_category_is_rejected(self) -> None:
        for name, path in self.inventory().items():
            with self.subTest(name=name):
                hidden = path.with_suffix(".disabled")
                path.rename(hidden)
                with self.assertRaisesRegex(
                    AssertionError, f"missing.*{name}"
                ):
                    self.inventory()
                hidden.rename(path)

    def test_prerequisite_program_must_use_memory(self) -> None:
        path = self.examples / "qdf_stream.hex"
        path.write_text("E000\n", encoding="utf-8")
        with self.assertRaisesRegex(AssertionError, "missing.*qdf_stream.hex"):
            self.inventory()

    def test_duplicate_names_cannot_shadow_a_canonical_fixture(self) -> None:
        (self.programs / "qdf_1001.hex").write_text("F000\n", encoding="utf-8")
        with self.assertRaisesRegex(AssertionError, "duplicate.*qdf_1001.hex"):
            self.inventory()

    def test_qdf_requires_its_canonical_example_location(self) -> None:
        (self.examples / "qdf_stream.hex").rename(
            self.programs / "qdf_stream.hex"
        )
        with self.assertRaisesRegex(AssertionError, "requires the canonical"):
            self.inventory()

    def test_usb_capture_requires_its_canonical_example_location(self) -> None:
        (self.examples / "usb_fs_capture.hex").rename(
            self.programs / "usb_fs_capture.hex"
        )
        with self.assertRaisesRegex(AssertionError, "requires the canonical"):
            self.inventory()

    def test_usb_capture_prerequisite_must_use_memory(self) -> None:
        (self.examples / "usb_fs_capture.hex").write_text(
            "E000\n", encoding="utf-8"
        )
        with self.assertRaisesRegex(
            AssertionError, "missing.*usb_fs_capture.hex"
        ):
            self.inventory()

    def test_usb_stream_tx_requires_its_canonical_example_location(
        self,
    ) -> None:
        (self.examples / "usb_fs_stream_tx.hex").rename(
            self.programs / "usb_fs_stream_tx.hex"
        )
        with self.assertRaisesRegex(AssertionError, "requires the canonical"):
            self.inventory()

    def test_usb_stream_tx_prerequisite_must_use_memory(self) -> None:
        (self.examples / "usb_fs_stream_tx.hex").write_text(
            "E000\n", encoding="utf-8"
        )
        with self.assertRaisesRegex(
            AssertionError, "missing.*usb_fs_stream_tx.hex"
        ):
            self.inventory()

    def test_usb_stream_tx_keeps_its_uncached_model_prerequisite(self) -> None:
        self.assertEqual(
            conformance.USB_STREAM_TX_PROGRAMS,
            {"usb_fs_stream_tx.hex": conformance.Prerequisite.USB_STREAM_TX},
            "stream TX cannot inherit the cached RTL capture prerequisite",
        )

    def test_preloaded_examples_require_each_sidecar(self) -> None:
        for name in ("qdf_1001.mem", "qdf_1002.mem", "qdf_1003.mem"):
            with self.subTest(name=name):
                path = self.examples / name
                hidden = path.with_suffix(".disabled")
                path.rename(hidden)
                with self.assertRaisesRegex(
                    AssertionError, "missing SRAM preload"
                ):
                    self.inventory()
                hidden.rename(path)

    def test_categories_cannot_overlap(self) -> None:
        with (
            patch.dict(
                conformance.QDF_PROGRAMS,
                {"mem_rw.hex": conformance.Prerequisite.SRAM_PRELOAD},
            ),
            self.assertRaisesRegex(AssertionError, "must be disjoint"),
        ):
            self.inventory()

    def test_usb_and_qdf_categories_cannot_overlap(self) -> None:
        with (
            patch.dict(
                conformance.USB_CAPTURE_PROGRAMS,
                {"qdf_stream.hex": conformance.Prerequisite.USB_CAPTURE},
            ),
            self.assertRaisesRegex(AssertionError, "must be disjoint"),
        ):
            self.inventory()

    def test_usb_and_event_categories_cannot_overlap(self) -> None:
        with (
            patch.dict(
                conformance.USB_CAPTURE_PROGRAMS,
                {"mem_rw.hex": conformance.Prerequisite.USB_CAPTURE},
            ),
            self.assertRaisesRegex(AssertionError, "must be disjoint"),
        ):
            self.inventory()

    def test_usb_stream_tx_cannot_overlap_other_categories(self) -> None:
        for name in ("mem_rw.hex", "qdf_stream.hex", "usb_fs_capture.hex"):
            with (
                self.subTest(name=name),
                patch.dict(
                    conformance.USB_STREAM_TX_PROGRAMS,
                    {name: conformance.Prerequisite.USB_STREAM_TX},
                ),
                self.assertRaisesRegex(AssertionError, "must be disjoint"),
            ):
                self.inventory()


class UsbCpuTxDiscoveryTests(MemoryDiscoveryFixture):
    def test_usb_cpu_tx_requires_its_canonical_example_location(self) -> None:
        (self.examples / "usb_cpu_tx.hex").rename(
            self.programs / "usb_cpu_tx.hex"
        )
        with self.assertRaisesRegex(AssertionError, "requires the canonical"):
            self.inventory()

    def test_usb_cpu_tx_prerequisite_must_use_memory(self) -> None:
        (self.examples / "usb_cpu_tx.hex").write_text(
            "E000\n", encoding="utf-8"
        )
        with self.assertRaisesRegex(AssertionError, "missing.*usb_cpu_tx.hex"):
            self.inventory()

    def test_usb_cpu_tx_keeps_its_external_peripheral_prerequisite(
        self,
    ) -> None:
        self.assertEqual(
            conformance.USB_CPU_TX_PROGRAMS,
            {"usb_cpu_tx.hex": conformance.Prerequisite.USB_CPU_TX},
            "CPU-fed hardware TX must not inherit fixed-latency model tests",
        )

    def test_usb_cpu_tx_cannot_overlap_other_categories(self) -> None:
        for name in (
            "mem_rw.hex",
            "qdf_stream.hex",
            "usb_fs_capture.hex",
            "usb_fs_stream_tx.hex",
        ):
            with (
                self.subTest(name=name),
                patch.dict(
                    conformance.USB_CPU_TX_PROGRAMS,
                    {name: conformance.Prerequisite.USB_CPU_TX},
                ),
                self.assertRaisesRegex(AssertionError, "must be disjoint"),
            ):
                self.inventory()


class PrerequisiteExecutionTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        cargo = self.root / "cargo"
        cargo.write_text(
            "#!/bin/sh\n"
            'printf "%s\\n" "$@" > "$QDF_COMMAND_LOG"\n'
            'printf "dedicated QDF suites ran\\n"\n'
            'printf "fixture diagnostic\\n" >&2\n'
            'exit "$QDF_EXIT_CODE"\n',
            encoding="utf-8",
        )
        cargo.chmod(0o755)
        self.log = self.root / "arguments"
        self.environment = {
            "PATH": str(self.root),
            "QDF_COMMAND_LOG": str(self.log),
            "QDF_EXIT_CODE": "0",
        }

    def test_both_suites_run_including_the_ignored_real_rtl_test(self) -> None:
        with patch.dict(os.environ, self.environment):
            output = conformance.check_qdf_programs()
        self.assertEqual(
            self.log.read_text(encoding="utf-8").splitlines(),
            [
                "test",
                "--locked",
                "--quiet",
                "-p",
                "protocol_emulator",
                "--test",
                "qdf_preloaded",
                "--test",
                "qdf_firmware",
                "--",
                "--include-ignored",
            ],
            "delegation must execute real preloaded RTL and streaming tests",
        )
        self.assertIn("dedicated QDF suites ran", output)

    def test_usb_capture_includes_real_tt_rtl_and_brick_model(self) -> None:
        with patch.dict(os.environ, self.environment):
            output = conformance.check_usb_capture_programs()
        self.assertEqual(
            self.log.read_text(encoding="utf-8").splitlines(),
            [
                "test",
                "--locked",
                "--quiet",
                "-p",
                "protocol_emulator",
                "--test",
                "usb_firmware_capture",
                "--test",
                "usb_firmware_tt_capture",
                "--",
                "--include-ignored",
            ],
            "USB prerequisite must execute RTL, not silently skip the image",
        )
        self.assertIn("dedicated QDF suites ran", output)

    def test_usb_stream_tx_runs_its_dedicated_model_suite(self) -> None:
        with patch.dict(os.environ, self.environment):
            output = conformance.check_usb_stream_tx_programs()
        self.assertEqual(
            self.log.read_text(encoding="utf-8").splitlines(),
            [
                "test",
                "--locked",
                "--quiet",
                "-p",
                "protocol_emulator",
                "--test",
                "usb_firmware_stream_tx",
            ],
            "stream TX must run its live-refill model and wire-oracle suite",
        )
        self.assertIn("dedicated QDF suites ran", output)

    def test_usb_cpu_tx_includes_the_real_peripheral_and_tt_test(self) -> None:
        with patch.dict(os.environ, self.environment):
            output = conformance.check_usb_cpu_tx_programs()
        self.assertEqual(
            self.log.read_text(encoding="utf-8").splitlines(),
            [
                "test",
                "--locked",
                "--quiet",
                "-p",
                "protocol_emulator",
                "--test",
                "usb_firmware_peripheral_tx",
                "--",
                "--include-ignored",
            ],
            "CPU-fed TX must require the production TT/PDK peripheral test",
        )
        self.assertIn("dedicated QDF suites ran", output)

    def test_usb_cpu_tx_failure_reports_the_dedicated_output(self) -> None:
        self.environment["QDF_EXIT_CODE"] = "1"
        with (
            patch.dict(os.environ, self.environment),
            self.assertRaisesRegex(
                AssertionError, "(?s)USB CPU TX.*failed:.*fixture diagnostic"
            ),
        ):
            conformance.check_usb_cpu_tx_programs()

    def test_usb_cpu_tx_missing_cargo_is_an_error_not_a_skip(self) -> None:
        with (
            patch.dict(os.environ, {"PATH": ""}),
            self.assertRaisesRegex(FileNotFoundError, "cargo"),
        ):
            conformance.check_usb_cpu_tx_programs()

    def test_usb_stream_tx_failure_reports_the_dedicated_output(self) -> None:
        self.environment["QDF_EXIT_CODE"] = "1"
        with (
            patch.dict(os.environ, self.environment),
            self.assertRaisesRegex(
                AssertionError,
                "(?s)USB stream TX.*failed:.*fixture diagnostic",
            ),
        ):
            conformance.check_usb_stream_tx_programs()

    def test_usb_stream_tx_missing_cargo_is_an_error_not_a_skip(self) -> None:
        with (
            patch.dict(os.environ, {"PATH": ""}),
            self.assertRaisesRegex(FileNotFoundError, "cargo"),
        ):
            conformance.check_usb_stream_tx_programs()

    def test_usb_failure_reports_the_dedicated_suite_output(self) -> None:
        self.environment["QDF_EXIT_CODE"] = "1"
        with (
            patch.dict(os.environ, self.environment),
            self.assertRaisesRegex(
                AssertionError, "(?s)USB capture.*failed:.*fixture diagnostic"
            ),
        ):
            conformance.check_usb_capture_programs()

    def test_usb_missing_cargo_is_an_error_not_a_skip(self) -> None:
        with (
            patch.dict(os.environ, {"PATH": ""}),
            self.assertRaisesRegex(FileNotFoundError, "cargo"),
        ):
            conformance.check_usb_capture_programs()

    def test_failure_reports_the_dedicated_suite_output(self) -> None:
        self.environment["QDF_EXIT_CODE"] = "1"
        with (
            patch.dict(os.environ, self.environment),
            self.assertRaisesRegex(
                AssertionError, "(?s)failed:.*fixture diagnostic"
            ),
        ):
            conformance.check_qdf_programs()

    def test_missing_cargo_is_an_error_not_a_skip(self) -> None:
        with (
            patch.dict(os.environ, {"PATH": ""}),
            self.assertRaisesRegex(FileNotFoundError, "cargo"),
        ):
            conformance.check_qdf_programs()


if __name__ == "__main__":
    unittest.main()
