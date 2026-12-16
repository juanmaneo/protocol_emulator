#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Validate constant generate specialization through the public CLI."""

import argparse
import hashlib
import shutil
import sys
import tempfile
from pathlib import Path
from typing import TYPE_CHECKING

# Direct scripts resolve siblings; namespace imports use the repo root.
if TYPE_CHECKING or __package__:
    from spade.test import check_brick, check_packed_views
else:
    import check_brick
    import check_packed_views


class GenerateError(RuntimeError):
    """A generate specialization or rejection gate failed."""


def require_rejection(
    transpiler: Path,
    *,
    root: Path,
    output: Path,
    sources: list[Path],
    diagnostic: str,
) -> None:
    """Require the exact CLI error and no partially emitted sources."""
    output.mkdir()
    result = check_packed_views.invoke(
        [str(transpiler), "spade", str(output), *map(str, sources)],
        root=root,
    )
    if (
        result.returncode != 1
        or result.stdout
        or result.stderr != diagnostic + "\n"
    ):
        message = f"Expected rejection {diagnostic!r}, got {result!r}"
        raise GenerateError(message)
    if list(output.iterdir()):
        message = f"Rejected translation emitted partial output in {output}"
        raise GenerateError(message)


def check_negative(transpiler: Path, *, root: Path, work: Path) -> None:
    """Reject invalid scopes, branches and constant expressions."""
    cases = (
        ("runtime", "if (a) assign y=a;", "a is not a constant"),
        (
            "unknown",
            "if (1'bx) assign y=a;",
            "1'bx has a digit that is not a number; "
            "x, z and ? are not supported",
        ),
        (
            "leak",
            "if (1) begin : s wire hidden=a; end assign y=hidden;",
            "hidden is not declared",
        ),
        (
            "sibling",
            "if (1) begin : s wire hidden=a; end "
            "if (1) begin : t assign y=hidden; end",
            "hidden is not declared",
        ),
        (
            "selected",
            "if (0) assign y=a; else always_comb if(a) y=a;",
            "always_comb does not assign y on every path",
        ),
        (
            "duplicate",
            "if (1) assign y=a; if (1) assign y=~a;",
            "y has two drivers",
        ),
        (
            "shadow",
            "localparam bit FLAG=1'b1; if (1) begin : s "
            "wire FLAG=a; if (FLAG) assign y=a; end",
            "FLAG is not a constant",
        ),
        (
            "overflow",
            "if (2147483647+1) assign y=a;",
            "constant arithmetic overflow in +",
        ),
    )
    header = (
        (root / "spade/test/spade_generate.sv")
        .read_text(encoding="utf-8")
        .splitlines()[:2]
    )
    for name, body, diagnostic in cases:
        source = work / f"{name}.sv"
        source.write_text(
            "\n".join(header)
            + f"\nmodule {name}(input logic a, output logic y);\n"
            + body
            + "\nendmodule\n",
            encoding="utf-8",
        )
        require_rejection(
            transpiler,
            root=root,
            output=work / (name + "-rejected"),
            sources=[source],
            diagnostic=f"module {name}: {diagnostic}",
        )
    sys.stdout.write("PASS: eight public CLI negative generate cases\n")


def check_targets(transpiler: Path, *, root: Path, work: Path) -> None:
    """Probe full targets and retain their input hashes."""
    files = sorted((root / "systemverilog/rtl").glob("*.sv"))
    hashes = "".join(
        hashlib.sha256(path.read_bytes()).hexdigest()
        + "  "
        + str(path.relative_to(root))
        + "\n"
        for path in files
    )
    (work / "rtl.sha256").write_text(hashes, encoding="utf-8")
    check_packed_views.run(
        [str(transpiler), "parse", *map(str, files)], root=root
    )
    rtl = root / "systemverilog/rtl"
    leaves = [
        rtl / f"{name}.sv"
        for name in (
            "pe_pkg",
            "pe_alu_slice",
            "pe_nibble",
            "pe_instruction_memory_bank",
            "pe_instruction_memory",
        )
    ]
    for name in ("pe_nibble", "pe_instruction_memory"):
        output = work / name
        output.mkdir()
        dependencies = (
            leaves[:3] if name == "pe_nibble" else [leaves[0], *leaves[3:]]
        )
        check_packed_views.run(
            [str(transpiler), "spade", str(output), *map(str, dependencies)],
            root=root,
        )
    for name in ("protocol_emulator", "pe_cpu32"):
        target = rtl / f"{name}.sv"
        dependencies = [target, *leaves]
        if name == "pe_cpu32":
            dependencies.append(rtl / "protocol_emulator.sv")
        output = work / name
        output.mkdir()
        check_packed_views.run(
            [str(transpiler), "spade", str(output), *map(str, dependencies)],
            root=root,
        )
    target = rtl / "br_brick.sv"
    require_rejection(
        transpiler,
        root=root,
        output=work / "br_brick",
        # Probe only the brick's own dependency closure.
        sources=[
            target,
            rtl / "pe_pkg.sv",
            *[
                rtl / f"{name}.sv"
                for name in check_brick.MODULES
                if name != "br_brick"
            ],
        ],
        diagnostic="module br_brick: module "
        "RM_IHPSG13_1P_64x16_c2 is not in the sources",
    )
    sys.stdout.write(
        "PASS: four canonical translations and default-mode SRAM rejection\n"
    )


def check_mode(
    transpiler: Path, *, root: Path, work: Path, spade: str, enabled: int
) -> None:
    """Compile both branches and compare state against native RTL."""
    mode = work / f"mode-{enabled}"
    mode.mkdir()
    text = (root / "spade/test/spade_generate.sv").read_text(encoding="utf-8")
    default = "parameter bit ENABLE = 1'b1"
    if text.count(default) != 1:
        message = "Expected exactly one ENABLE default in generate fixture"
        raise GenerateError(message)
    specialized = text.replace(default, f"parameter bit ENABLE = 1'b{enabled}")
    source = mode / "spade_generate.sv"
    source.write_text(specialized, encoding="utf-8")
    reference = mode / "reference_spade_generate.sv"
    reference.write_text(
        specialized.replace(
            "module spade_generate #(", "module reference_spade_generate #("
        ),
        encoding="utf-8",
    )
    generated = mode / "generated"
    generated.mkdir()
    check_packed_views.run(
        [str(transpiler), "spade", str(generated), str(source)], root=root
    )
    verilog = mode / "generate.v"
    check_packed_views.run(
        [
            spade,
            "--no-color",
            "-o",
            str(verilog),
            str(generated / "spade_generate.spade"),
        ],
        root=root,
    )
    check_packed_views.run(
        [
            "verilator",
            "--lint-only",
            "-Wall",
            "--top-module",
            "spade_generate",
            str(source),
        ],
        root=root,
    )
    binary = mode / "generate.vvp"
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            "tb_spade_generate",
            f"-Ptb_spade_generate.ENABLE={enabled}",
            "-o",
            str(binary),
            str(reference),
            str(verilog),
            str(root / "spade/test/tb_spade_generate.sv"),
        ],
        root=root,
    )
    output = check_packed_views.run(["vvp", "-N", str(binary)], root=root)
    if "PASS" not in output.splitlines():
        message = "Generate co-simulation did not reach standalone PASS"
        raise GenerateError(message)
    netlists = mode / "netlists"
    netlists.mkdir()
    check_packed_views.run(
        [
            "yosys",
            "-Q",
            "-q",
            "-e",
            ".*",
            "-p",
            "read_verilog -sv generate.v; "
            "hierarchy -check -top spade_generate; "
            "synth -top spade_generate; check -assert; clean -purge; "
            "splitnets -ports; check -assert; "
            "write_verilog -noattr netlists/spade_generate.sv",
        ],
        root=mode,
    )
    check_packed_views.run(
        [
            "verilator",
            "--lint-only",
            "-Wall",
            "--top-module",
            "spade_generate",
            str(netlists / "spade_generate.sv"),
        ],
        root=root,
    )


def check_mutation(
    transpiler: Path, *, root: Path, work: Path, spade: str
) -> None:
    """Ensure the bench detects a wrong selected-branch expression."""
    mode = work / "mode-0"
    mutation = work / "mutation"
    mutation.mkdir()
    text = (mode / "spade_generate.sv").read_text(encoding="utf-8")
    original = "wire [3:0] temporary = a ^ b;"
    if text.count(original) != 1:
        message = "Expected exactly one selected expression to mutate"
        raise GenerateError(message)
    source = mutation / "spade_generate.sv"
    source.write_text(
        text.replace(original, "wire [3:0] temporary = a & b;"),
        encoding="utf-8",
    )
    generated = mutation / "generated"
    generated.mkdir()
    check_packed_views.run(
        [str(transpiler), "spade", str(generated), str(source)], root=root
    )
    verilog = mutation / "generate.v"
    check_packed_views.run(
        [
            spade,
            "--no-color",
            "-o",
            str(verilog),
            str(generated / "spade_generate.spade"),
        ],
        root=root,
    )
    binary = mutation / "generate.vvp"
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            "tb_spade_generate",
            "-Ptb_spade_generate.ENABLE=0",
            "-o",
            str(binary),
            str(mode / "reference_spade_generate.sv"),
            str(verilog),
            str(root / "spade/test/tb_spade_generate.sv"),
        ],
        root=root,
    )
    result = check_packed_views.invoke(["vvp", "-N", str(binary)], root=root)
    if (
        result.returncode != 1
        or "FAIL: generate branch/scope differs from native RTL"
        not in result.stdout
    ):
        message = (
            "Generate bench failed to reject the selected-branch mutation"
        )
        raise GenerateError(message)
    sys.stdout.write("PASS: selected-branch mutation rejected\n")


def main() -> int:
    """Keep all generated inputs and tool artifacts beneath target/."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", required=True, type=Path)
    parser.add_argument("--spade", default="spade")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    compiler = shutil.which(args.spade)
    if compiler is None:
        message = f"Spade compiler not found: {args.spade}"
        raise GenerateError(message)
    (root / "target").mkdir(exist_ok=True)
    work = Path(
        tempfile.mkdtemp(prefix="spade-generate-", dir=root / "target")
    )
    transpiler = args.transpiler.resolve()
    check_negative(transpiler, root=root, work=work)
    check_targets(transpiler, root=root, work=work)
    for enabled in (0, 1):
        check_mode(
            transpiler,
            root=root,
            work=work,
            spade=compiler,
            enabled=enabled,
        )
    check_mutation(transpiler, root=root, work=work, spade=compiler)
    sys.stdout.write(
        f"PASS: Spade conditional generate; artifacts in {work}\n"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
