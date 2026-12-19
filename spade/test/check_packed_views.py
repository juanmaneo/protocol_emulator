#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Check packed Spade views against canonical RTL and native slices."""

import argparse
import hashlib
import re
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- fixed tool argv.
import sys
import tempfile
from pathlib import Path


class PackedViewsError(RuntimeError):
    """A source, diagnostic, or equivalence gate failed."""


def invoke(
    command: list[str], *, root: Path
) -> subprocess.CompletedProcess[str]:
    """Run a tool, retaining output for expected failures."""
    sys.stdout.write("RUN " + " ".join(command) + "\n")
    sys.stdout.flush()
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- no shell; fixed tool argv.
        command, cwd=root, capture_output=True, text=True, check=False
    )
    sys.stdout.write(result.stdout + result.stderr)
    sys.stdout.flush()
    return result


def run(command: list[str], *, root: Path) -> str:
    """Require success and reject every warning or error."""
    result = invoke(command, root=root)
    result.check_returncode()
    output = result.stdout + result.stderr
    if re.search(
        r"\b(warnings?|errors?|fatal|sorry)\b", output, re.IGNORECASE
    ):
        message = f"Unexpected diagnostic from {command[0]}"
        raise PackedViewsError(message)
    return output


def record_tools(work: Path, *, transpiler: Path, compiler: Path) -> None:
    """Retain executable hashes and Spade package provenance."""
    manifest = "".join(
        f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path}\n"
        for path in (transpiler, compiler)
    )
    (work / "tools.sha256").write_text(manifest, encoding="utf-8")
    metadata = compiler.parent.parent / ".crates.toml"
    if metadata.is_file():
        (work / "spade-crates.toml").write_text(
            metadata.read_text(encoding="utf-8"), encoding="utf-8"
        )


def one_line(source: str, pattern: str) -> str:
    """Extract one canonical statement, rejecting source drift."""
    matches = list(re.finditer(pattern, source, re.MULTILINE))
    if len(matches) != 1:
        message = f"Expected one canonical statement matching {pattern!r}"
        raise PackedViewsError(message)
    return matches[0].group(0).strip()


def nibble_views(root: Path, work: Path) -> Path:
    """Build a bounded projection using unchanged canonical statements.

    Only register-view/shift wiring is projected. The full nibble is an
    unmodified simulation reference, not a translated CPU.
    """
    canonical = (root / "systemverilog/rtl/pe_nibble.sv").read_text(
        encoding="utf-8"
    )
    ports = [
        one_line(canonical, rf"^ *output +logic[^\n]*\b{name},? *$").rstrip(
            ","
        )
        + ","
        for name in ("reg_view", "q_view")
    ]
    registers = one_line(canonical, r"^ *logic[^\n]*\bregs; *$")
    shifts = [
        one_line(canonical, rf"^ *wire[^\n]*\b{name} *=.*; *$")
        for name in ("wb_shr", "wb_shl", "q_shr", "q_shl")
    ]
    copies = [
        one_line(canonical, rf"^ *assign +{name} *=.*; *$")
        for name in ("reg_view", "q_view")
    ]
    text = "\n".join(
        [
            *canonical.splitlines()[:2],
            "module spade_nibble_packed_views (",
            "input  logic       clk,",
            "input  logic       write_enable,",
            "input  logic [2:0] write_address,",
            "input  logic [2:0] read_address,",
            "input  logic [3:0] write_data,",
            "input  logic [3:0] alu_f,",
            "input  logic [3:0] q,",
            "input  logic       shr_in_f,",
            "input  logic       shr_in_q,",
            "input  logic       shl_in_f,",
            "input  logic       shl_in_q,",
            *ports,
            "output logic [3:0] wb_shr_view,",
            "output logic [3:0] wb_shl_view,",
            "output logic [3:0] q_shr_view,",
            "output logic [3:0] q_shl_view,",
            "output logic [3:0] read_word,",
            "output logic [2:0] read_slice",
            ");",
            registers,
            *shifts,
            "always_ff @(posedge clk)",
            "  if (write_enable) regs[write_address] <= write_data;",
            *copies,
            "assign wb_shr_view = wb_shr;",
            "assign wb_shl_view = wb_shl;",
            "assign q_shr_view = q_shr;",
            "assign q_shl_view = q_shl;",
            "assign read_word = regs[read_address];",
            "assign read_slice = regs[read_address][3:1];",
            "endmodule\n",
        ]
    )
    path = work / "spade_nibble_packed_views.sv"
    path.write_text(text, encoding="utf-8")
    return path


def compile_views(
    transpiler: Path, *, root: Path, work: Path, spade: str, source: Path
) -> Path:
    """Translate with the public CLI, then compile generated Spade."""
    generated = work / "generated"
    generated.mkdir()
    run(
        [
            str(transpiler),
            "spade",
            str(generated),
            str(source),
            str(root / "systemverilog/rtl/pe_pkg.sv"),
            str(root / "spade/test/spade_packed_ports.sv"),
            str(root / "spade/test/spade_packed_rank.sv"),
        ],
        root=root,
    )
    verilog = work / "views.v"
    run(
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


def compile_bench(verilog: Path, *, root: Path, work: Path) -> Path:
    """Compile canonical RTL with native and translated projections."""
    rtl = root / "systemverilog/rtl"
    binary = work / "packed-views.vvp"
    run(
        [
            "iverilog",
            "-g2012",
            "-Wall",
            "-c",
            str(root / "systemverilog/tools/timescale.f"),
            "-s",
            "tb_spade_packed_views",
            "-o",
            str(binary),
            str(rtl / "pe_pkg.sv"),
            str(rtl / "pe_alu_slice.sv"),
            str(rtl / "pe_nibble.sv"),
            str(work.parent / "reference_spade_nibble_packed_views.sv"),
            str(work.parent / "reference_spade_packed_ports.sv"),
            str(work.parent / "reference_spade_packed_rank.sv"),
            str(verilog),
            str(root / "spade/test/tb_spade_packed_views.sv"),
        ],
        root=root,
    )
    return binary


def check_existing_leaves(transpiler: Path, *, root: Path, work: Path) -> None:
    """Require byte-identical regeneration of three existing leaves."""
    leaves = ("br_sram", "pe_instruction_memory_bank", "pe_alu_slice")
    generated = work / "leaves"
    generated.mkdir()
    run(
        [
            str(transpiler),
            "spade",
            str(generated),
            str(root / "systemverilog/rtl/pe_pkg.sv"),
            *[
                str(root / "systemverilog/rtl" / f"{name}.sv")
                for name in leaves
            ],
        ],
        root=root,
    )
    for name in leaves:
        filename = f"{name}.spade"
        if (generated / filename).read_bytes() != (
            root / "spade/src" / filename
        ).read_bytes():
            message = f"Existing generated leaf changed: {filename}"
            raise PackedViewsError(message)
    sys.stdout.write(
        "PASS: three existing leaves regenerate byte-identically\n"
    )


def check_blocker(transpiler: Path, *, root: Path, work: Path) -> None:
    """Require full nibble translation, not just its packed views."""
    run(
        [
            str(transpiler),
            "spade",
            str(work),
            *[
                str(root / "systemverilog/rtl" / f"{name}.sv")
                for name in ("pe_nibble", "pe_pkg", "pe_alu_slice")
            ],
        ],
        root=root,
    )
    sys.stdout.write("PASS: canonical nibble translates completely\n")


def check_scalar_rejections(
    transpiler: Path, *, root: Path, work: Path
) -> None:
    """Reject scalar selections through the CLI and native compiler."""
    scalar_ports = "input logic d, output logic q"
    array_ports = (
        "input logic clk, input logic address, input logic d, output logic q"
    )
    array_body = (
        "logic cells[2]; always_ff @(posedge clk) cells[address] <= d; "
    )
    cases = (
        ("scalar_bit", scalar_ports, "assign q = d[0];"),
        ("scalar_part", scalar_ports, "assign q = d[0:0];"),
        (
            "scalar_wire_part",
            scalar_ports,
            "wire alias_value = d; assign q = alias_value[0:0];",
        ),
        ("scalar_target", scalar_ports, "assign q[0] = d;"),
        (
            "scalar_array_bit",
            array_ports,
            array_body + "assign q = cells[address][0];",
        ),
        (
            "scalar_array_part",
            array_ports,
            array_body + "assign q = cells[address][0:0];",
        ),
    )
    for name, ports, body in cases:
        rejected = work / name
        rejected.mkdir()
        source = rejected / f"{name}.sv"
        source.write_text(
            f"module {name} ({ports});\n{body}\nendmodule\n",
            encoding="utf-8",
        )
        result = invoke(
            [str(transpiler), "spade", str(rejected), str(source)],
            root=root,
        )
        expected = (
            f"module {name}: a packed select has no remaining dimension\n"
        )
        if (
            result.returncode != 1
            or result.stdout
            or result.stderr != expected
        ):
            message = f"Scalar selection did not reject precisely: {name}"
            raise PackedViewsError(message)
        if list(rejected.glob("*.spade")):
            message = f"Rejected scalar selection emitted output: {name}"
            raise PackedViewsError(message)
        native = invoke(
            [
                "iverilog",
                "-g2012",
                "-Wall",
                "-s",
                name,
                "-o",
                str(rejected / "native.vvp"),
                str(source),
            ],
            root=root,
        )
        if native.returncode == 0 or "error" not in native.stderr.lower():
            message = f"Native RTL did not reject scalar selection: {name}"
            raise PackedViewsError(message)
    sys.stdout.write(
        "PASS: six scalar selections rejected by CLI and Icarus\n"
    )


def check(transpiler: Path, *, root: Path, work: Path, spade: str) -> None:
    """Check equivalence, diagnostics and a reversal mutation."""
    check_blocker(transpiler, root=root, work=work)
    check_existing_leaves(transpiler, root=root, work=work)
    check_scalar_rejections(transpiler, root=root, work=work)
    source = nibble_views(root, work)
    ports = root / "spade/test/spade_packed_ports.sv"
    rank = root / "spade/test/spade_packed_rank.sv"
    for path in (source, ports, rank):
        text = path.read_text(encoding="utf-8")
        original = "module " + path.stem + " ("
        if text.count(original) != 1:
            message = f"Expected one module header in {path}"
            raise PackedViewsError(message)
        # Icarus needs a word alias for a dynamic packed-word slice.
        # The translated source retains the direct nested select.
        (work / f"reference_{path.name}").write_text(
            text.replace(
                original, "module reference_" + path.stem + " (", 1
            ).replace(
                "assign read_slice = regs[read_address][3:1];",
                "assign read_slice = read_word[3:1];",
            ),
            encoding="utf-8",
        )
    baseline = work / "baseline"
    baseline.mkdir()
    verilog = compile_views(
        transpiler, root=root, work=baseline, spade=spade, source=source
    )
    binary = compile_bench(verilog, root=root, work=baseline)
    output = run(["vvp", "-N", str(binary)], root=root)
    if "PASS" not in output.splitlines():
        message = "Packed-view simulation did not reach its PASS marker"
        raise PackedViewsError(message)
    for top in (
        "spade_nibble_packed_views",
        "spade_packed_ports",
        "spade_packed_rank",
    ):
        # Remove debug nets and split netlist ports so Verilator
        # sees bit dependencies, not false packed-output feedback paths.
        script = (
            "read_verilog -sv views.v; "
            f"hierarchy -check -top {top}; synth -top {top}; check -assert; "
            "clean -purge; splitnets -ports; check -assert; "
            f"write_verilog -noattr {top}.sv"
        )
        run(
            ["yosys", "-Q", "-q", "-e", ".*", "-p", script],
            root=verilog.parent,
        )
        run(
            [
                "verilator",
                "--lint-only",
                "-Wall",
                "--top-module",
                top,
                str(verilog.with_name(f"{top}.sv")),
            ],
            root=root,
        )
    check_reversed_order(
        transpiler, root=root, work=work, spade=spade, source=source
    )


def check_reversed_order(
    transpiler: Path, *, root: Path, work: Path, spade: str, source: Path
) -> None:
    """Require rejection of reversed packed-register order."""
    mutation = work / "reversed"
    mutation.mkdir()
    reversed_source = mutation / source.name
    source_text = source.read_text(encoding="utf-8")
    original = "assign reg_view = regs;"
    if source_text.count(original) != 1:
        message = "Expected one packed aggregate assignment to mutate"
        raise PackedViewsError(message)
    reversed_words = ", ".join(f"regs[{index}]" for index in range(8))
    reversed_source.write_text(
        source_text.replace(
            original, f"assign reg_view = {{{reversed_words}}};"
        ),
        encoding="utf-8",
    )
    wrong_verilog = compile_views(
        transpiler,
        root=root,
        work=mutation,
        spade=spade,
        source=reversed_source,
    )
    wrong_binary = compile_bench(wrong_verilog, root=root, work=mutation)
    result = invoke(["vvp", "-N", str(wrong_binary)], root=root)
    expected_failure = (
        "FAIL: packed register word order differs from independent expectation"
    )
    if result.returncode != 1 or expected_failure not in result.stdout:
        message = "Packed-view gate did not reject the reversed-word mutation"
        raise PackedViewsError(message)
    sys.stdout.write("PASS: reversed packed word order rejected\n")


def main() -> int:
    """Run in private scratch without changing checked-in HDL."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transpiler", required=True, type=Path)
    parser.add_argument("--spade", default="spade")
    parser.add_argument("--work", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    if args.work is None:
        (root / "target").mkdir(exist_ok=True)
        work = Path(
            tempfile.mkdtemp(prefix="spade-packed-", dir=root / "target")
        )
    else:
        work = args.work.resolve()
        work.mkdir(parents=True)
    compiler = shutil.which(args.spade)
    if compiler is None:
        message = f"Spade compiler not found: {args.spade}"
        raise PackedViewsError(message)
    check(args.transpiler.resolve(), root=root, work=work, spade=compiler)
    sys.stdout.write(f"PASS: Spade packed views; artifacts in {work}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
