#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Places and routes the netlist from synth.sh with Coriolis. Coriolis finds the cell by name in
# the working directory, so the VST is copied to target/vlsi/pnr and the tool runs there, and
# the old layout is removed so a failed run cannot leave a stale one behind. Run it inside the
# dev container, where ALLIANCE_TOP and the Coriolis Python modules are set up.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
pnr="$root/target/vlsi/pnr"
rm -rf "$pnr"
mkdir -p "$pnr"
cp "$root/target/vlsi/protocol_emulator.vst" "$pnr/"
cd "$pnr"
python3 "$root/vlsi/place_route.py"
ls -l "$pnr"
