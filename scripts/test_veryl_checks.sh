#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Tool-dependent parameter-check regression. Needs python3, dune, iverilog, vvp and Veryl.
# VERYL may select a binary; otherwise use PATH or target/tools/bin/veryl.
# All generated sources, compiler outputs and the Dune build stay in a temporary directory.
set -eu
exec python3 - "$0" <<'PY'
import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

root = Path(sys.argv[1]).resolve().parent.parent
for tool in ("dune", "iverilog", "vvp"):
    if shutil.which(tool) is None:
        sys.exit("test_veryl_checks.sh: required tool not found: " + tool)
veryl = os.environ.get("VERYL") or shutil.which("veryl") or str(root / "target/tools/bin/veryl")
veryl = shutil.which(veryl)
if veryl is None:
    sys.exit("test_veryl_checks.sh: Veryl not found; install it or set VERYL")
checker = root / "ocaml/transpiler/test/check_error_checks.py"
tb = checker.with_name("error_checks_tb.sv")


def run(command, cwd=root):
    print("+ " + " ".join(map(str, command)), flush=True)
    subprocess.run(list(map(str, command)), cwd=cwd, check=True, timeout=300)


try:
    run(["cargo", "xtask", "lint-stubs"], root)
    tmp_root = root / "target/tmp"
    tmp_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="veryl-checks.", dir=tmp_root) as directory:
        work = Path(directory)
        build = work / "dune-build"
        run(["dune", "build", "./transpiler", "--build-dir=" + str(build)], root / "ocaml")
        project = work / "veryl"
        sources = project / "src"
        sources.mkdir(parents=True)
        for name in ("Veryl.toml", "Veryl.lock"):
            shutil.copyfile(root / "veryl" / name, project / name)
        run([build / "default/transpiler/bin/main.exe", "veryl", sources]
            + sorted((root / "rtl").glob("*.sv")))
        run([veryl, "build"], project)
        for label, design in (("generated", project / "sv"), ("rtl", root / "rtl")):
            print("Checking " + label, flush=True)
            run([sys.executable, checker, design, tb, work / label,
                 "--lib", root / "target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv"])

        # Exercise the checker itself: an ordinary compile error is never a parameter error,
        # even when it accompanies the exact expected $error message.
        spec = importlib.util.spec_from_file_location("check_error_checks", checker)
        checks = importlib.util.module_from_spec(spec)
        sys.dont_write_bytecode = True
        spec.loader.exec_module(checks)
        message = "pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES"
        diagnostic = "ERROR: pe_cache_hier.sv:1: " + message + "\n"
        for text in ("pe_cache_hier.sv:2: error: unknown module\n",
                     diagnostic + "pe_cache_hier.sv:2: error: unknown module\n"):
            reason = checks.check_bad(message, (), {"pe_cache_hier.sv"}, 1, text)
            if reason is None or not reason.startswith("ordinary compiler error:"):
                raise RuntimeError("checker accepted an ordinary compiler failure")
        print("PASS: ordinary compiler failures rejected", flush=True)

        # The old L1>=L2 bad top alone misses loss of the L2<L3 clause.
        mutant = work / "mutant"
        shutil.copytree(project / "sv", mutant)
        path = mutant / "pe_cache_hier.sv"
        text = path.read_text()
        clause = " && (L2_LINES < L3_LINES)"
        if text.count(clause) != 1:
            raise RuntimeError("cannot locate unique L2<L3 clause for mutation")
        path.write_text(text.replace(clause, ""))
        result = subprocess.run([sys.executable, str(checker), str(mutant), str(tb),
                                 str(work / "mutant-check")], capture_output=True, text=True,
                                timeout=300)
        print(result.stdout, end="", flush=True)
        failures = [line for line in result.stdout.splitlines() if line.startswith("FAIL ")]
        expected = "FAIL tb_hier_bad_order: expected message not printed, elaboration exit 0"
        if result.returncode != 1 or failures != [expected] or result.stderr:
            raise RuntimeError("mutation did not fail exclusively on tb_hier_bad_order: " + result.stderr)
        print("PASS: dropped L2<L3 clause detected (expected mutant failure)", flush=True)
    print("PASS: Veryl and RTL parameter checks; mutation sensitivity verified")
except (OSError, RuntimeError, subprocess.SubprocessError) as error:
    sys.exit("test_veryl_checks.sh: " + str(error))
PY
