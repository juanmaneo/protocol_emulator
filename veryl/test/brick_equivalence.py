#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Compare RTL and generated Veryl single-brick designs."""

import argparse
import os
import re
import shlex
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- fixed argv.
import sys
import tempfile
from collections.abc import Sequence
from itertools import zip_longest
from pathlib import Path
from typing import Literal

ROOT = Path(__file__).resolve().parents[2]
TESTBENCH = ROOT / "systemverilog/testbench/veryl/tb_brick_equivalence.sv"
SRAM_SIM = ROOT / "systemverilog/testbench/macro/RM_IHPSG13_1P_64x16_c2_sim.sv"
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
    re.compile(
        r"^.+:\d+: warning: always_comb process has no sensitivities\.$"
    ),
)


class BrickEquivalenceError(RuntimeError):
    """Base error for brick RTL/Veryl equivalence checks."""


class UnexpectedCompilerDiagnosticsError(BrickEquivalenceError):
    """Raised when iverilog emits unexpected warnings or errors."""

    def __init__(self, log: Path, lines: Sequence[str]) -> None:
        """Format unexpected compiler diagnostics."""
        summary = "\n".join(lines[:12])
        msg = f"unexpected compiler diagnostics ({log}):\n{summary}"
        super().__init__(msg)


class ToolExecutionError(BrickEquivalenceError):
    """Raised when a subprocess exits nonzero unexpectedly."""

    def __init__(self, code: int, log: Path, text: str) -> None:
        """Format subprocess failure status and trailing log output."""
        super().__init__(
            f"command failed (exit {code}; {log}):\n{text[-6000:]}"
        )


class ToolDiagnosticError(BrickEquivalenceError):
    """Raised when tool output contains warning or error markers."""

    def __init__(self, log: Path, text: str) -> None:
        """Format warning or error diagnostics from a tool log."""
        super().__init__(f"tool diagnostic ({log}):\n{text[-6000:]}")


class MissingArtifactError(BrickEquivalenceError):
    """Raised when an expected build or simulation output is absent."""

    @classmethod
    def missing_trace(cls, label: str) -> "MissingArtifactError":
        """Build an error for an absent or empty simulation trace."""
        return cls(f"simulation produced no trace: {label}")

    @classmethod
    def missing_veryl_brick(cls) -> "MissingArtifactError":
        """Build an error when Veryl fails to emit br_brick.sv."""
        return cls("Veryl build did not generate br_brick.sv")


class TraceValidationError(BrickEquivalenceError):
    """Raised when a simulation trace fails validation."""

    @classmethod
    def missing_pass(cls, label: str) -> "TraceValidationError":
        """Build an error when PASS or stderr check fails."""
        return cls(f"missing unique PASS or unexpected stderr: {label}")

    @classmethod
    def missing_cover(cls, label: str) -> "TraceValidationError":
        """Build an error when the coverage summary is absent."""
        return cls(f"missing coverage summary: {label}")

    @classmethod
    def incomplete(cls, path: Path) -> "TraceValidationError":
        """Build an error for a trace missing its END marker."""
        return cls(f"incomplete trace: {path}")

    @classmethod
    def malformed_line(
        cls, path: Path, number: int, line: str
    ) -> "TraceValidationError":
        """Build an error for a malformed or noncontiguous row."""
        return cls(f"malformed/noncontiguous trace {path}:{number}: {line}")

    @classmethod
    def bad_field(
        cls, name: str, path: Path, number: int, bits: str
    ) -> "TraceValidationError":
        """Build an error for an invalid bit-vector field."""
        return cls(f"bad {name} in {path}:{number}: {bits}")

    @classmethod
    def empty(cls, path: Path) -> "TraceValidationError":
        """Build an error when a trace has zero cycle rows."""
        return cls(f"empty trace: {path}")

    @classmethod
    def mismatch(cls, detail: str) -> "TraceValidationError":
        """Build an error describing a trace difference."""
        return cls(detail)


class MutationCheckError(BrickEquivalenceError):
    """Raised when fault-injection checks fail to detect a mutant."""

    @classmethod
    def bad_site_count(cls, name: str, count: int) -> "MutationCheckError":
        """Build an error when a mutation regex matches != 1 site."""
        return cls(f"{name}: expected one mutation site, found {count}")

    @classmethod
    def not_rejected(cls, name: str) -> "MutationCheckError":
        """Build an error when the testbench accepts a mutant."""
        return cls(f"{name}: the testbench did not reject the mutant")

    @classmethod
    def trace_too_long(cls, name: str) -> "MutationCheckError":
        """Build an error when a mutant trace outruns reference."""
        return cls(f"{name}: mutant trace exceeds the reference")

    @classmethod
    def input_mismatch(cls, name: str, detail: str) -> "MutationCheckError":
        """Build an error when mutant stimuli diverge from reference."""
        return cls(f"{name}: mutant received different stimuli: {detail}")

    @classmethod
    def no_divergence(cls, name: str) -> "MutationCheckError":
        """Build an error when mutant public outputs match reference."""
        return cls(f"{name}: no public-output divergence")


def _emit(line: str) -> None:
    """Write one status line to stdout immediately."""
    sys.stdout.write(f"{line}\n")
    sys.stdout.flush()


def run(
    command: Sequence[str | Path],
    cwd: Path,
    log: Path,
    *,
    timeout: int = 60,
    mode: Literal["command", "compile", "mutant"] = "command",
) -> subprocess.CompletedProcess[str]:
    """Run an HDL tool without a shell and keep its output log."""
    _emit("+ " + shlex.join(map(str, command)))
    # ruff: ignore[subprocess-without-shell-equals-true] -- fixed argv, no shell.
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
            raise UnexpectedCompilerDiagnosticsError(log, unexpected)
    if mode != "mutant" and result.returncode:
        raise ToolExecutionError(result.returncode, log, text)
    if mode == "command" and re.search(
        r"warning|sorry|error|fatal|fail", text, re.I
    ):
        raise ToolDiagnosticError(log, text)
    return result


def compile_design(design: Path, work: Path, label: str) -> Path:
    """Compile one design with the common testbench and SRAM model."""
    binary = work / (label + ".vvp")
    sources = [
        design / "pe_pkg.sv",
        *sorted(p for p in design.glob("*.sv") if p.name != "pe_pkg.sv"),
    ]
    run(
        [
            "iverilog",
            "-g2012",
            "-s",
            "tb_brick_equivalence",
            "-o",
            binary,
            ROOT / "systemverilog/tools/timeunit.sv",
            *sources,
            TESTBENCH,
            SRAM_SIM,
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
        raise MissingArtifactError.missing_trace(label)
    if not mutant:
        if result.stdout.splitlines().count("PASS") != 1 or result.stderr:
            raise TraceValidationError.missing_pass(label)
        covers = [
            line
            for line in result.stdout.splitlines()
            if line.startswith("COVER ")
        ]
        if len(covers) != 1:
            raise TraceValidationError.missing_cover(label)
        _emit("  " + covers[0])
    return trace, result


def read_trace(path: Path) -> list[list[str]]:
    """Validate traced four-state fields and cycle numbers."""
    records = []
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines or lines[-1] != "END":
        raise TraceValidationError.incomplete(path)
    for number, line in enumerate(lines[:-1], 1):
        fields = line.split()
        if len(fields) != len(FIELDS) or fields[0] != str(number):
            raise TraceValidationError.malformed_line(path, number, line)
        for (name, width), bits in zip(FIELDS[1:], fields[1:], strict=True):
            if len(bits) != width or re.fullmatch(r"[01xz]+", bits) is None:
                raise TraceValidationError.bad_field(name, path, number, bits)
        records.append(fields)
    if not records:
        raise TraceValidationError.empty(path)
    return records


def difference(
    left: Sequence[Sequence[str]],
    right: Sequence[Sequence[str]],
    indices: Sequence[int] = TRACE_FIELDS,
) -> str | None:
    """Return the first exact four-state mismatch or length diff."""
    for cycle, (a, b) in enumerate(zip_longest(left, right), 1):
        if a is None or b is None:
            return (
                f"cycle {cycle}: trace length differs "
                f"({len(left)} vs {len(right)})"
            )
        for index in indices:
            if a[index] != b[index]:
                name = FIELDS[index][0]
                return f"cycle {cycle} {name}: RTL={a[index]} Veryl={b[index]}"
    return None


def mutate(
    design: Path, work: Path, mutation: tuple[str, str, str, str]
) -> Path:
    """Apply one unique fault to a generated design copy and compile."""
    name, filename, pattern, replacement = mutation
    directory = work / ("mutant-" + name)
    shutil.copytree(design, directory)
    path = directory / filename
    text, count = re.subn(
        pattern, replacement, path.read_text(encoding="utf-8")
    )
    if count != 1:
        raise MutationCheckError.bad_site_count(name, count)
    path.write_text(text, encoding="utf-8")
    return compile_design(directory, work, "mutant-" + name)


def check_mutations(
    design: Path, work: Path, reference: list[list[str]]
) -> None:
    """Ensure CPU, eFPGA, and eTPU faults are observable in traces."""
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
            r"always_comb prod_d\[r\]\[1\] = "
            r"\(cast_signed_ACC_W'\(\(prod1\)\)\);",
            r"always_comb prod_d[r][1] = (cast_signed_ACC_W'((prod0)));",
        ),
    )
    for mutation in mutations:
        name = mutation[0]
        binary = mutate(design, work, mutation)
        path, result = simulate(binary, work, "mutant-" + name, mutant=True)
        rows = read_trace(path)
        if result.returncode != 1 or "FAIL:" not in result.stdout:
            raise MutationCheckError.not_rejected(name)
        if len(rows) > len(reference):
            raise MutationCheckError.trace_too_long(name)
        prefix = reference[: len(rows)]
        if mismatch := difference(prefix, rows, INPUT_FIELDS):
            raise MutationCheckError.input_mismatch(name, mismatch)
        mismatch = difference(prefix, rows, PUBLIC_FIELDS)
        if not mismatch:
            raise MutationCheckError.no_divergence(name)
        _emit(f"PASS: mutation {name} detected: {mismatch}")


def regression(work: Path, veryl: str) -> None:
    """Build Veryl, compare one target brick, and check faults."""
    project = work / "veryl"
    project.mkdir()
    for name in ("Veryl.toml", "Veryl.lock"):
        shutil.copyfile(ROOT / "veryl" / name, project / name)
    shutil.copytree(ROOT / "veryl/src", project / "src")
    run([veryl, "build"], project, work / "veryl-build.log", timeout=300)
    design = project / "sv"
    if not (design / "br_brick.sv").is_file():
        raise MissingArtifactError.missing_veryl_brick()
    rtl = compile_design(ROOT / "systemverilog/rtl", work, "rtl")
    generated = compile_design(design, work, "veryl")
    rtl_trace, _ = simulate(rtl, work, "rtl")
    veryl_trace, _ = simulate(generated, work, "veryl")
    reference, actual = read_trace(rtl_trace), read_trace(veryl_trace)
    if mismatch := difference(reference, actual):
        raise TraceValidationError.mismatch(mismatch)
    _emit(
        f"PASS: single-brick trace, {len(reference)} cycles "
        f"and {len(FIELDS) - 1} fields equal"
    )
    check_mutations(design, work, reference)
    _emit(
        "PASS: shared CPU/eTPU SRAM flow, eFPGA start route "
        "and eTPU result; 3/3 mutations detected"
    )


def main() -> int:
    """Run the comparison and retain diagnostics on failure."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--keep", action="store_true", help="retain scratch files on success"
    )
    args = parser.parse_args()
    for tool in ("iverilog", "vvp"):
        if shutil.which(tool) is None:
            parser.error("required tool not found: " + tool)
    override = os.environ.get("VERYL")
    candidate = (
        override or shutil.which("veryl") or ROOT / "target/tools/bin/veryl"
    )
    veryl = shutil.which(candidate)
    if veryl is None:
        parser.error("Veryl not found; install it or set VERYL")
    tmp = ROOT / "target/tmp"
    tmp.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="veryl-brick.", dir=tmp))
    _emit("Scratch: " + str(work))
    try:
        regression(work, veryl)
    except (OSError, BrickEquivalenceError, subprocess.SubprocessError) as err:
        sys.stderr.write(f"FAIL: {err}\nRetained scratch: {work}\n")
        return 1
    if args.keep:
        _emit("Retained scratch: " + str(work))
    else:
        shutil.rmtree(work)
    return 0


if __name__ == "__main__":
    sys.exit(main())
