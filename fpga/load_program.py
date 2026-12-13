#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Compatibility launcher for the Rust Arty USB-UART loader."""

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
result = subprocess.run(
    ["cargo", "xtask", "fpga-load", *sys.argv[1:]],
    cwd=ROOT,
    check=False,
)
raise SystemExit(result.returncode)
