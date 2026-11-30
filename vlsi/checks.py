#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Checks the layout that place_route.py saved. `drc` runs the Alliance design rule checker. `lvs`
# extracts the netlist from the layout with cougar, then lvx compares it with the logical netlist.
# The Alliance tools find the library cells through the MBK_* variables, and a layout that
# instantiates them does not parse without those variables. They come from the Coriolis
# framework, the same way the Coriolis design flow sets them, so they are not written out here.
# Run it inside the dev container: python3 vlsi/checks.py drc | lvs
import importlib
import os
import subprocess
import sys
from pathlib import Path

from coriolis.designflow.task import ShellEnv

PNR = Path(__file__).resolve().parent.parent / "target" / "vlsi" / "pnr"
LAYOUT = "protocol_emulator_r"
LOGICAL = "protocol_emulator"
EXTRACTED = "protocol_emulator_x"


def alliance_env() -> dict[str, str]:
    """The process environment with the Alliance variables set as the Coriolis flow sets them."""
    alliance_top = os.environ.get("ALLIANCE_TOP")
    if alliance_top is None:
        raise SystemExit("ALLIANCE_TOP is not set: run this inside the dev container")
    # The technology module registers the libraries that ShellEnv reads from the framework.
    importlib.import_module("coriolis.technos.symbolic.cmos")
    ShellEnv.RDS_TECHNO_NAME = (Path(alliance_top) / "etc" / "cmos.rds").as_posix()
    env = dict(os.environ)
    env.update(ShellEnv().shellEnv)
    env["RDS_TECHNO_NAME"] = ShellEnv.RDS_TECHNO_NAME
    return env


def run(command: list[str], env: dict[str, str]) -> None:
    """Runs one Alliance tool in the place-and-route directory and stops on a failed status."""
    result = subprocess.run(command, cwd=PNR, env=env, check=False)
    if result.returncode != 0:
        raise SystemExit(f"{command[0]} failed with status {result.returncode}")


def drc(env: dict[str, str]) -> None:
    run(["druc", LAYOUT], env)


def lvs(env: dict[str, str]) -> None:
    run(["cougar", LAYOUT, EXTRACTED], env)
    run(["lvx", "vst", "vst", LOGICAL, EXTRACTED], env)


COMMANDS = {"drc": drc, "lvs": lvs}


def main(argv: list[str]) -> int:
    if len(argv) != 2 or argv[1] not in COMMANDS:
        raise SystemExit("usage: checks.py drc | lvs")
    COMMANDS[argv[1]](alliance_env())
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
