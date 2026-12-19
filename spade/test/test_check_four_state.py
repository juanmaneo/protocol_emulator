# SPDX-License-Identifier: Apache-2.0
# ruff: file-ignore[unsorted-imports] -- coding rules require one name per line.

"""Tests for strict four-state characterization summaries."""

import hashlib
import io
import tempfile
import unittest
from contextlib import chdir
from pathlib import Path
from unittest.mock import patch

from spade.test import check_four_state
from spade.test import check_packed_views
from spade.test.check_four_state import FourStateError
from spade.test.check_four_state import checked_metric
from spade.test.check_four_state import validate_output

NAME = "ternary mismatches"
SUMMARY = "OBSERVED: ternary mismatches=0"
SIMULATION_OUTPUT = (
    "\n".join(
        (
            "PASS",
            "PASS: known-control comparisons=128 "
            "not-fully-known-control characterizations=896",
            "EXPECTED LIMITATION: procedural_if mismatches=384",
            "EXPECTED LIMITATION: procedural_case mismatches=576",
            "OBSERVED: ternary mismatches=0",
            "OBSERVED: single-bit direct mismatches=0",
        )
    )
    + "\n"
)


class CheckedMetricTests(unittest.TestCase):
    """Check that malformed, duplicate or drifted summaries fail."""

    def test_accepts_one_expected_metric(self) -> None:
        """Return one exact matching summary record."""
        self.assertEqual(
            checked_metric(f"{SUMMARY}\n", name=NAME, expected=SUMMARY),
            SUMMARY,
            msg="one exact metric should be returned",
        )

    def test_rejects_a_missing_metric(self) -> None:
        """Fail when the bench omits a required summary."""
        with self.assertRaises(
            FourStateError, msg="a missing metric must fail"
        ):
            checked_metric("PASS\n", name=NAME, expected=SUMMARY)

    def test_rejects_duplicate_metrics(self) -> None:
        """Fail when a metric has more than one summary record."""
        output = f"{SUMMARY}\n{SUMMARY}\n"
        with self.assertRaises(
            FourStateError, msg="duplicate metrics must fail"
        ):
            checked_metric(output, name=NAME, expected=SUMMARY)

    def test_rejects_a_drifted_metric(self) -> None:
        """Fail when a summary no longer has its retained value."""
        output = "OBSERVED: ternary mismatches=1\n"
        with self.assertRaises(
            FourStateError, msg="a drifted metric must fail"
        ):
            checked_metric(output, name=NAME, expected=SUMMARY)

    def test_rejects_a_malformed_metric(self) -> None:
        """Fail when a record has an arbitrary prefix or suffix."""
        output = f"garbage {SUMMARY}junk\n"
        with self.assertRaises(
            FourStateError, msg="a malformed metric must fail"
        ):
            checked_metric(output, name=NAME, expected=SUMMARY)

    def test_rejects_two_metrics_on_one_line(self) -> None:
        """Fail when one line contains duplicate metric records."""
        output = f"{SUMMARY} {SUMMARY}\n"
        with self.assertRaises(
            FourStateError, msg="same-line duplicates must fail"
        ):
            checked_metric(output, name=NAME, expected=SUMMARY)


class OutputValidationTests(unittest.TestCase):
    """Check that metrics cannot substitute for a completed bench."""

    def test_accepts_a_complete_characterization(self) -> None:
        """Accept the retained metrics and one standalone PASS."""
        validate_output(SIMULATION_OUTPUT)
        self.assertIn(
            "PASS",
            SIMULATION_OUTPUT.splitlines(),
            msg="the valid characterization should contain standalone PASS",
        )

    def test_rejects_a_missing_standalone_pass(self) -> None:
        """Fail when the simulation ends without standalone PASS."""
        output = SIMULATION_OUTPUT.removeprefix("PASS\n")
        with self.assertRaises(
            FourStateError, msg="a missing standalone PASS must fail"
        ):
            validate_output(output)

    def test_rejects_duplicate_standalone_passes(self) -> None:
        """Fail when more than one standalone PASS is emitted."""
        with self.assertRaises(
            FourStateError, msg="duplicate standalone PASS records must fail"
        ):
            validate_output(SIMULATION_OUTPUT + "PASS\n")


class ToolProvenanceTests(unittest.TestCase):
    """Check retained executable and Spade package hashes."""

    def test_records_tools_and_available_package_metadata(self) -> None:
        """Retain tool hashes and adjacent Cargo metadata."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            compiler = root / "tools/bin/spade"
            compiler.parent.mkdir(parents=True)
            compiler.write_bytes(b"spade-test")
            transpiler = root / "transpiler"
            transpiler.write_bytes(b"transpiler-test")
            metadata = root / "tools/.crates.toml"
            metadata.write_text("package-metadata\n", encoding="utf-8")
            work = root / "work"
            work.mkdir()

            check_packed_views.record_tools(
                work, transpiler=transpiler, compiler=compiler
            )

            expected = "".join(
                f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path}\n"
                for path in (transpiler, compiler)
            )
            self.assertEqual(
                (work / "tools.sha256").read_text(encoding="utf-8"),
                expected,
                msg="the manifest should hash both exact executables",
            )
            self.assertEqual(
                (work / "spade-crates.toml").read_text(encoding="utf-8"),
                "package-metadata\n",
                msg="available Spade package metadata should be retained",
            )


class MainTests(unittest.TestCase):
    """Check public CLI executable path handling."""

    def test_main_resolves_relative_tools_from_invocation_cwd(self) -> None:
        """Pass absolute tool paths while running from the repo root."""
        with tempfile.TemporaryDirectory() as directory:
            invocation = Path(directory).resolve()
            repo_root = invocation.parent / "repo"
            work = repo_root / "target/work"
            with (
                chdir(invocation),
                patch(
                    "spade.test.check_four_state.__file__",
                    str(repo_root / "spade/test/check_four_state.py"),
                ),
                patch(
                    "spade.test.check_four_state.shutil.which",
                    return_value="bin/spade",
                ) as which,
                patch(
                    "spade.test.check_four_state.check_packed_views.run",
                    side_effect=[
                        "",
                        "",
                        "",
                        "",
                        "",
                        SIMULATION_OUTPUT,
                        "",
                        "",
                    ],
                ) as run,
                patch(
                    "spade.test.check_four_state."
                    "check_canonical.reference_sources",
                    return_value=[],
                ),
                patch(
                    "spade.test.check_four_state.tempfile.mkdtemp",
                    return_value=str(work),
                ),
                patch("spade.test.check_four_state.Path.mkdir"),
                patch(
                    "spade.test.check_four_state.Path.read_bytes",
                    return_value=b"test",
                ),
                patch("spade.test.check_four_state.Path.write_text"),
                patch(
                    "spade.test.check_four_state.sys.stdout",
                    new=io.StringIO(),
                ),
                patch(
                    "spade.test.check_four_state.sys.argv",
                    [
                        "check_four_state.py",
                        "--transpiler",
                        "transpiler",
                        "--spade",
                        "bin/spade",
                    ],
                ),
            ):
                exit_code = check_four_state.main()

            self.assertEqual(
                exit_code, 0, msg="the mocked public CLI should succeed"
            )
            which.assert_called_once_with("bin/spade")
            transpile_command = run.call_args_list[2].args[0]
            compile_call = run.call_args_list[3]
            compile_command = compile_call.args[0]
            self.assertEqual(
                transpile_command[0],
                str(invocation / "transpiler"),
                msg="the transpiler should resolve from the invocation cwd",
            )
            self.assertEqual(
                compile_command[0],
                str(invocation / "bin/spade"),
                msg="the compiler should be absolute before changing cwd",
            )
            self.assertEqual(
                compile_call.kwargs["root"],
                repo_root,
                msg="the compiler should still run from the repo root",
            )


if __name__ == "__main__":
    unittest.main()
