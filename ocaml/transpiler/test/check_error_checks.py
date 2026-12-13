#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Check parameter diagnostics from the SystemVerilog testbench.

Usage: check_error_checks.py <dut_dir> <testbench> <work_dir>
       [--lib FILE]...

Each top elaborates one parameter set. Invalid configurations must fail
with the expected $error and no other compiler error. Valid
configurations must elaborate and run without errors.
"""

import argparse
import re
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- fixed argv only.
import sys
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True, slots=True)
class TopExpectation:
    """Expected diagnostic for one testbench top."""

    name: str
    message: str | None
    side_effects: tuple[str, ...]


@dataclass(frozen=True, slots=True)
class CheckInputs:
    """Shared source files and output directory for top checks."""

    dut_files: frozenset[str]
    source_files: tuple[Path, ...]
    work_dir: Path


@dataclass(frozen=True, slots=True)
class Tools:
    """Resolved simulator executables."""

    iverilog: str
    vvp: str


TOPS = (
    TopExpectation("tb_etpu_good", None, ()),
    TopExpectation("tb_etpu_bad", "ACC_W must be 8 to 32", ()),
    TopExpectation("tb_etpu_wide", "ACC_W must be 8 to 32", ()),
    TopExpectation("tb_pe_cache_good", None, ()),
    TopExpectation(
        "tb_pe_cache_bad",
        "pe_cache LINES must be a power of two from 1 to 64",
        (),
    ),
    TopExpectation(
        "tb_pe_cache_wide",
        "pe_cache LINES must be a power of two from 1 to 64",
        (
            "part select req_addr[6:7] is out of order.",
            "part select pend_addr_q[6:7] is out of order.",
        ),
    ),
    TopExpectation(
        "tb_pe_cache_zero",
        "pe_cache LINES must be a power of two from 1 to 64",
        ("Dimension size must be greater than zero.",),
    ),
    TopExpectation(
        "tb_br_cache_bad",
        "br_cache LINES must be a power of two from 1 to 64",
        (),
    ),
    TopExpectation("tb_hier_good", None, ()),
    TopExpectation(
        "tb_hier_bad", "pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES", ()
    ),
    TopExpectation(
        "tb_hier_bad_order",
        "pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES",
        (),
    ),
    TopExpectation(
        "tb_top_bad",
        "protocol_emulator SLICES must be at least 2: OUT reads bits 7:0",
        ("Index nib_opc[1] is out of range.",),
    ),
)

# iverilog emits $error as "ERROR: file:line: message" and ordinary
# errors as "file:line: error: message".
ERROR_RE = re.compile(r"^ERROR: (.+):(\d+): (.*)$")
ORDINARY_RE = re.compile(r": error: (.*)$")


def problem_lines(text: str) -> list[str]:
    """Return simulator lines that report an error."""
    return [
        line
        for line in text.splitlines()
        if ERROR_RE.match(line) or ORDINARY_RE.search(line)
    ]


def check_bad(
    message: str,
    side_effects: tuple[str, ...],
    dut_files: frozenset[str],
    returncode: int,
    text: str,
) -> str | None:
    """Accept only expected diagnostics for an invalid configuration."""
    expected = []
    unexpected = []
    ordinary = []
    for line in text.splitlines():
        match = ERROR_RE.match(line)
        if match:
            if (
                Path(match.group(1)).name in dut_files
                and match.group(3) == message
            ):
                expected.append(line)
            else:
                unexpected.append(line)
            continue
        match = ORDINARY_RE.search(line)
        if match and match.group(1) not in side_effects:
            ordinary.append(line)
    if ordinary:
        return f"ordinary compiler error: {ordinary[0]}"
    if unexpected:
        return f"unexpected $error: {unexpected[0]}"
    if not expected:
        return f"expected message not printed, elaboration exit {returncode}"
    if returncode == 0:
        return "message printed but elaboration exited 0"
    return None


def run_simulator(
    command: list[str], *, check: bool
) -> subprocess.CompletedProcess[str]:
    """Run a simulator with fixed argv and bounded runtime."""
    return subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- no shell; fixed argv.
        command,
        capture_output=True,
        text=True,
        check=check,
        timeout=30,
    )


def check_top(
    expectation: TopExpectation,
    inputs: CheckInputs,
    tools: Tools,
) -> tuple[bool, str]:
    """Compile and, for valid cases, run one testbench top."""
    binary = inputs.work_dir / f"{expectation.name}.vvp"
    command = [
        tools.iverilog,
        "-g2012",
        "-s",
        expectation.name,
        "-o",
        str(binary),
        *(str(path) for path in inputs.source_files),
    ]
    # Invalid cases are expected to return a nonzero compiler status.
    comp = run_simulator(command, check=False)
    text = comp.stdout + comp.stderr
    if expectation.message is not None:
        reason = check_bad(
            expectation.message,
            expectation.side_effects,
            inputs.dut_files,
            comp.returncode,
            text,
        )
        return reason is None, reason or expectation.message
    if comp.returncode != 0 or problem_lines(text):
        first = problem_lines(text) or [f"elaboration exit {comp.returncode}"]
        return False, f"elaboration failed: {first[0]}"

    try:
        run = run_simulator([tools.vvp, "-n", str(binary)], check=True)
    except subprocess.CalledProcessError as error:
        return False, f"runtime error, exit {error.returncode}"
    if problem_lines(run.stdout + run.stderr):
        return False, "runtime error reported by simulator"
    return True, "silent"


def self_test() -> int:
    """Check the diagnostic parser rejects ordinary compiler errors."""
    message = "pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES"
    diagnostic = f"ERROR: pe_cache_hier.sv:1: {message}\n"
    ordinary = "pe_cache_hier.sv:2: error: unknown module\n"
    for text in (ordinary, diagnostic + ordinary):
        reason = check_bad(
            message, (), frozenset({"pe_cache_hier.sv"}), 1, text
        )
        if reason is None or not reason.startswith("ordinary compiler error:"):
            report("FAIL: checker accepted an ordinary compiler failure")
            return 1
    report("PASS: ordinary compiler failures rejected")
    return 0


def parser() -> argparse.ArgumentParser:
    """Build the command-line parser."""
    result = argparse.ArgumentParser(
        description="Check SystemVerilog parameter diagnostics"
    )
    result.add_argument("dut_dir", type=Path)
    result.add_argument("tb", type=Path)
    result.add_argument("work_dir", type=Path)
    result.add_argument("--lib", action="append", default=[], type=Path)
    return result


def report(message: str) -> None:
    """Write one checker result to standard output."""
    print(message)  # ruff: ignore[print] -- checker output is the CLI result.


def build_context(
    args: argparse.Namespace,
    cli: argparse.ArgumentParser,
) -> tuple[CheckInputs, Tools]:
    """Resolve input paths, tools and shared simulation inputs."""
    dut_dir = args.dut_dir.resolve()
    if not (dut_dir / "pe_pkg.sv").is_file():
        report(f"no pe_pkg.sv in {dut_dir}")
        raise SystemExit(2)

    iverilog = shutil.which("iverilog")
    vvp = shutil.which("vvp")
    if iverilog is None or vvp is None:
        cli.error("both iverilog and vvp must be installed")
    work_dir = args.work_dir.resolve()
    work_dir.mkdir(parents=True, exist_ok=True)
    names = sorted(
        path.name
        for path in dut_dir.iterdir()
        if path.suffix == ".sv" and path.name != "pe_pkg.sv"
    )
    dut_files = frozenset({"pe_pkg.sv", *names})
    source_files = (
        dut_dir / "pe_pkg.sv",
        *(dut_dir / name for name in names),
        *(path.resolve() for path in args.lib),
        args.tb.resolve(),
    )
    return CheckInputs(dut_files, source_files, work_dir), Tools(iverilog, vvp)


def run_checks(
    testbench: Path,
    inputs: CheckInputs,
    tools: Tools,
) -> int:
    """Check each declared top and report mismatches."""
    testbench_tops = re.findall(
        r"^module (\w+)", testbench.read_text(encoding="utf-8"), re.M
    )
    listed = {expectation.name for expectation in TOPS}
    failures = [
        f"no expectation for {top}"
        for top in testbench_tops
        if top not in listed
    ]
    failures.extend(
        f"{top} is listed but not in {testbench}"
        for top in sorted(listed - set(testbench_tops))
    )
    for failure in failures:
        report(f"FAIL {failure}")

    for expectation in TOPS:
        if expectation.name not in testbench_tops:
            continue
        ok, detail = check_top(expectation, inputs, tools)
        if ok:
            report(f"ok   {expectation.name}: {detail}")
        else:
            report(f"FAIL {expectation.name}: {detail}")
            failures.append(expectation.name)

    if failures:
        report(f"FAIL: {len(failures)} problem(s) in {len(TOPS)} tops")
        return 1
    report(f"PASS: {len(TOPS)} tops")
    return 0


def main() -> int:
    """Run diagnostic-parser self-test or check every declared top."""
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    cli = parser()
    args = cli.parse_args()
    inputs, tools = build_context(args, cli)
    return run_checks(args.tb.resolve(), inputs, tools)


if __name__ == "__main__":
    sys.exit(main())
