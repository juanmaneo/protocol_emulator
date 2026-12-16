#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Co-simulate the canonical CPU without rewriting its datapath."""

import argparse
import hashlib
import os
import re
import resource
import shutil
import sys
import tempfile
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING or __package__:
    from spade.test import check_canonical, check_packed_views
else:
    import check_canonical
    import check_packed_views


CPU_PORT_COUNT = 39
MIN_SLICES = 2


class CpuError(RuntimeError):
    """A canonical CPU check or mutation did not meet its contract."""


def wrapper(source: Path, *, slices: int) -> str:
    """Keep public ports; specialize only parent parameters."""
    header, separator, _ = source.read_text(encoding="utf-8").partition(");")
    ports = re.findall(
        r"^\s*(?:input|output)\s+logic[^\n]*?\b(\w+)\s*(?:=\s*[^,\n]+)?\s*(?:,|$)",
        header,
        re.MULTILINE,
    )
    if not separator or len(ports) != CPU_PORT_COUNT:
        message = "Canonical CPU public interface drifted"
        raise CpuError(message)
    return (
        header.replace(
            "module protocol_emulator #(", "module cpu_case #("
        ).replace(
            "parameter int SLICES = 2", f"parameter int SLICES = {slices}"
        )
        + ");\nprotocol_emulator #(.SLICES(SLICES), .MEM_EN(MEM_EN), "
        ".HAS_LO(HAS_LO), .HAS_HI(HAS_HI), .CASCADE_SYNC(CASCADE_SYNC)) core("
        + ", ".join(f".{name}({name})" for name in ports)
        + ");\nendmodule\n"
    )


def simulate(
    verilog: Path,
    *,
    root: Path,
    references: list[Path],
    slices: int,
    mutation: bool,
) -> None:
    """Compare public outputs and independent expected behavior."""
    binary = verilog.with_suffix(".vvp")
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            "tb_spade_cpu",
            f"-Ptb_spade_cpu.SLICES={slices}",
            "-o",
            str(binary),
            str(root / "systemverilog/rtl/pe_pkg.sv"),
            *map(str, references),
            str(verilog),
            str(root / "spade/test/tb_spade_cpu.sv"),
        ],
        root=root,
    )
    if mutation:
        result = check_packed_views.invoke(
            ["vvp", "-N", str(binary)], root=root
        )
        if (
            result.returncode != 1
            or "FAIL: CPU control mismatch" not in result.stdout
        ):
            message = "CPU public-port bench did not reject the PC mutation"
            raise CpuError(message)
        sys.stdout.write("PASS: CPU PC-increment mutation rejected\n")
    else:
        output = check_packed_views.run(["vvp", "-N", str(binary)], root=root)
        if "PASS" not in output.splitlines():
            message = "CPU bench did not reach standalone PASS"
            raise CpuError(message)


def check_cpu(
    transpiler: Path, *, root: Path, work: Path, spade: str, slices: int
) -> None:
    """Translate a full core and its parent; retain raw HDL."""
    rtl = root / "systemverilog/rtl"
    names = (
        "pe_alu_slice",
        "pe_nibble",
        "pe_instruction_memory_bank",
        "pe_instruction_memory",
        "protocol_emulator",
    )
    sources = [rtl / "pe_pkg.sv", *[rtl / f"{name}.sv" for name in names]]
    hashes = "".join(
        hashlib.sha256(path.read_bytes()).hexdigest()
        + "  "
        + str(path.relative_to(root))
        + "\n"
        for path in sources
    )
    (work / "rtl.sha256").write_text(hashes, encoding="utf-8")
    parent = work / "cpu_case.sv"
    parent.write_text(wrapper(sources[-1], slices=slices), encoding="utf-8")
    references = check_canonical.reference_sources(
        sources, work=work, modules=names
    )
    inputs = [*sources, parent]
    check_packed_views.run(
        [
            "verilator",
            "--lint-only",
            "-Wall",
            "--top-module",
            "cpu_case",
            *map(str, inputs),
        ],
        root=root,
    )
    verilog = check_canonical.compile_sources(
        transpiler, root=root, work=work, spade=spade, sources=inputs
    )
    simulate(
        verilog,
        root=root,
        references=references,
        slices=slices,
        mutation=False,
    )
    check_canonical.check_netlist(verilog, root=root, top="cpu_case")
    if slices == MIN_SLICES:
        mutant = work / "mutation"
        mutant.mkdir()
        original = sources[-1].read_text(encoding="utf-8")
        before = "pc + 6'd1"
        if original.count(before) != 1:
            message = "CPU PC increment drifted"
            raise CpuError(message)
        changed = mutant / "protocol_emulator.sv"
        changed.write_text(
            original.replace(before, "pc + 6'd2"), encoding="utf-8"
        )
        mutant_verilog = check_canonical.compile_sources(
            transpiler,
            root=root,
            work=mutant,
            spade=spade,
            sources=[*sources[:-1], changed, parent],
        )
        simulate(
            mutant_verilog,
            root=root,
            references=references,
            slices=slices,
            mutation=True,
        )


def main() -> int:
    """Run bounded local checks; leave all evidence beneath target."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", type=Path, required=True)
    parser.add_argument("--spade", default="spade")
    parser.add_argument("--slices", type=int, nargs="+", default=[2, 3, 8])
    parser.add_argument("--work", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    limit = 3 * 1024**3
    _, hard = resource.getrlimit(resource.RLIMIT_AS)
    resource.setrlimit(resource.RLIMIT_AS, (limit, hard))
    _, stack_hard = resource.getrlimit(resource.RLIMIT_STACK)
    resource.setrlimit(resource.RLIMIT_STACK, (64 * 1024**2, stack_hard))
    os.environ["RUST_MIN_STACK"] = str(64 * 1024**2)
    executable = shutil.which(args.spade)
    if executable is None:
        parser.error("Spade compiler not found")
    work = (
        args.work.resolve()
        if args.work
        else Path(tempfile.mkdtemp(prefix="spade-cpu-", dir=root / "target"))
    )
    work.mkdir(exist_ok=True)
    sys.stdout.write(f"Artifacts: {work}\n")
    for slices in args.slices:
        case = work / f"slices-{slices}"
        case.mkdir()
        check_cpu(
            args.transpiler.resolve(),
            root=root,
            work=case,
            spade=executable,
            slices=slices,
        )
    sys.stdout.write("PASS: canonical Spade CPU hierarchy suite\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
