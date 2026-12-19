#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# ruff: file-ignore[unsorted-imports] -- coding rules require one name per line.
"""Check production chains across a bounded BRICKS matrix."""

import argparse
import hashlib
import os
import re
import shutil
import sys
import tempfile
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING or __package__:
    from spade.test import check_brick
    from spade.test import check_canonical
    from spade.test import check_packed_views
else:
    import check_brick
    import check_canonical
    import check_packed_views


DEFAULT_BRICKS = (1, 2, 3)
CASCADE_STIMULUS = Path("systemverilog/testbench/rtl/tb_br_cascade_chain.sv")
CASCADE_STIMULUS_SHA256 = (
    "0afbefe666e6c1a87d512b12c33dc80805c2443be00e27bd08a02e17eaa2b5a0"
)
DEFAULT_COMPARISONS = (
    (1, 705390),
    (2, 1135950),
    (3, 1566510),
)


class TopologyError(RuntimeError):
    """Report a topology check failure."""


class BrickCountError(argparse.ArgumentTypeError):
    """Explain an invalid BRICKS matrix."""


def brick_counts(text: str) -> tuple[int, ...]:
    """Parse unique positive linear-chain sizes."""
    try:
        counts = tuple(int(item) for item in text.split(","))
    except ValueError as error:
        message = "BRICKS must be comma-separated positive integers"
        raise BrickCountError(message) from error
    if (
        not counts
        or any(count < 1 for count in counts)
        or len(set(counts)) != len(counts)
    ):
        message = "BRICKS must contain unique positive integers, e.g. 1,2,3"
        raise BrickCountError(message)
    return counts


def public_comparisons(
    output: str, *, bricks: int, expected: int | None = None
) -> int:
    """Return one positive count and reject aggregate drift."""
    records = [
        line
        for line in output.splitlines()
        if re.search(r"SPADE\s+public\s+comparisons\b", line, re.IGNORECASE)
    ]
    if len(records) != 1:
        message = (
            f"BRICKS={bricks} chain emitted no unique public comparison count"
        )
        raise TopologyError(message)
    match = re.fullmatch(r"SPADE public comparisons=(\d+)", records[0])
    if match is None:
        message = f"BRICKS={bricks} chain emitted a malformed comparison count"
        raise TopologyError(message)
    count = int(match.group(1))
    if count == 0:
        message = f"BRICKS={bricks} chain emitted zero public comparisons"
        raise TopologyError(message)
    if expected is not None and count != expected:
        message = (
            f"BRICKS={bricks} chain coverage changed: expected {expected} "
            f"public-output comparisons, got {count}"
        )
        raise TopologyError(message)
    return count


def validated_comparisons(output: str, *, bricks: int) -> int:
    """Require PASS and the retained aggregate comparison count."""
    if "PASS" not in output.splitlines():
        message = f"BRICKS={bricks} chain bench did not reach standalone PASS"
        raise TopologyError(message)
    return public_comparisons(
        output, bricks=bricks, expected=retained_comparisons(bricks)
    )


def retained_comparisons(bricks: int) -> int | None:
    """Return the retained count for a default-matrix chain width."""
    return dict(DEFAULT_COMPARISONS).get(bricks)


def retained_cascade_stimulus(root: Path) -> Path:
    """Return the hash-pinned public cascade stimulus."""
    path = root / CASCADE_STIMULUS
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if digest != CASCADE_STIMULUS_SHA256:
        message = (
            "Public cascade stimulus changed; review its coverage and update "
            "the retained hash and comparison counts together"
        )
        raise TopologyError(message)
    return path


def specialized_sources(root: Path, work: Path, bricks: int) -> list[Path]:
    """Specialize only the chain's BRICKS default."""
    rtl = root / "systemverilog/rtl"
    names = check_brick.MODULES + check_brick.CASCADE_MODULES
    chain = rtl / "br_cascade_chain.sv"
    text = chain.read_text(encoding="utf-8")
    default = "parameter int BRICKS = 2"
    if text.count(default) != 1:
        message = (
            "Expected exactly one BRICKS=2 default in br_cascade_chain.sv"
        )
        raise TopologyError(message)
    specialized = work / chain.name
    specialized.write_text(
        text.replace(default, f"parameter int BRICKS = {bricks}"),
        encoding="utf-8",
    )
    return [
        specialized if path == chain else path
        for path in (
            rtl / "pe_pkg.sv",
            *[rtl / f"{name}.sv" for name in names],
        )
    ]


def check_mode(
    transpiler: Path,
    *,
    root: Path,
    work: Path,
    spade: str,
    bricks: int,
) -> None:
    """Run public chain stimulus at one width."""
    mode = work / f"chain-{bricks}"
    mode.mkdir()
    sources = specialized_sources(root, mode, bricks)
    macro = (
        root / "systemverilog/testbench/macro" / f"{check_brick.MACRO}_sim.sv"
    )
    bench_source = retained_cascade_stimulus(root)
    (mode / "sources.sha256").write_text(
        "".join(
            hashlib.sha256(path.read_bytes()).hexdigest()
            + "  "
            + str(path.relative_to(root))
            + "\n"
            for path in [*sources, macro, bench_source]
        ),
        encoding="utf-8",
    )

    generated = mode / "generated"
    generated.mkdir()
    check_packed_views.run(
        [
            str(transpiler),
            "spade",
            "--ihp-sram",
            str(generated),
            *map(str, sources),
        ],
        root=root,
    )
    verilog = mode / "canonical.v"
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

    names = check_brick.MODULES + check_brick.CASCADE_MODULES
    references = check_canonical.reference_sources(
        [*sources, macro], work=mode, modules=(*names, check_brick.MACRO)
    )
    references.append(check_brick.reference_macro_source(macro, work=mode))
    chain = next(path for path in sources if path.stem == "br_cascade_chain")
    header = chain.read_text(encoding="utf-8").partition(");")[0]
    bench = mode / bench_source.name
    bench.write_text(
        check_brick.dual_bench(
            bench_source.read_text(encoding="utf-8"),
            header,
            module_name="br_cascade_chain",
        ),
        encoding="utf-8",
    )
    with (mode / "sources.sha256").open("a", encoding="utf-8") as manifest:
        digest = hashlib.sha256(bench.read_bytes()).hexdigest()
        manifest.write(f"{digest}  {bench.relative_to(root)}\n")
    binary = mode / "chain.vvp"
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            bench.stem,
            f"-P{bench.stem}.BRICKS={bricks}",
            "-o",
            str(binary),
            str(root / "systemverilog/rtl/pe_pkg.sv"),
            *map(str, references),
            str(verilog),
            str(bench),
        ],
        root=root,
    )
    output = check_packed_views.run(["vvp", "-N", str(binary)], root=root)
    (mode / "simulation.log").write_text(output, encoding="utf-8")
    comparisons = validated_comparisons(output, bricks=bricks)
    check_brick.check_structure(
        verilog, root=root, top="br_cascade_chain", copies=bricks
    )
    sys.stdout.write(
        f"PASS: BRICKS={bricks} linear chain, "
        f"{comparisons} known public-output comparisons\n"
    )


def main() -> int:
    """Run the chain matrix without single-brick traces."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", required=True, type=Path)
    parser.add_argument("--spade", default=os.environ.get("SPADE", "spade"))
    parser.add_argument(
        "--bricks",
        type=brick_counts,
        default=os.environ.get("BRICKS", ",".join(map(str, DEFAULT_BRICKS))),
        help=f"unique positive chain sizes (default: {DEFAULT_BRICKS})",
    )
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
        tempfile.mkdtemp(prefix="spade-topology-", dir=root / "target")
    )
    check_packed_views.record_tools(
        work, transpiler=transpiler, compiler=compiler_path
    )
    check_brick.resource_limits()
    for bricks in args.bricks:
        check_mode(
            transpiler,
            root=root,
            work=work,
            spade=str(compiler_path),
            bricks=bricks,
        )
    matrix = ",".join(str(count) for count in args.bricks)
    sys.stdout.write(
        f"PASS: Spade BRICKS={matrix} linear-chain matrix; "
        "known-public-output traces only, not arbitrary-topology or general "
        f"X/Z equivalence; artifacts in {work}\n"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
