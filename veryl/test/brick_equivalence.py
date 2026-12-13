#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Compare the RTL and generated Veryl single-brick designs in four-state simulation."""

import argparse
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Sequence
from itertools import zip_longest
from pathlib import Path
from typing import Literal

ROOT = Path(__file__).resolve().parents[2]
TESTBENCH = ROOT / "systemverilog/testbench/veryl/tb_brick_equivalence.sv"
FIELDS = [
    ("cycle", 0),
    ("rst_n", 1),
    ("pins_in", 8),
    ("imem_we", 1),
    ("imem_addr", 6),
    ("imem_data", 16),
    ("ext_in", 32),
    ("cfg_shift", 4),
    ("cfg_in", 4),
    ("cfg_update", 4),
    ("pins_out", 8),
    ("pc", 6),
    ("trap", 1),
    ("trap_pc", 6),
    ("trap_word", 16),
    ("links", 8),
    ("ext_out", 32),
    ("etpu_busy", 4),
    ("etpu_done", 4),
]
TRACE_FIELDS = range(len(FIELDS))
INPUT_FIELDS = range(1, 10)
PUBLIC_FIELDS = range(10, len(FIELDS))
ICARUS_NOTICES = (
    re.compile(
        r"^.+:\d+: sorry: constant selects in always_\* processes "
        r"are not fully supported \(.*\)\.$"
    ),
    re.compile(r"^.+:\d+: warning: always_comb process has no sensitivities\.$"),
)


def run(
    command: Sequence[str | Path],
    cwd: Path,
    log: Path,
    *,
    timeout: int = 60,
    mode: Literal["command", "compile", "mutant"] = "command",
) -> subprocess.CompletedProcess[str]:
    """Run an HDL tool without a shell and retain its output in the scratch directory."""
    print("+ " + shlex.join(map(str, command)), flush=True)
    result = subprocess.run(
        list(map(str, command)),
        cwd=cwd,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    text = result.stdout + result.stderr
    log.write_text(text, encoding="utf-8")
    if mode == "compile":
        unexpected = [
            line
            for line in text.splitlines()
            if not any(pattern.fullmatch(line) for pattern in ICARUS_NOTICES)
        ]
        if unexpected:
            raise RuntimeError(
                f"unexpected compiler diagnostics ({log}):\n" + "\n".join(unexpected[:12])
            )
    if mode != "mutant" and result.returncode:
        raise RuntimeError(f"command failed (exit {result.returncode}; {log}):\n{text[-6000:]}")
    if mode == "command" and re.search(r"warning|sorry|error|fatal|fail", text, re.I):
        raise RuntimeError(f"tool diagnostic ({log}):\n{text[-6000:]}")
    return result


def compile_design(design: Path, work: Path, label: str) -> Path:
    """Compile one design in isolation with the common testbench and SRAM model."""
    binary = work / (label + ".vvp")
    sources = [design / "pe_pkg.sv", *sorted(p for p in design.glob("*.sv") if p.name != "pe_pkg.sv")]
    run(
        [
            "iverilog", "-g2012", "-s", "tb_brick_equivalence", "-o", binary,
            ROOT / "systemverilog/tools/timeunit.sv", *sources, TESTBENCH,
            ROOT / "systemverilog/testbench/macro/RM_IHPSG13_1P_64x16_c2_sim.sv",
        ],
        ROOT,
        work / (label + "-compile.log"),
        mode="compile",
    )
    return binary


def simulate(
    binary: Path, work: Path, label: str, *, mutant: bool = False
) -> tuple[Path, subprocess.CompletedProcess[str]]:
    """Run the testbench and return the trace path and tool result."""
    trace = work / f"{label}.trace"
    result = run(
        ["vvp", "-n", binary, f"+TRACE={trace}"],
        ROOT,
        work / f"{label}.log",
        timeout=45,
        mode="mutant" if mutant else "command",
    )
    if not trace.is_file() or not trace.stat().st_size:
        raise RuntimeError(f"simulation produced no trace: {label}")
    if not mutant:
        if result.stdout.splitlines().count("PASS") != 1 or result.stderr:
            raise RuntimeError(f"missing unique PASS or unexpected stderr: {label}")
        covers = [line for line in result.stdout.splitlines() if line.startswith("COVER ")]
        if len(covers) != 1:
            raise RuntimeError(f"missing coverage summary: {label}")
        print("  " + covers[0], flush=True)
    return trace, result


def read_trace(path: Path) -> list[list[str]]:
    """Validate every traced four-state field and the sequential cycle numbers."""
    records = []
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines or lines[-1] != "END":
        raise RuntimeError(f"incomplete trace: {path}")
    for number, line in enumerate(lines[:-1], 1):
        fields = line.split()
        if len(fields) != len(FIELDS) or fields[0] != str(number):
            raise RuntimeError(f"malformed/noncontiguous trace {path}:{number}: {line}")
        for (name, width), bits in zip(FIELDS[1:], fields[1:], strict=True):
            if len(bits) != width or re.fullmatch(r"[01xz]+", bits) is None:
                raise RuntimeError(f"bad {name} in {path}:{number}: {bits}")
        records.append(fields)
    if not records:
        raise RuntimeError(f"empty trace: {path}")
    return records


def difference(
    left: Sequence[Sequence[str]],
    right: Sequence[Sequence[str]],
    indices: Sequence[int] = TRACE_FIELDS,
) -> str | None:
    """Return the first exact four-state mismatch, including trace length."""
    for cycle, (a, b) in enumerate(zip_longest(left, right), 1):
        if a is None or b is None:
            return f"cycle {cycle}: trace length differs ({len(left)} vs {len(right)})"
        for index in indices:
            if a[index] != b[index]:
                return f"cycle {cycle} {FIELDS[index][0]}: RTL={a[index]} Veryl={b[index]}"
    return None


def mutate(design: Path, work: Path, mutation: tuple[str, str, str, str]) -> Path:
    """Apply one unique fault to a copied generated design and compile it."""
    name, filename, pattern, replacement = mutation
    directory = work / ("mutant-" + name)
    shutil.copytree(design, directory)
    path = directory / filename
    text, count = re.subn(pattern, replacement, path.read_text(encoding="utf-8"))
    if count != 1:
        raise RuntimeError(f"{name}: expected one mutation site, found {count}")
    path.write_text(text, encoding="utf-8")
    return compile_design(directory, work, "mutant-" + name)


def check_mutations(design: Path, work: Path, reference: list[list[str]]) -> None:
    """Ensure faults in the CPU memory path, eFPGA output and eTPU MAC are observable."""
    mutations = (
        (
            "cpu-load-bit",
            "br_brick.sv",
            r"(\.mem_rsp_data\s*\()cpu_mem_rsp_data(\s*\))",
            r"\g<1>cpu_mem_rsp_data ^ 32'h1\2",
        ),
        (
            "efpga-route",
            "br_efpga.sv",
            r"(always_comb ext_out\s*=\s*)routed\[\(N_OUT - 1\):0\];",
            r"\1(routed[(N_OUT - 1):0] & 8'hfe);",
        ),
        (
            "etpu-mac",
            "etpu.sv",
            r"always_comb prod_d\[r\]\[1\] = \(cast_signed_ACC_W'\(\(prod1\)\)\);",
            r"always_comb prod_d[r][1] = (cast_signed_ACC_W'((prod0)));",
        ),
    )
    for mutation in mutations:
        name = mutation[0]
        binary = mutate(design, work, mutation)
        path, result = simulate(binary, work, "mutant-" + name, mutant=True)
        rows = read_trace(path)
        if result.returncode != 1 or "FAIL:" not in result.stdout:
            raise RuntimeError(f"{name}: the testbench did not reject the mutant")
        if len(rows) > len(reference):
            raise RuntimeError(f"{name}: mutant trace exceeds the reference")
        prefix = reference[:len(rows)]
        if mismatch := difference(prefix, rows, INPUT_FIELDS):
            raise RuntimeError(f"{name}: mutant received different stimuli: {mismatch}")
        mismatch = difference(prefix, rows, PUBLIC_FIELDS)
        if not mismatch:
            raise RuntimeError(f"{name}: no public-output divergence")
        print(f"PASS: mutation {name} detected: {mismatch}", flush=True)


def regression(work: Path, veryl: str) -> None:
    """Build Veryl, compare one target brick, and check fault sensitivity."""
    project = work / "veryl"
    project.mkdir()
    for name in ("Veryl.toml", "Veryl.lock"):
        shutil.copyfile(ROOT / "veryl" / name, project / name)
    shutil.copytree(ROOT / "veryl/src", project / "src")
    run([veryl, "build"], project, work / "veryl-build.log", timeout=300)
    design = project / "sv"
    if not (design / "br_brick.sv").is_file():
        raise RuntimeError("Veryl build did not generate br_brick.sv")
    rtl = compile_design(ROOT / "systemverilog/rtl", work, "rtl")
    generated = compile_design(design, work, "veryl")
    rtl_trace, _ = simulate(rtl, work, "rtl")
    veryl_trace, _ = simulate(generated, work, "veryl")
    reference, actual = read_trace(rtl_trace), read_trace(veryl_trace)
    if mismatch := difference(reference, actual):
        raise RuntimeError(mismatch)
    print(f"PASS: single-brick trace, {len(reference)} cycles and {len(FIELDS) - 1} fields equal")
    check_mutations(design, work, reference)
    print("PASS: shared CPU/eTPU SRAM flow, eFPGA start route and eTPU result; 3/3 mutations detected")


def main() -> int:
    """Run the comparison and retain diagnostics on failure."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--keep", action="store_true", help="retain scratch files on success")
    args = parser.parse_args()
    for tool in ("iverilog", "vvp"):
        if shutil.which(tool) is None:
            parser.error("required tool not found: " + tool)
    override = os.environ.get("VERYL")
    candidate = override or shutil.which("veryl") or ROOT / "target/tools/bin/veryl"
    veryl = shutil.which(candidate)
    if veryl is None:
        parser.error("Veryl not found; install it or set VERYL")
    tmp = ROOT / "target/tmp"
    tmp.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="veryl-brick.", dir=tmp))
    print("Scratch: " + str(work), flush=True)
    try:
        regression(work, veryl)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"FAIL: {error}\nRetained scratch: {work}", file=sys.stderr)
        return 1
    if args.keep:
        print("Retained scratch: " + str(work), flush=True)
    else:
        shutil.rmtree(work)
    return 0


if __name__ == "__main__":
    sys.exit(main())
