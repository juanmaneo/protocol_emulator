# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Run the installed simulator through cocotb's Makefile API."""

import argparse
import os
import shutil

# Fixed argv only; no shell execution.
import subprocess  # ruff: ignore[suspicious-subprocess-import]
import sys
from pathlib import Path


def main() -> int:
    """Load cocotb VPI in a new build and require passing XML."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir()
    tests = Path(__file__).resolve().parent
    env = dict(os.environ)
    env["PATH"] = f"{Path(sys.executable).parent}:{env['PATH']}"
    env["PYTHONPATH"] = str(tests)
    config = shutil.which("cocotb-config", path=env["PATH"])
    make = shutil.which("make", path=env["PATH"])
    if config is None or make is None:
        message = "cocotb-config and make must be installed"
        raise FileNotFoundError(message)
    # Resolve the executable from this Python environment; fixed argv.
    location = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [config, "--makefiles"],
        env=env,
        capture_output=True,
        text=True,
        check=True,
        timeout=15,
    )
    commands = (
        [
            make,
            "-f",
            str(Path(location.stdout.strip()) / "Makefile.sim"),
            "SIM=icarus",
            "TOPLEVEL_LANG=verilog",
            "TOPLEVEL=cocotb_dut",
            "COCOTB_TEST_MODULES=cocotb_case",
            f"VERILOG_SOURCES={tests / 'fixtures/cocotb_dut.sv'}",
            f"SIM_BUILD={output / 'build'}",
            f"COCOTB_RESULTS_FILE={output / 'results.xml'}",
            "COMPILE_ARGS=-g2012 -Wall",
        ],
        [
            sys.executable,
            "-m",
            "cocotb_tools.check_results",
            str(output / "results.xml"),
        ],
    )
    for index, command in enumerate(commands):
        with (output / f"command-{index}.log").open("wb") as log:
            # Fixed argv for make/check_results; no shell execution.
            subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
                command,
                cwd=output,
                env=env,
                stdout=log,
                stderr=subprocess.STDOUT,
                check=True,
                timeout=120,
            )
    compilation = (output / "command-0.log").read_text(encoding="utf-8")
    if "warning:" in compilation.lower() or "sorry:" in compilation.lower():
        message = f"unexpected cocotb/compiler diagnostics: {output}"
        raise RuntimeError(message)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
