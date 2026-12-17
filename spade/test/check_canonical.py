#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Co-simulate full canonical nibbles and instruction memory."""

import argparse
import hashlib
import re
import shutil
import sys
import tempfile
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING or __package__:
    from spade.test import check_packed_views
else:
    import check_packed_views


NIBBLE_PORT_COUNT = 35


class CanonicalError(RuntimeError):
    """A full-module comparison or mutation check failed."""


def compile_sources(
    transpiler: Path,
    *,
    root: Path,
    work: Path,
    spade: str,
    sources: list[Path],
) -> Path:
    """Translate the closure and compile every emitted entity."""
    generated = work / "generated"
    generated.mkdir()
    check_packed_views.run(
        [str(transpiler), "spade", str(generated), *map(str, sources)],
        root=root,
    )
    verilog = work / "canonical.v"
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


def check_netlist(verilog: Path, *, root: Path, top: str) -> None:
    """Synthesize raw output and lint a regenerated flat netlist."""
    netlists = verilog.parent / "netlists"
    netlists.mkdir()
    netlist = netlists / (top + ".sv")
    check_packed_views.run(
        [
            "yosys",
            "-Q",
            "-q",
            "-e",
            ".*",
            "-p",
            f"read_verilog -sv canonical.v; hierarchy -check -top {top}; "
            f"synth -flatten -top {top}; check -assert; clean -purge; "
            # Disabled parameters leave unused public inputs. Drop them
            # only from the lint netlist, not raw co-simulation HDL.
            f"rmports; clean -purge; splitnets -ports; clean -purge; "
            f"rmports; clean -purge; check -assert; "
            f"write_verilog -noattr netlists/{top}.sv",
        ],
        root=verilog.parent,
    )
    check_packed_views.run(
        [
            "verilator",
            "--lint-only",
            "-Wall",
            "--top-module",
            top,
            str(netlist),
        ],
        root=root,
    )


def simulate(
    verilog: Path,
    *,
    root: Path,
    references: list[Path],
    parameters: list[str],
    mutation: bool = False,
) -> None:
    """Require native/model agreement, or a caught source mutation."""
    top = references[-1].stem.removeprefix("reference_")
    bench = "tb_spade_" + top.removeprefix("pe_")
    binary = verilog.with_suffix(".vvp")
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            bench,
            *[f"-P{bench}.{parameter}" for parameter in parameters],
            "-o",
            str(binary),
            str(root / "systemverilog/rtl/pe_pkg.sv"),
            *map(str, references),
            str(verilog),
            str(root / "spade/test" / (bench + ".sv")),
        ],
        root=root,
    )
    if mutation:
        result = check_packed_views.invoke(
            ["vvp", "-N", str(binary)], root=root
        )
        if (
            result.returncode != 1
            or "FAIL: full nibble mismatch" not in result.stdout
        ):
            message = "Full nibble bench did not catch source-select mutation"
            raise CanonicalError(message)
        sys.stdout.write("PASS: full nibble source-select mutation rejected\n")
    else:
        output = check_packed_views.run(["vvp", "-N", str(binary)], root=root)
        if "PASS" not in output.splitlines():
            message = f"Full {top} bench did not reach standalone PASS"
            raise CanonicalError(message)


def reference_sources(
    sources: list[Path], *, work: Path, modules: tuple[str, ...]
) -> list[Path]:
    """Rename native modules and their instances, not their behavior."""
    references = []
    for source in sources:
        if source.stem not in modules:
            continue
        text = source.read_text(encoding="utf-8")
        for name in modules:
            text = re.sub(r"\b" + name + r"\b", "reference_" + name, text)
        reference = work / ("reference_" + source.name)
        reference.write_text(text, encoding="utf-8")
        references.append(reference)
    return references


def nibble_wrapper(canonical: Path) -> str:
    """Copy public ports into a parent with a parameterized child."""
    header, separator, _ = canonical.read_text(encoding="utf-8").partition(
        ");"
    )
    ports = re.findall(
        r"^\s*(?:input|output)\s+logic[^\n]*?\b(\w+)\s*(?:,|$)",
        header,
        re.MULTILINE,
    )
    if (
        not separator
        or header.count("module pe_nibble #(") != 1
        or len(ports) != NIBBLE_PORT_COUNT
    ):
        message = "Canonical nibble header drifted"
        raise CanonicalError(message)
    return (
        header.replace("module pe_nibble #(", "module canonical_nibble #(")
        + ");\npe_nibble #(.HAS_IMM(HAS_IMM), .HAS_OPC(HAS_OPC)) nested("
        + ", ".join(f".{name}({name})" for name in ports)
        + ");\nendmodule\n"
    )


def check_nibble(
    transpiler: Path, *, root: Path, work: Path, spade: str
) -> None:
    """Exercise both parameters and all source/writeback selects."""
    rtl = root / "systemverilog/rtl"
    canonical = rtl / "pe_nibble.sv"
    sources = [rtl / "pe_pkg.sv", rtl / "pe_alu_slice.sv", canonical]
    references = reference_sources(
        sources, work=work, modules=("pe_alu_slice", "pe_nibble")
    )
    wrapper = nibble_wrapper(canonical)
    for has_imm, has_opc in ((0, 0), (0, 1), (1, 0), (1, 1)):
        mode = work / f"nibble-{has_imm}-{has_opc}"
        mode.mkdir()
        text = wrapper
        for name, value in (("HAS_IMM", has_imm), ("HAS_OPC", has_opc)):
            original = f"parameter bit {name} = 1'b1"
            if text.count(original) != 1:
                message = f"Canonical parameter default drifted: {name}"
                raise CanonicalError(message)
            text = text.replace(original, f"parameter bit {name} = 1'b{value}")
        source = mode / "canonical_nibble.sv"
        source.write_text(text, encoding="utf-8")
        private_sources = [*sources, source]
        check_packed_views.run(
            [
                "verilator",
                "--lint-only",
                "-Wall",
                "--top-module",
                "canonical_nibble",
                *map(str, private_sources),
            ],
            root=root,
        )
        verilog = compile_sources(
            transpiler,
            root=root,
            work=mode,
            spade=spade,
            sources=private_sources,
        )
        simulate(
            verilog,
            root=root,
            references=references,
            parameters=[f"HAS_IMM={has_imm}", f"HAS_OPC={has_opc}"],
        )
        check_netlist(verilog, root=root, top="canonical_nibble")
    mutation = work / "nibble-mutation"
    mutation.mkdir()
    text = canonical.read_text(encoding="utf-8")
    original = "alu_s = op_a;"
    if text.count(original) != 1:
        message = "Expected one default source-select expression to mutate"
        raise CanonicalError(message)
    source = mutation / canonical.name
    source.write_text(
        text.replace(original, "alu_s = op_b;"), encoding="utf-8"
    )
    adapter = mutation / "canonical_nibble.sv"
    adapter.write_text(wrapper, encoding="utf-8")
    wrong = compile_sources(
        transpiler,
        root=root,
        work=mutation,
        spade=spade,
        sources=[*sources[:-1], source, adapter],
    )
    simulate(
        wrong,
        root=root,
        references=references,
        parameters=["HAS_IMM=1", "HAS_OPC=1"],
        mutation=True,
    )


def check_memory(
    transpiler: Path, *, root: Path, work: Path, spade: str
) -> None:
    """Check eight banks, including initially unknown words."""
    mode = work / "instruction-memory"
    mode.mkdir()
    rtl = root / "systemverilog/rtl"
    sources = [
        rtl / "pe_pkg.sv",
        rtl / "pe_instruction_memory_bank.sv",
        rtl / "pe_instruction_memory.sv",
    ]
    references = reference_sources(
        sources,
        work=mode,
        modules=("pe_instruction_memory_bank", "pe_instruction_memory"),
    )
    check_packed_views.run(
        [
            "verilator",
            "--lint-only",
            "-Wall",
            "--top-module",
            "pe_instruction_memory",
            *map(str, sources),
        ],
        root=root,
    )
    verilog = compile_sources(
        transpiler, root=root, work=mode, spade=spade, sources=sources
    )
    simulate(
        verilog,
        root=root,
        references=references,
        parameters=[],
    )
    check_netlist(verilog, root=root, top="pe_instruction_memory")


def check_wide(
    transpiler: Path, *, root: Path, work: Path, spade: str
) -> None:
    """Check wide fills, slices, casts and process source ordering."""
    mode = work / "wide-values"
    mode.mkdir()
    source = root / "spade/test/wide_values.sv"
    references = reference_sources(
        [source], work=mode, modules=("wide_values",)
    )
    check_packed_views.run(
        ["verilator", "--lint-only", "-Wall", str(source)], root=root
    )
    verilog = compile_sources(
        transpiler, root=root, work=mode, spade=spade, sources=[source]
    )
    simulate(verilog, root=root, references=references, parameters=[])
    check_netlist(verilog, root=root, top="wide_values")


def main() -> int:
    """Retain canonical inputs and tool artifacts under target/."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", required=True, type=Path)
    parser.add_argument("--spade", default="spade")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    compiler = shutil.which(args.spade)
    if compiler is None:
        message = f"Spade compiler not found: {args.spade}"
        raise CanonicalError(message)
    work = Path(
        tempfile.mkdtemp(prefix="spade-canonical-", dir=root / "target")
    )
    paths = sorted((root / "systemverilog/rtl").glob("*.sv"))
    (work / "rtl.sha256").write_text(
        "".join(
            hashlib.sha256(path.read_bytes()).hexdigest()
            + "  "
            + str(path.relative_to(root))
            + "\n"
            for path in paths
        ),
        encoding="utf-8",
    )
    transpiler = args.transpiler.resolve()
    check_nibble(transpiler, root=root, work=work, spade=compiler)
    check_memory(transpiler, root=root, work=work, spade=compiler)
    check_wide(transpiler, root=root, work=work, spade=compiler)
    sys.stdout.write(f"PASS: full canonical modules; artifacts in {work}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
