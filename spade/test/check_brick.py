#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Co-simulate the brick on canonical and seeded RTL traces."""

import argparse
import hashlib
import json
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


MODULES = (
    "pe_alu_slice",
    "pe_nibble",
    "pe_instruction_memory_bank",
    "pe_instruction_memory",
    "protocol_emulator",
    "pe_cpu32",
    "br_cpu_sram_client",
    "br_efpga_client",
    "br_sram_arbiter",
    "br_sram_macro",
    "br_efpga",
    "etpu",
    "etpu_port",
    "etpu_single",
    "br_brick",
)
MACRO = "RM_IHPSG13_1P_64x16_c2"
CASCADE_MODULES = (
    "br_cascade_edge",
    "br_cascade_supervisor",
    "br_cascade_chain",
)


class BrickError(RuntimeError):
    """A production brick comparison or contract check failed."""


def dual_bench(
    bench: str, header: str, *, module_name: str = "br_brick"
) -> str:
    """Add raw Spade beside native, leaving the stimulus unchanged."""
    instance = re.search(
        r"\b"
        + re.escape(module_name)
        + r"(?:\s*#\(.*?\))?\s+dut\s*\((.*?)\);",
        bench,
        re.DOTALL,
    )
    if instance is None:
        message = "Expected one canonical br_brick dut instance"
        raise BrickError(message)
    connections = {
        match[0]: match[1] or match[0]
        for match in re.findall(r"\.(\w+)(?:\(([^()]*)\))?", instance[1])
    }
    ports = re.findall(
        r"^\s*(input|output)\s+logic\s*((?:\[[^\]]+\]\s*)*)"
        r"(\w+)\s*(?:=\s*([^,\n]+))?\s*,?\s*$",
        header,
        re.MULTILINE,
    )
    if not ports:
        message = "Canonical brick port declarations were not found"
        raise BrickError(message)
    declarations = ["integer spade_checks = 0;"]
    actual = []
    inputs = []
    comparisons = []
    native = instance[0].replace(module_name, "reference_" + module_name, 1)
    for direction, raw_dimensions, name, default in ports:
        dimensions = raw_dimensions.replace("N_OUT", "8").replace("N_EXT", "8")
        if direction == "input":
            value = connections.get(name, default)
            if not value:
                message = f"Unconnected required brick input {name}"
                raise BrickError(message)
            inputs.append(f".{name}_i({value})")
            continue
        expected = connections.get(name)
        if expected is None:
            expected = "spade_reference_" + name
            declarations.append(f"wire {dimensions} {expected};")
            native = native[:-2] + f",.{name}({expected}));"
        observed = "spade_actual_" + name
        declarations.append(f"wire {dimensions} {observed};")
        actual.append(observed)
        comparisons.append(
            f"if (!$isunknown({expected})) begin\n"
            f"  if ({observed} !== {expected})\n"
            f'    $fatal(1, "FAIL: Spade brick {name} at %0t", $time);\n'
            "  spade_checks++;\nend"
        )

    translated = (
        module_name
        + " translated("
        + ",".join([*inputs, ".output__({" + ",".join(actual) + "})"])
        + ");"
    )

    # Use the shared 1 ns/1 ps timescale without mixing explicit and
    # default simulation units.
    uniform_bench = bench.replace("`timescale 1ns/1ps\n", "")
    return uniform_bench.replace(
        instance[0],
        "\n".join(declarations)
        + "\n"
        + native
        + "\n"
        + translated
        + "\n"
        + "always @(posedge clk) begin #1;\n"
        + "\n".join(comparisons)
        + "\nend\nfinal begin "
        + '$display("SPADE public comparisons=%0d", spade_checks); end\n',
        1,
    )


def compile_bench(
    bench: Path, *, root: Path, references: list[Path], verilog: Path
) -> Path:
    """Compile native and raw Spade with the same stimulus."""
    binary = bench.with_suffix(".vvp")
    check_packed_views.run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            bench.stem,
            "-o",
            str(binary),
            str(root / "systemverilog/rtl/pe_pkg.sv"),
            *map(str, references),
            str(verilog),
            str(bench),
        ],
        root=root,
    )
    return binary


def run_traces(
    *,
    root: Path,
    work: Path,
    references: list[Path],
    verilog: Path,
    trace_tool: Path,
) -> None:
    """Reuse the independent directed and four seeded brick traces."""
    header = (
        (root / "systemverilog/rtl/br_brick.sv")
        .read_text(encoding="utf-8")
        .partition(");")[0]
    )
    for relative in (
        "systemverilog/testbench/veryl/tb_brick_equivalence.sv",
        "ocaml/hardcaml/test/tb_hardcaml_brick_trace.sv",
    ):
        source = root / relative
        bench = work / source.name
        bench.write_text(
            dual_bench(source.read_text(encoding="utf-8"), header),
            encoding="utf-8",
        )
        binary = compile_bench(
            bench, root=root, references=references, verilog=verilog
        )
        if source.stem == "tb_brick_equivalence":
            trace = work / "canonical.trace"
            check_packed_views.run(
                ["vvp", "-N", str(binary), f"+TRACE={trace}"], root=root
            )
            check_packed_views.run(
                [str(trace_tool), "replay", str(trace)], root=work
            )
        else:
            for seed in (1, 7, 42, 99):
                stimulus = work / f"seed-{seed}.inputs"
                trace = work / f"seed-{seed}.trace"
                check_packed_views.run(
                    [str(trace_tool), "stimulus", str(seed), str(stimulus)],
                    root=work,
                )
                check_packed_views.run(
                    [
                        "vvp",
                        "-N",
                        str(binary),
                        f"+STIMULUS={stimulus}",
                        f"+TRACE={trace}",
                    ],
                    root=root,
                )
                check_packed_views.run(
                    [str(trace_tool), "stress", str(trace)], root=work
                )


def check_components(
    *, root: Path, work: Path, references: list[Path], verilog: Path
) -> None:
    """Check macro unknown/hold behavior and the signed MAC."""
    for name in ("tb_spade_macro", "tb_spade_etpu"):
        bench = work / (name + ".sv")
        shutil.copyfile(root / "spade/test" / bench.name, bench)
        binary = compile_bench(
            bench, root=root, references=references, verilog=verilog
        )
        check_packed_views.run(["vvp", "-N", str(binary)], root=root)


def check_mutations(
    *, root: Path, work: Path, references: list[Path], verilog: Path
) -> None:
    """Require public divergence for each real client mutation."""
    source = work / "reference_br_brick.sv"
    original = source.read_text(encoding="utf-8")
    sites = (
        (
            "cpu-store",
            "req_wdata[0] = cpu_sram_req_wdata;",
            "req_wdata[0] = cpu_sram_req_wdata ^ 16'h0001;",
        ),
        (
            "fabric-store",
            "req_wdata[2] = efpga_req_wdata;",
            "req_wdata[2] = efpga_req_wdata ^ 16'h0001;",
        ),
        ("etpu-count", "ETPU_STREAM_COUNT = 6'd2", "ETPU_STREAM_COUNT = 6'd1"),
    )
    for name, before, after in sites:
        if original.count(before) != 1:
            message = f"Mutation site {name} drifted"
            raise BrickError(message)
        case = work / name
        case.mkdir()
        changed = case / source.name
        changed.write_text(original.replace(before, after), encoding="utf-8")
        bench = case / "tb_hardcaml_brick_trace.sv"
        shutil.copyfile(work / bench.name, bench)
        binary = compile_bench(
            bench,
            root=root,
            references=[changed if p == source else p for p in references],
            verilog=verilog,
        )
        result = check_packed_views.invoke(
            [
                "vvp",
                "-N",
                str(binary),
                f"+STIMULUS={work / 'seed-1.inputs'}",
                f"+TRACE={case / 'mutation.trace'}",
            ],
            root=root,
        )
        if result.returncode != 1 or "FAIL: Spade brick" not in result.stdout:
            message = f"Public-port co-simulation did not detect {name}"
            raise BrickError(message)
        sys.stdout.write(f"PASS: {name} mutation rejected\n")


def check_cascade(
    *, root: Path, work: Path, references: list[Path], verilog: Path
) -> None:
    """Compare the directed public two-brick cascade test."""
    source = root / "systemverilog/testbench/rtl/tb_br_cascade_chain.sv"
    header = (
        (root / "systemverilog/rtl/br_cascade_chain.sv")
        .read_text(encoding="utf-8")
        .partition(");")[0]
    )
    bench = work / source.name
    bench.write_text(
        dual_bench(
            source.read_text(encoding="utf-8"),
            header,
            module_name="br_cascade_chain",
        ),
        encoding="utf-8",
    )
    binary = compile_bench(
        bench, root=root, references=references, verilog=verilog
    )
    check_packed_views.run(["vvp", "-N", str(binary)], root=root)
    check_structure(verilog, root=root, top="br_cascade_chain", copies=2)


def check_structure(
    verilog: Path, *, root: Path, top: str = "br_brick", copies: int = 1
) -> None:
    """Count SRAM wrappers and actual clients in the hierarchy."""
    netlist = verilog.parent / (top + ".json")
    check_packed_views.run(
        [
            "yosys",
            "-Q",
            "-q",
            "-e",
            ".*",
            "-p",
            f"read_verilog -sv {verilog}; hierarchy -check -top {top}; "
            f"proc; opt_clean; check -assert; write_json {netlist}",
        ],
        root=root,
    )
    modules = json.loads(netlist.read_text(encoding="utf-8"))["modules"]
    counts: dict[str, int] = {}

    def visit(name: str) -> None:
        base = re.sub(r"__p\d+$", "", name)
        counts[base] = counts.get(base, 0) + 1
        for cell in modules[name]["cells"].values():
            if cell["type"] in modules:
                visit(cell["type"])

    visit(top)
    for name in (
        MACRO,
        "br_sram_macro",
        "br_cpu_sram_client",
        "br_efpga_client",
        "br_efpga",
        "etpu_single",
        "etpu",
    ):
        if counts.get(name) != copies:
            message = (
                f"Expected {copies} real {name}, found {counts.get(name, 0)}"
            )
            raise BrickError(message)
    sys.stdout.write(
        f"PASS: {copies} SRAM macros and all real brick clients\n"
    )


def resource_limits() -> None:
    """Cap this runner and its compiler/simulator child processes."""
    _, hard = resource.getrlimit(resource.RLIMIT_AS)
    resource.setrlimit(resource.RLIMIT_AS, (3 * 1024**3, hard))
    _, stack_hard = resource.getrlimit(resource.RLIMIT_STACK)
    resource.setrlimit(resource.RLIMIT_STACK, (64 * 1024**2, stack_hard))
    os.environ["RUST_MIN_STACK"] = str(64 * 1024**2)


def reference_macro_source(macro: Path, *, work: Path) -> Path:
    """Rename the native macro using the shared simulation timescale."""
    reference = work / "reference_macro.sv"
    source = macro.read_text(encoding="utf-8")
    # Use the command-file timescale for all units. A lone directive
    # makes Icarus diagnose inherited/missing timescales.
    timescale = "`timescale 1ns / 1ps\n"
    if source.count(timescale) != 1:
        message = "Native macro timescale changed; review simulation units"
        raise BrickError(message)
    reference.write_text(
        re.sub(
            r"\b" + MACRO + r"\b",
            "reference_" + MACRO,
            source.replace(timescale, ""),
        ),
        encoding="utf-8",
    )
    return reference


def main() -> int:
    """Run bounded checks, retaining evidence under target."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", type=Path, required=True)
    parser.add_argument("--trace-tool", type=Path, required=True)
    parser.add_argument("--spade", default="spade")
    parser.add_argument("--work", type=Path)
    parser.add_argument("--cascade", action="store_true")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    resource_limits()
    spade = shutil.which(args.spade)
    if spade is None:
        parser.error("Spade compiler not found")
    work = (
        args.work.resolve()
        if args.work
        else Path(tempfile.mkdtemp(prefix="spade-brick-", dir=root / "target"))
    )
    work.mkdir(exist_ok=True)
    generated = work / "generated"
    generated.mkdir()
    rtl = root / "systemverilog/rtl"
    names = MODULES + (CASCADE_MODULES if args.cascade else ())
    sources = [rtl / "pe_pkg.sv", *[rtl / f"{name}.sv" for name in names]]
    macro = root / "systemverilog/testbench/macro" / f"{MACRO}_sim.sv"
    manifest = "".join(
        hashlib.sha256(path.read_bytes()).hexdigest()
        + "  "
        + str(path.relative_to(root))
        + "\n"
        for path in [*sources, macro]
    )
    (work / "sources.sha256").write_text(manifest, encoding="utf-8")
    sys.stdout.write(f"Artifacts: {work}\n")
    check_packed_views.run(
        [
            str(args.transpiler.resolve()),
            "spade",
            "--ihp-sram",
            str(generated),
            *map(str, sources),
        ],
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
    references = check_canonical.reference_sources(
        [*sources, macro], work=work, modules=(*names, MACRO)
    )
    # The macro's suffixed filename requires explicit module renaming.
    references.append(reference_macro_source(macro, work=work))
    run_traces(
        root=root,
        work=work,
        references=references,
        verilog=verilog,
        trace_tool=args.trace_tool.resolve(),
    )
    check_components(
        root=root, work=work, references=references, verilog=verilog
    )
    check_mutations(
        root=root, work=work, references=references, verilog=verilog
    )
    check_structure(verilog, root=root)
    if args.cascade:
        check_cascade(
            root=root, work=work, references=references, verilog=verilog
        )
    sys.stdout.write("PASS: production Spade brick canonical + four seeds\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
