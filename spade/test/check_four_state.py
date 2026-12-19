#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# ruff: file-ignore[unsorted-imports] -- coding rules require one name per line.
"""Characterize Spade controls against four-state RTL."""

import argparse
import hashlib
import os
import shutil
import sys
import tempfile
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING or __package__:
    from spade.test import check_canonical
    from spade.test import check_packed_views
else:
    import check_canonical
    import check_packed_views


class FourStateError(RuntimeError):
    """A four-state characterization or tool invocation failed."""


def checked_metric(output: str, *, name: str, expected: str) -> str:
    """Return one exact summary record for a metric."""
    records = [line for line in output.splitlines() if name in line]
    if records != [expected]:
        message = f"Expected only {expected!r} for {name!r}, got {records!r}"
        raise FourStateError(message)
    return expected


def validate_output(output: str) -> None:
    """Require retained combinational metrics and one PASS."""
    known_summary = (
        "PASS: known-control comparisons=128 "
        "not-fully-known-control characterizations=896"
    )
    expected_metrics = (
        ("known-control comparisons", known_summary),
        ("not-fully-known-control characterizations", known_summary),
        (
            "procedural_if mismatches",
            "EXPECTED LIMITATION: procedural_if mismatches=384",
        ),
        (
            "procedural_case mismatches",
            "EXPECTED LIMITATION: procedural_case mismatches=576",
        ),
        ("ternary mismatches", "OBSERVED: ternary mismatches=0"),
        (
            "single-bit direct mismatches",
            "OBSERVED: single-bit direct mismatches=0",
        ),
    )
    for name, expected in expected_metrics:
        checked_metric(output, name=name, expected=expected)
    if output.splitlines().count("PASS") != 1:
        message = "Four-state bench must emit one standalone PASS"
        raise FourStateError(message)


def main() -> int:
    """Translate publicly and retain simulation evidence."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", required=True, type=Path)
    parser.add_argument("--spade", default=os.environ.get("SPADE", "spade"))
    args = parser.parse_args()
    compiler = shutil.which(args.spade)
    if compiler is None:
        parser.error(
            f"Spade compiler not found: {args.spade}; "
            "set SPADE to the project-pinned Spade 0.21 binary"
        )
    compiler_path = Path(compiler).resolve()
    transpiler = args.transpiler.resolve()

    root = Path(__file__).resolve().parents[2]
    (root / "target").mkdir(exist_ok=True)
    work = Path(
        tempfile.mkdtemp(prefix="spade-four-state-", dir=root / "target")
    )
    source = root / "spade/test/spade_four_state.sv"
    bench = root / "spade/test/tb_spade_four_state.sv"
    check_packed_views.record_tools(
        work, transpiler=transpiler, compiler=compiler_path
    )
    (work / "sources.sha256").write_text(
        "".join(
            f"{hashlib.sha256(path.read_bytes()).hexdigest()}  "
            f"{path.relative_to(root)}\n"
            for path in (source, bench)
        ),
        encoding="utf-8",
    )
    references = check_canonical.reference_sources(
        [source], work=work, modules=("spade_four_state",)
    )
    check_packed_views.run(
        ["verilator", "--lint-only", "-Wall", str(source)], root=root
    )
    check_packed_views.run(
        [
            "yosys",
            "-Q",
            "-q",
            "-e",
            ".*",
            "-p",
            f"read_verilog -sv {source}; "
            "hierarchy -check -top spade_four_state; "
            "proc; opt_clean; check -assert",
        ],
        root=root,
    )

    generated = work / "generated"
    generated.mkdir()
    check_packed_views.run(
        [
            str(transpiler),
            "spade",
            str(generated),
            str(source),
        ],
        root=root,
    )
    verilog = work / "canonical.v"
    check_packed_views.run(
        [
            str(compiler_path),
            "--no-color",
            "-o",
            str(verilog),
            *map(str, sorted(generated.glob("*.spade"))),
        ],
        root=root,
    )
    binary = work / "four_state.vvp"
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            "tb_spade_four_state",
            "-o",
            str(binary),
            *map(str, references),
            str(verilog),
            str(bench),
        ],
        root=root,
    )
    output = check_packed_views.run(["vvp", "-N", str(binary)], root=root)
    (work / "simulation.log").write_text(output, encoding="utf-8")
    validate_output(output)
    check_canonical.check_netlist(verilog, root=root, top="spade_four_state")
    sys.stdout.write(
        "PASS: four-state characterization with explicit "
        "not-fully-known-control limitations; "
        f"artifacts in {work}\n"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
