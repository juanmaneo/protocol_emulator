#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Check compiled Veryl array indices and prefix net semantics."""

import argparse
import re
import shutil
import sys
import tempfile
from contextlib import chdir
from pathlib import Path
from typing import TYPE_CHECKING

# Direct scripts resolve siblings; namespace imports use the repo root.
if TYPE_CHECKING or __package__:
    from ocaml.transpiler.test.check_error_checks import run_simulator
else:
    from check_error_checks import run_simulator


def run(command: list[str], *, cwd: Path) -> str:
    """Run a tool and reject nonzero exits or warning diagnostics."""
    sys.stdout.write("RUN " + " ".join(command) + "\n")
    sys.stdout.flush()
    with chdir(cwd):
        result = run_simulator(command, check=False)
    output = result.stdout + result.stderr
    sys.stdout.write(output)
    sys.stdout.flush()
    result.check_returncode()
    if re.search(r"\b(warning|error|fatal|sorry)\b", output, re.IGNORECASE):
        message = f"Unexpected tool diagnostic: {command[0]}"
        raise RuntimeError(message)
    return output


def build_project(project: Path) -> None:
    """Check formatting convergence, then compile generated sources."""
    # Veryl 0.23 wraps long grid indices before realigning on pass two.
    run(["veryl", "fmt"], cwd=project)
    run(["veryl", "fmt"], cwd=project)
    run(["veryl", "fmt", "--check"], cwd=project)
    run(["veryl", "build"], cwd=project)


def check(transpiler: Path, *, work: Path, root: Path) -> None:
    """Test parameters, array indices, and four-state prefix values."""
    tests = root / "ocaml/transpiler/test"
    project = work / "veryl"
    sources = project / "src"
    sources.mkdir(parents=True)
    for name in ("Veryl.toml", "Veryl.lock"):
        shutil.copyfile(root / "veryl" / name, project / name)
    fixture = tests / "veryl_prefix.sv"
    leaf = tests / "veryl_prefix_leaf.sv"
    storage = tests / "veryl_storage.sv"
    run(
        [
            str(transpiler),
            "veryl",
            str(sources),
            str(fixture),
            str(leaf),
            str(storage),
            str(tests / "veryl_constant_controls.sv"),
        ],
        cwd=root,
    )
    build_project(project)
    text = (project / "sv/veryl_prefix.sv").read_text()
    if not re.search(r"\bassign\s+prefix\[", text):
        message = "Partial prefix drivers must remain continuous"
        raise RuntimeError(message)
    if re.search(r"\balways_comb\s+prefix\[", text):
        message = "Partial prefix drivers became procedural"
        raise RuntimeError(message)

    reference = work / "reference_prefix.sv"
    reference.write_text(
        fixture.read_text()
        .replace("module veryl_prefix #(", "module reference_prefix #(", 1)
        .replace("veryl_prefix_leaf", "reference_prefix_leaf")
    )
    reference_leaf = work / "reference_prefix_leaf.sv"
    reference_leaf.write_text(
        leaf.read_text().replace("veryl_prefix_leaf", "reference_prefix_leaf")
    )
    binary = work / "prefix.vvp"
    run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            "systemverilog/tools/timescale.f",
            "-s",
            "tb_veryl_prefix",
            "-o",
            str(binary),
            str(reference),
            str(reference_leaf),
            str(project / "sv/veryl_prefix.sv"),
            str(project / "sv/veryl_prefix_leaf.sv"),
            str(tests / "tb_veryl_prefix.sv"),
        ],
        cwd=root,
    )
    output = run(["vvp", "-N", str(binary)], cwd=root)
    if "PASS" not in output.splitlines():
        message = "Prefix regression did not reach its PASS marker"
        raise RuntimeError(message)

    reference_storage = work / "reference_storage.sv"
    reference_storage.write_text(
        storage.read_text().replace(
            "module veryl_storage", "module reference_storage", 1
        )
    )
    storage_binary = work / "storage.vvp"
    run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            "systemverilog/tools/timescale.f",
            "-s",
            "tb_veryl_storage",
            "-o",
            str(storage_binary),
            str(reference_storage),
            str(project / "sv/veryl_storage.sv"),
            str(tests / "tb_veryl_storage.sv"),
        ],
        cwd=root,
    )
    storage_output = run(["vvp", "-N", str(storage_binary)], cwd=root)
    if "PASS" not in storage_output.splitlines():
        message = "Storage regression did not reach its PASS marker"
        raise RuntimeError(message)

    check_constant_controls(work=work, root=root, project=project)


def check_constant_controls(*, work: Path, root: Path, project: Path) -> None:
    """Compile and simulate constant/registered generate branches."""
    tests = root / "ocaml/transpiler/test"
    controls = tests / "veryl_constant_controls.sv"
    reference_controls = work / "reference_constant_controls.sv"
    reference_controls.write_text(
        controls.read_text()
        .replace(
            "module veryl_constant_controls",
            "module reference_constant_controls",
            1,
        )
        .replace("veryl_prefix_leaf", "reference_prefix_leaf")
    )
    for width in (3, 8, 17):
        controls_binary = work / f"constant-controls-{width}.vvp"
        run(
            [
                "iverilog",
                "-g2012",
                "-Wall",
                "-c",
                "systemverilog/tools/timescale.f",
                "-s",
                "tb_veryl_constant_controls",
                f"-Ptb_veryl_constant_controls.W={width}",
                "-o",
                str(controls_binary),
                str(reference_controls),
                str(work / "reference_prefix_leaf.sv"),
                str(project / "sv/veryl_constant_controls.sv"),
                str(project / "sv/veryl_prefix_leaf.sv"),
                str(tests / "tb_veryl_constant_controls.sv"),
            ],
            cwd=root,
        )
        controls_output = run(["vvp", "-N", str(controls_binary)], cwd=root)
        if "PASS" not in controls_output.splitlines():
            message = f"Constant-control regression W={width} missed PASS"
            raise RuntimeError(message)


def check_production(transpiler: Path, *, work: Path, root: Path) -> None:
    """Exercise production CPU/eTPU prefixes through public ports."""
    project = work / "production"
    sources = project / "src"
    sources.mkdir(parents=True)
    for name in ("Veryl.toml", "Veryl.lock"):
        shutil.copyfile(root / "veryl" / name, project / name)
    rtl = root / "systemverilog/rtl"
    run(
        [
            str(transpiler),
            "veryl",
            str(sources),
            *map(str, sorted(rtl.glob("*.sv"))),
            str(
                root / "systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv"
            ),
        ],
        cwd=root,
    )
    build_project(project)
    run(["veryl", "fmt", "--check"], cwd=root / "veryl")
    generated_sources = sorted(sources.glob("*.veryl"))
    for generated in generated_sources:
        checked_in = root / "veryl/src" / generated.name
        if generated.read_bytes() != checked_in.read_bytes():
            message = f"Stale generated Veryl source: {checked_in}"
            raise RuntimeError(message)
    sys.stdout.write(
        f"PASS: {len(generated_sources)} formatted generated sources "
        "match checked-in Veryl\n"
    )
    tests = root / "ocaml/transpiler/test"
    cpu_sources = (
        "pe_pkg.sv",
        "pe_alu_slice.sv",
        "pe_nibble.sv",
        "pe_instruction_memory_bank.sv",
        "pe_instruction_memory.sv",
        "protocol_emulator.sv",
    )
    for label, design in (("rtl", rtl), ("veryl", project / "sv")):
        for top, parameter, values, filenames in (
            ("tb_veryl_cpu_prefix", "SLICES", (2, 3, 5, 8), cpu_sources),
            ("tb_veryl_etpu_prefix", "ACC_W", (8, 17, 24, 32), ("etpu.sv",)),
        ):
            for value in values:
                binary = work / f"{label}-{top}-{value}.vvp"
                run(
                    [
                        "iverilog",
                        "-g2012",
                        "-Wall",
                        "-c",
                        "systemverilog/tools/timescale.f",
                        "-s",
                        top,
                        f"-P{top}.{parameter}={value}",
                        "-o",
                        str(binary),
                        *[str(design / name) for name in filenames],
                        str(tests / f"{top}.sv"),
                    ],
                    cwd=root,
                )
                output = run(["vvp", "-N", str(binary)], cwd=root)
                if "PASS" not in output.splitlines():
                    message = f"{label} {top} {value} missed its PASS marker"
                    raise RuntimeError(message)


def main() -> int:
    """Run with the built public CLI supplied through --transpiler."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", required=True, type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[3]
    with tempfile.TemporaryDirectory(prefix="veryl-prefix-") as directory:
        work = Path(directory)
        check(args.transpiler.resolve(), work=work, root=root)
        check_production(args.transpiler.resolve(), work=work, root=root)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
