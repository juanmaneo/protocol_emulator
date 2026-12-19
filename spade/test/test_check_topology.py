# SPDX-License-Identifier: Apache-2.0
# ruff: file-ignore[unsorted-imports] -- coding rules require one name per line.

"""Tests for bounded Spade linear-chain coverage validation."""

import io
import tempfile
import unittest
from contextlib import chdir
from pathlib import Path
from unittest.mock import patch

from spade.test import check_topology
from spade.test.check_topology import CASCADE_STIMULUS
from spade.test.check_topology import DEFAULT_BRICKS
from spade.test.check_topology import DEFAULT_COMPARISONS
from spade.test.check_topology import BrickCountError
from spade.test.check_topology import TopologyError
from spade.test.check_topology import brick_counts
from spade.test.check_topology import public_comparisons
from spade.test.check_topology import retained_cascade_stimulus
from spade.test.check_topology import retained_comparisons
from spade.test.check_topology import specialized_sources
from spade.test.check_topology import validated_comparisons


class BrickCountsTests(unittest.TestCase):
    """Check the public BRICKS matrix parser."""

    def test_accepts_unique_positive_widths(self) -> None:
        """Preserve the requested chain widths and their order."""
        self.assertEqual(
            brick_counts("1,2,3"),
            DEFAULT_BRICKS,
            msg="valid chain widths should retain their order",
        )

    def test_rejects_invalid_matrices(self) -> None:
        """Reject empty, invalid, non-positive and duplicate widths."""
        for text in ("", "1,x", "0", "-1", "1,1"):
            with (
                self.subTest(text=text),
                self.assertRaises(
                    BrickCountError, msg="an invalid matrix must fail"
                ),
            ):
                brick_counts(text)


class SpecializedSourcesTests(unittest.TestCase):
    """Check that chain specialization rejects source drift."""

    def test_rejects_a_missing_canonical_default(self) -> None:
        """Fail when the canonical BRICKS default is not unique."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            rtl = root / "systemverilog/rtl"
            rtl.mkdir(parents=True)
            (rtl / "br_cascade_chain.sv").write_text(
                "parameter int BRICKS = 3\n", encoding="utf-8"
            )
            with self.assertRaises(
                TopologyError, msg="an unexpected chain default must fail"
            ):
                specialized_sources(root, root / "work", 1)


class RetainedStimulusTests(unittest.TestCase):
    """Check that cascade stimulus changes require explicit review."""

    def test_accepts_the_retained_public_stimulus(self) -> None:
        """Accept the checked-in stimulus with its reviewed hash."""
        root = Path(__file__).resolve().parents[2]
        self.assertEqual(
            retained_cascade_stimulus(root),
            root / CASCADE_STIMULUS,
            msg="the retained public stimulus hash should match",
        )

    def test_rejects_a_stimulus_change(self) -> None:
        """Fail until changed stimulus gets a new coverage review."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / CASCADE_STIMULUS
            path.parent.mkdir(parents=True)
            path.write_text("changed\n", encoding="utf-8")
            with self.assertRaises(
                TopologyError,
                msg="an unreviewed stimulus hash must fail",
            ):
                retained_cascade_stimulus(root)


class PublicComparisonsTests(unittest.TestCase):
    """Check that native PASS cannot hide missing comparisons."""

    def test_accepts_one_positive_custom_width_count(self) -> None:
        """Allow a positive count for a non-default chain width."""
        output = "PASS\nSPADE public comparisons=17\n"
        self.assertEqual(
            public_comparisons(output, bricks=4),
            17,
            msg="a custom width should retain its positive aggregate count",
        )

    def test_rejects_missing_zero_and_duplicate_counts(self) -> None:
        """Require exactly one nonzero comparison record."""
        outputs = (
            "PASS\n",
            "PASS\nSPADE public comparisons=0\n",
            "SPADE public comparisons=1\nSPADE public comparisons=1\n",
        )
        for output in outputs:
            with (
                self.subTest(output=output),
                self.assertRaises(
                    TopologyError,
                    msg="missing, zero and duplicate counts must fail",
                ),
            ):
                public_comparisons(output, bricks=1)

    def test_rejects_malformed_comparison_records(self) -> None:
        """Reject malformed comparison records."""
        outputs = (
            "SPADE public comparisons=705390 \n",
            "prefix SPADE public comparisons=705390\n",
            "SPADE public comparisons=705390\nSPADE public comparisons=0 \n",
            "SPADE public comparisons=705390\nSPADE public comparisons =0\n",
            "SPADE public comparisons=705390\nSPADE  public comparisons=0\n",
        )
        for output in outputs:
            with (
                self.subTest(output=output),
                self.assertRaises(
                    TopologyError,
                    msg="every malformed comparison record must fail",
                ),
            ):
                public_comparisons(output, bricks=1)

    def test_default_matrix_counts_match_retained_coverage(self) -> None:
        """Accept the measured count at each default chain width."""
        for bricks, expected in DEFAULT_COMPARISONS:
            output = f"SPADE public comparisons={expected}\n"
            with self.subTest(bricks=bricks):
                self.assertEqual(
                    public_comparisons(
                        output, bricks=bricks, expected=expected
                    ),
                    expected,
                    msg="each default width should retain its exact count",
                )

    def test_default_matrix_count_drift_is_rejected(self) -> None:
        """Fail when default stimulus loses retained coverage."""
        for bricks, expected in DEFAULT_COMPARISONS:
            output = f"SPADE public comparisons={expected + 1}\n"
            with (
                self.subTest(bricks=bricks),
                self.assertRaises(
                    TopologyError,
                    msg="default aggregate-count drift must fail",
                ),
            ):
                public_comparisons(output, bricks=bricks, expected=expected)

    def test_retained_counts_apply_to_each_default_width(self) -> None:
        """Retain default checks in mixed and reordered matrices."""
        for bricks, expected in DEFAULT_COMPARISONS:
            with self.subTest(bricks=bricks):
                self.assertEqual(
                    retained_comparisons(bricks),
                    expected,
                    msg=(
                        "default widths should retain counts in mixed matrices"
                    ),
                )

    def test_custom_width_has_no_retained_count(self) -> None:
        """Allow a positive comparison count at a custom width."""
        self.assertIsNone(
            retained_comparisons(4),
            msg="a custom width should not invent a retained count",
        )


class ChainOutputTests(unittest.TestCase):
    """Check that PASS and comparison coverage are both required."""

    def test_rejects_a_missing_standalone_pass(self) -> None:
        """Fail even when a comparison count is present without PASS."""
        output = "SPADE public comparisons=705390\n"
        with self.assertRaises(
            TopologyError, msg="a chain without standalone PASS must fail"
        ):
            validated_comparisons(output, bricks=1)

    def test_accepts_pass_with_the_retained_count(self) -> None:
        """Return the exact default-width aggregate comparison count."""
        output = "PASS\nSPADE public comparisons=705390\n"
        self.assertEqual(
            validated_comparisons(output, bricks=1),
            705390,
            msg="a complete default chain should return its retained count",
        )


class MainTests(unittest.TestCase):
    """Check public CLI executable path handling."""

    def test_main_resolves_relative_tools_from_invocation_cwd(self) -> None:
        """Forward absolute tools and requested widths to each chain."""
        with tempfile.TemporaryDirectory() as directory:
            invocation = Path(directory).resolve()
            repo_root = invocation.parent / "repo"
            work = repo_root / "target/work"
            with (
                chdir(invocation),
                patch(
                    "spade.test.check_topology.__file__",
                    str(repo_root / "spade/test/check_topology.py"),
                ),
                patch(
                    "spade.test.check_topology.shutil.which",
                    return_value="bin/spade",
                ) as which,
                patch("spade.test.check_topology.check_mode") as check_mode,
                patch(
                    "spade.test.check_topology.check_packed_views.record_tools"
                ),
                patch("spade.test.check_topology.check_brick.resource_limits"),
                patch(
                    "spade.test.check_topology.tempfile.mkdtemp",
                    return_value=str(work),
                ),
                patch("spade.test.check_topology.Path.mkdir"),
                patch(
                    "spade.test.check_topology.sys.stdout",
                    new=io.StringIO(),
                ),
                patch(
                    "spade.test.check_topology.sys.argv",
                    [
                        "check_topology.py",
                        "--transpiler",
                        "transpiler",
                        "--spade",
                        "bin/spade",
                        "--bricks",
                        "3,1",
                    ],
                ),
            ):
                exit_code = check_topology.main()

            self.assertEqual(
                exit_code, 0, msg="the mocked public CLI should succeed"
            )
            which.assert_called_once_with("bin/spade")
            self.assertEqual(
                check_mode.call_count,
                2,
                msg="each requested chain width should be checked",
            )
            for index, bricks in enumerate((3, 1)):
                mode_call = check_mode.call_args_list[index]
                self.assertEqual(
                    mode_call.args,
                    (invocation / "transpiler",),
                    msg="the transpiler should resolve from invocation cwd",
                )
                self.assertEqual(
                    mode_call.kwargs,
                    {
                        "root": repo_root,
                        "work": work,
                        "spade": str(invocation / "bin/spade"),
                        "bricks": bricks,
                    },
                    msg=(
                        "each chain should receive absolute tools "
                        "and its width"
                    ),
                )


if __name__ == "__main__":
    unittest.main()
