#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Check constant packed connections through the CLI and real Spade."""

import argparse
import hashlib
import shutil
import sys
import tempfile
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING or __package__:
    from spade.test import check_generate, check_packed_views
else:
    import check_generate
    import check_packed_views


class ConnectivityError(RuntimeError):
    """A packed connection gate failed."""


def check_negative(transpiler: Path, *, root: Path, work: Path) -> None:
    """Keep unsupported selections and invalid drivers fail-closed."""
    cases = (
        (
            "dynamic",
            "assign q = d[i+:4];",
            "dynamic indexed part selects are not supported yet",
        ),
        (
            "runtime_width",
            "assign q = d[0+:i];",
            "i is not a constant",
        ),
        (
            "zero_width",
            "assign q = d[0+:0];",
            "indexed part select width must be in 1 to 8",
        ),
        (
            "outside",
            "assign q = d[7+:4];",
            "indexed part select is outside a descending packed dimension "
            "of 8 elements",
        ),
        (
            "overlap",
            "assign words[0]=d[3:0]; assign words[0]=d[7:4]; assign q=d[3:0];",
            "word 0 of words has two drivers",
        ),
        (
            "missing",
            "assign words[0]=d[3:0]; assign q=words[0];",
            "word 1 of words is never driven",
        ),
        (
            "width",
            "assign words[0]=i; assign words[1]=d[7:4]; assign q=words[0];",
            "word 0 of words needs a 4-bit value, but this value "
            "is 1 bits wide",
        ),
        (
            "cycle",
            "assign words[0]=words[1]; assign words[1]=words[0]; "
            "assign q=words[0];",
            "combinational loop through words_0",
        ),
    )
    for name, body, diagnostic in cases:
        source = work / f"{name}.sv"
        source.write_text(
            f"module {name}(input logic [7:0] d, input logic i, "
            "output logic [1:0][3:0] words, output logic [3:0] q);\n"
            + body
            + "\nendmodule\n",
            encoding="utf-8",
        )
        check_generate.require_rejection(
            transpiler,
            root=root,
            output=work / (name + "-rejected"),
            sources=[source],
            diagnostic=f"module {name}: {diagnostic}",
        )
    sys.stdout.write("PASS: eight public CLI packed-connection rejections\n")


def compile_sources(
    transpiler: Path, *, root: Path, work: Path, spade: str, source: Path
) -> Path:
    """Translate both fixtures and compile untouched Spade output."""
    generated = work / "generated"
    generated.mkdir()
    check_packed_views.run(
        [
            str(transpiler),
            "spade",
            str(generated),
            str(source),
            str(root / "spade/test/spade_indexed_storage.sv"),
        ],
        root=root,
    )
    verilog = work / "connectivity.v"
    check_packed_views.run(
        [
            spade,
            "--no-color",
            "-o",
            str(verilog),
            *map(str, sorted(generated.glob("*.spade"))),
        ],
        root=root,
    )
    return verilog


def compile_bench(verilog: Path, *, root: Path, work: Path) -> Path:
    """Compile public-port native and independent comparisons."""
    binary = work / "connectivity.vvp"
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            "tb_spade_packed_connectivity",
            "-o",
            str(binary),
            str(work.parent / "reference_spade_packed_connectivity.sv"),
            str(work.parent / "reference_spade_indexed_storage.sv"),
            str(verilog),
            str(root / "spade/test/tb_spade_packed_connectivity.sv"),
        ],
        root=root,
    )
    return binary


def check_netlists(verilog: Path, *, root: Path) -> None:
    """Require warning-fatal synthesis and regenerated-netlist lint."""
    for name in ("spade_packed_connectivity", "spade_indexed_storage"):
        check_packed_views.run(
            [
                "yosys",
                "-Q",
                "-q",
                "-e",
                ".*",
                "-p",
                "read_verilog -sv connectivity.v; "
                f"hierarchy -check -top {name}; synth -top {name}; "
                "check -assert; clean -purge; splitnets -ports; "
                f"check -assert; write_verilog -noattr {name}.sv",
            ],
            root=verilog.parent,
        )
        check_packed_views.run(
            [
                "verilator",
                "--lint-only",
                "-Wall",
                "--top-module",
                name,
                str(verilog.with_name(name + ".sv")),
            ],
            root=root,
        )


def check_mutation(
    transpiler: Path, *, root: Path, work: Path, spade: str, source: Path
) -> None:
    """Require detection of a retranslated wrong indexed offset."""
    mutation = work / "mutation"
    mutation.mkdir()
    text = source.read_text(encoding="utf-8")
    original = "assign words[0] = data[0+:4];"
    if text.count(original) != 1:
        message = "Expected one indexed offset to mutate"
        raise ConnectivityError(message)
    changed = mutation / source.name
    changed.write_text(
        text.replace(original, "assign words[0] = data[4+:4];"),
        encoding="utf-8",
    )
    verilog = compile_sources(
        transpiler, root=root, work=mutation, spade=spade, source=changed
    )
    binary = compile_bench(verilog, root=root, work=mutation)
    result = check_packed_views.invoke(["vvp", "-N", str(binary)], root=root)
    if (
        result.returncode != 1
        or "FAIL: packed connectivity differs from native RTL"
        not in result.stdout
        or result.stderr
        or "PASS" in result.stdout.splitlines()
    ):
        message = "Packed-connection bench did not reject the offset mutation"
        raise ConnectivityError(message)
    sys.stdout.write("PASS: retranslated indexed-offset mutation rejected\n")


def check(transpiler: Path, *, root: Path, work: Path, spade: str) -> None:
    """Run rejection, compilation, simulation and mutation gates."""
    check_negative(transpiler, root=root, work=work)
    check_generate.check_targets(transpiler, root=root, work=work)
    check_packed_views.check_existing_leaves(transpiler, root=root, work=work)
    fixtures = [
        root / "spade/test" / (name + ".sv")
        for name in ("spade_packed_connectivity", "spade_indexed_storage")
    ]
    manifest = "".join(
        hashlib.sha256(path.read_bytes()).hexdigest()
        + "  "
        + str(path.relative_to(root))
        + "\n"
        for path in [
            *fixtures,
            root / "spade/test/tb_spade_packed_connectivity.sv",
        ]
    )
    (work / "fixtures.sha256").write_text(manifest, encoding="utf-8")
    for fixture in fixtures:
        text = fixture.read_text(encoding="utf-8")
        original = "module " + fixture.stem + " ("
        if text.count(original) != 1:
            message = f"Expected one module header in {fixture}"
            raise ConnectivityError(message)
        (work / ("reference_" + fixture.name)).write_text(
            text.replace(original, "module reference_" + fixture.stem + " ("),
            encoding="utf-8",
        )
        check_packed_views.run(
            [
                "verilator",
                "--lint-only",
                "-Wall",
                "--top-module",
                fixture.stem,
                str(fixture),
            ],
            root=root,
        )
    baseline = work / "baseline"
    baseline.mkdir()
    verilog = compile_sources(
        transpiler, root=root, work=baseline, spade=spade, source=fixtures[0]
    )
    binary = compile_bench(verilog, root=root, work=baseline)
    output = check_packed_views.run(["vvp", "-N", str(binary)], root=root)
    if "PASS" not in output.splitlines():
        message = "Packed-connection co-simulation did not reach PASS"
        raise ConnectivityError(message)
    check_netlists(verilog, root=root)
    check_mutation(
        transpiler, root=root, work=work, spade=spade, source=fixtures[0]
    )


def main() -> int:
    """Keep generated sources, hashes and artifacts under target/."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", required=True, type=Path)
    parser.add_argument("--spade", default="spade")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    compiler = shutil.which(args.spade)
    if compiler is None:
        message = f"Spade compiler not found: {args.spade}"
        raise ConnectivityError(message)
    (root / "target").mkdir(exist_ok=True)
    work = Path(
        tempfile.mkdtemp(prefix="spade-connectivity-", dir=root / "target")
    )
    check(args.transpiler.resolve(), root=root, work=work, spade=compiler)
    sys.stdout.write(f"PASS: Spade packed connectivity; artifacts in {work}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
