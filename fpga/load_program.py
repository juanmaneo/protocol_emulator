#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Compatibility launcher for the Rust Arty USB-UART loader."""

import pathlib
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- no shell.
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def main() -> int:
    """Run the Rust FPGA loader and return its exit status."""
    cargo = shutil.which("cargo")
    if cargo is None:
        raise FileNotFoundError("cargo")

    try:
        subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- argv.
            [cargo, "xtask", "fpga-load", *sys.argv[1:]],
            cwd=ROOT,
            check=True,
        )
    except subprocess.CalledProcessError as error:
        return error.returncode
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
