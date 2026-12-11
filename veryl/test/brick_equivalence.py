#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# This CLI deliberately prints commands, progress and test results.
# ruff: file-ignore[print]
"""Compare fresh Veryl SV and RTL in four-state simulation."""

import argparse
import os
import re
import shlex
import shutil

# HDL tools run as argument lists, never through a shell.
import subprocess  # ruff: ignore[suspicious-subprocess-import]
import sys
import tempfile
from collections.abc import Sequence
from itertools import zip_longest
from pathlib import Path
from typing import Literal

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
EXPECTED_CYCLES = 1464  # Fixed schedule in tb_brick_equivalence.sv.
# Trace inputs too: mismatches cannot silently change later stimulus.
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
    ("mem_req_valid", 1),
    ("mem_req_ready", 1),
    ("mem_req_write", 1),
    ("mem_req_addr", 7),
    ("mem_req_wdata", 32),
    ("mem_rsp_valid", 1),
    ("mem_rsp_data", 32),
    ("br_req_valid", 4),
    ("br_req_ready", 4),
    ("br_req_write", 4),
    ("br_req_addr", 24),
    ("br_req_wdata", 64),
    ("br_rsp_valid", 4),
    ("br_rsp_data", 64),
    ("snoop_valid", 4),
    ("snoop_addr", 24),
    ("snoop_client", 8),
    ("etpu_start", 4),
    ("etpu_sel", 4),
]
ALL_FIELDS = range(len(FIELDS))
INPUT_FIELDS = range(1, 10)
PUBLIC_FIELDS = range(10, 19)
# Icarus expands sensitivity, not logic, in these always_comb blocks.
# Do not suppress arbitrary warnings or other unsupported constructs.
ICARUS_NOTICES = (
    re.compile(
        r"^.+:\d+: sorry: constant selects in always_\* processes "
        r"are not fully supported \(.*\)\.$"
    ),
    re.compile(
        r"^.+:\d+: warning: always_comb process has no sensitivities\.$"
    ),
)


def run(
    command: Sequence[str | Path],
    cwd: Path,
    log: Path,
    *,
    timeout: int = 60,
    mode: Literal["command", "compile", "mutant"] = "command",
) -> subprocess.CompletedProcess[str]:
    """Run a bounded tool command and check its logged diagnostics."""
    print("+ " + shlex.join(map(str, command)), flush=True)
    # The CLI selects trusted HDL tools; argv is passed without a shell.
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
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
        lines = text.splitlines()
        unexpected = [
            line
            for line in lines
            if not any(pattern.fullmatch(line) for pattern in ICARUS_NOTICES)
        ]
        if unexpected:
            message = (
                f"unexpected compiler diagnostics ({log}):\n"
                + "\n".join(unexpected[:12])
            )
            raise RuntimeError(message)
        if lines:
            print(
                f"  {len(lines)} known Icarus sensitivity notices "
                f"(saved in {log.name})",
                flush=True,
            )
    if mode != "mutant" and (
        result.returncode
        or (
            re.search(r"warning|sorry|error|fatal|fail", text, re.I)
            and mode != "compile"
        )
    ):
        message = (
            "command failed or diagnosed a problem "
            f"(exit {result.returncode}; {log}):\n{text[-6000:]}"
        )
        raise RuntimeError(message)
    # Compiler failure is never evidence that a mutation was detected.
    if mode == "compile" and result.returncode:
        message = f"compiler failed (exit {result.returncode}; {log})"
        raise RuntimeError(message)
    return result


def compile_design(design: Path, work: Path, label: str) -> Path:
    """Elaborate one isolated full brick using the shared bench."""
    binary = work / (label + ".vvp")
    # The two hierarchies never enter the same elaboration or library.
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
            ROOT / "scripts/timeunit.sv",
            *sources,
            HERE / "tb_brick_equivalence.sv",
            ROOT / "test/RM_IHPSG13_1P_64x16_c2_sim.sv",
        ],
        ROOT,
        work / (label + "-compile.log"),
        mode="compile",
    )
    return binary


def simulate(
    binary: Path,
    work: Path,
    label: str,
    scenario: int,
    *,
    mutant: bool = False,
) -> tuple[Path, subprocess.CompletedProcess[str]]:
    """Simulate one case, requiring normal runs to pass assertions."""
    trace = work / f"{label}-{scenario}.trace"
    result = run(
        ["vvp", "-n", binary, f"+CASE={scenario}", f"+TRACE={trace}"],
        ROOT,
        work / f"{label}-{scenario}.log",
        timeout=30,
        mode="mutant" if mutant else "command",
    )
    if not trace.is_file() or not trace.stat().st_size:
        message = f"simulation produced no trace: {label} case {scenario}"
        raise RuntimeError(message)
    if not mutant:
        if result.stdout.splitlines().count("PASS") != 1 or result.stderr:
            message = (
                "missing unique PASS or unexpected stderr: "
                f"{label} case {scenario}"
            )
            raise RuntimeError(message)
        cover = [
            line
            for line in result.stdout.splitlines()
            if line.startswith("COVER ")
        ]
        if len(cover) != 1:
            message = f"missing coverage summary: {label} case {scenario}"
            raise RuntimeError(message)
        print("  " + cover[0], flush=True)
    return trace, result


def read_trace(path: Path) -> list[list[str]]:
    """Read a complete trace and validate every four-state field."""
    records = []
    for number, line in enumerate(
        path.read_text(encoding="utf-8").splitlines(), 1
    ):
        fields = line.split()
        if len(fields) != len(FIELDS) or fields[0] != str(number):
            message = f"malformed/noncontiguous trace {path}:{number}: {line}"
            raise RuntimeError(message)
        for (name, width), bits in zip(FIELDS[1:], fields[1:], strict=True):
            if len(bits) != width or re.fullmatch(r"[01xz]+", bits) is None:
                message = f"bad {name} in {path}:{number}: {bits}"
                raise RuntimeError(message)
        records.append(fields)
    if len(records) != EXPECTED_CYCLES:
        message = f"unexpected trace length {len(records)}: {path}"
        raise RuntimeError(message)
    return records


def difference(
    left: Sequence[Sequence[str]],
    right: Sequence[Sequence[str]],
    indices: Sequence[int] = ALL_FIELDS,
) -> str | None:
    """Find the first exact trace difference, preserving X/Z."""
    for cycle, (a, b) in enumerate(zip_longest(left, right), 1):
        if a is None or b is None:
            return (
                f"cycle {cycle}: trace length differs "
                f"({len(left)} vs {len(right)})"
            )
        for index in indices:
            if a[index] != b[index]:
                return (
                    f"cycle {cycle} {FIELDS[index][0]}: "
                    f"RTL={a[index]} Veryl={b[index]}"
                )
    return None


def check_comparator() -> None:
    """Verify unknown bits and truncated traces cannot hide changes."""
    # Shared Xs are legal; one-sided X/Z and known-bit changes are not.
    for a, b in (
        ("x0", "x1"),
        ("x0", "00"),
        ("00", "x0"),
        ("z0", "x0"),
        ("00", "01"),
    ):
        if difference([[a]], [[b]], [0]) is None:
            message = "four-state comparator accepted a difference"
            raise RuntimeError(message)
    if difference([["xz01"]], [["xz01"]], [0]) is not None:
        message = "four-state comparator rejected identical unknowns"
        raise RuntimeError(message)
    if difference([["0"]], [], [0]) is None:
        message = "comparator accepted a truncated trace"
        raise RuntimeError(message)
    print(
        "PASS: comparator rejects known-bit, one-sided X/Z "
        "and trace-length differences",
        flush=True,
    )


def mutate(
    design: Path,
    work: Path,
    mutation: tuple[str, str, str, str],
) -> Path:
    """Mutate one unique site in a netlist copy and compile it."""
    name, filename, pattern, replacement = mutation
    directory = work / ("mutant-" + name)
    shutil.copytree(design, directory)
    path = directory / filename
    text, count = re.subn(
        pattern, replacement, path.read_text(encoding="utf-8")
    )
    if count != 1:
        message = f"{name}: expected one mutation site, found {count}"
        raise RuntimeError(message)
    path.write_text(text, encoding="utf-8")
    return compile_design(directory, work, "mutant-" + name)


def compare_scenario(
    rtl: Path, generated: Path, work: Path, scenario: int
) -> list[list[str]]:
    """Run both bricks with identical inputs and compare full traces."""
    left_path, _ = simulate(rtl, work, "rtl", scenario)
    right_path, _ = simulate(generated, work, "veryl", scenario)
    left, right = read_trace(left_path), read_trace(right_path)
    mismatch = difference(left, right)
    if mismatch:
        message = f"case {scenario}: {mismatch}"
        raise RuntimeError(message)
    print(
        f"PASS: case {scenario}: {len(left)} cycles, "
        f"all {len(FIELDS) - 1} fields exactly equal",
        flush=True,
    )
    return left


def check_mutations(
    design: Path, work: Path, reference: Sequence[Sequence[str]]
) -> None:
    """Require compiled mutants to fail with public-output changes."""
    # Internal-only changes and assertion/length failures do not count.
    mutations = (
        (
            "cpu-load-bit",
            "br_brick.sv",
            r"(\.mem_rsp_data\s*\()mem_rsp_data(\s*\))",
            r"\g<1>mem_rsp_data ^ 32'h1\2",
        ),
        (
            "efpga-route",
            "br_efpga.sv",
            r"(always_comb ext_out\s*=\s*)([^;]+);",
            r"\1(\2) & 8'h7f;",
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
        path, result = simulate(binary, work, "mutant-" + name, 0, mutant=True)
        rows = read_trace(path)
        if (
            result.returncode != 1
            or result.stderr
            or "FAIL:" not in result.stdout
        ):
            message = (
                f"{name}: expected the bench to reject the running mutant"
            )
            raise RuntimeError(message)
        # Mutants also need complete traces: crashes are not detections.
        if difference(reference, rows, INPUT_FIELDS):
            message = f"{name}: mutant did not receive identical stimuli"
            raise RuntimeError(message)
        mismatch = difference(reference, rows, PUBLIC_FIELDS)
        if not mismatch:
            message = (
                f"{name}: no public-output divergence "
                f"(exit {result.returncode})"
            )
            raise RuntimeError(message)
        print(f"PASS: mutation {name} detected: {mismatch}", flush=True)


def regression(work: Path, veryl: str) -> None:
    """Build fresh SV, compare eight cases and test mutant detection."""
    check_comparator()
    project = work / "veryl"
    project.mkdir()
    for name in ("Veryl.toml", "Veryl.lock"):
        shutil.copyfile(ROOT / "veryl" / name, project / name)
    shutil.copytree(ROOT / "veryl/src", project / "src")
    run([veryl, "build"], project, work / "veryl-build.log", timeout=300)
    design = project / "sv"
    if not (design / "br_brick.sv").is_file():
        message = "Veryl build did not generate br_brick.sv"
        raise RuntimeError(message)
    rtl = compile_design(ROOT / "rtl", work, "rtl")
    generated = compile_design(design, work, "veryl")
    references = {}
    total_cycles = 0
    unknown_samples = 0
    public_unknown_samples = 0
    for scenario in range(8):
        left = compare_scenario(rtl, generated, work, scenario)
        references[scenario] = left
        total_cycles += len(left)
        unknown_samples += sum(
            any("x" in bits or "z" in bits for bits in row[1:]) for row in left
        )
        public_unknown_samples += sum(
            any("x" in row[i] or "z" in row[i] for i in PUBLIC_FIELDS)
            for row in left
        )

    check_mutations(design, work, references[0])
    print(
        f"PASS: 8 full-brick cases, {total_cycles} compared cycles, "
        f"{unknown_samples} samples containing exactly compared X/Z "
        f"({public_unknown_samples} on public outputs); "
        "3/3 mutations detected",
        flush=True,
    )
    print(
        "Commands: 1 Veryl build, 5 Icarus compilations, 19 vvp simulations "
        "(16 normal + 3 expected mutant failures).",
        flush=True,
    )
    print(
        "Limits: default standalone brick parameters; "
        "fixed directed programs, not formal equivalence; "
        "shared functional SRAM model, no PDK timing or linked-brick proof.",
        flush=True,
    )


def main() -> int:
    """Parse CLI options, manage scratch and report failures."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--keep",
        action="store_true",
        help="retain target scratch logs/netlists/traces on success",
    )
    args = parser.parse_args()
    for tool in ("iverilog", "vvp"):
        if shutil.which(tool) is None:
            parser.error("required tool not found: " + tool)
    veryl = (
        os.environ.get("VERYL")
        or shutil.which("veryl")
        or str(ROOT / "target/tools/bin/veryl")
    )
    veryl = shutil.which(veryl)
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
