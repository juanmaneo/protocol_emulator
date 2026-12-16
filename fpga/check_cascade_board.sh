#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Read-only availability gate. Does not synthesize, constrain pins, or program.
# Usage: VIVADO=/path/to/vivado sh fpga/check_cascade_board.sh [tools|hardware]
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
out="$root/target/fpga/cascade_inventory"
mkdir -p "$out"
printf 'BLOCKED: availability check has not completed\n' >"$out/status.txt"
mode=${1:-tools}
if [ "$#" -gt 1 ]; then
    echo 'usage: sh fpga/check_cascade_board.sh [tools|hardware]' >&2
    exit 2
fi
case "$mode" in
    tools|hardware) ;;
    *) echo 'usage: sh fpga/check_cascade_board.sh [tools|hardware]' >&2; exit 2 ;;
esac
vivado=${VIVADO:-vivado}
if ! command -v "$vivado" >/dev/null 2>&1; then
    printf 'BLOCKED: Vivado executable not found: %s\n' "$vivado" | tee "$out/status.txt" >&2
    exit 1
fi
if ! command -v timeout >/dev/null 2>&1; then
    printf 'BLOCKED: timeout executable not found\n' | tee "$out/status.txt" >&2
    exit 1
fi
# Keep Vivado-generated work files out of the repository root. Hardware discovery
# has a finite deadline and is opt-in: no default server or first-target selection.
if (cd "$out" && timeout 60s "$vivado" -mode batch -nojournal -nolog -notrace \
    -source "$root/fpga/cascade_inventory.tcl" -tclargs "$mode") >"$out/inventory.log" 2>&1; then
    cat "$out/inventory.log"
else
    cat "$out/inventory.log" >&2
    printf 'BLOCKED: %s inventory failed; see inventory.log (timeout is also a failure)\n' \
        "$mode" | tee "$out/status.txt" >&2
    exit 1
fi
if ! grep -Fxq "AVAILABLE: $mode" "$out/inventory.log"; then
    printf 'BLOCKED: Vivado did not produce the expected availability verdict\n' | tee "$out/status.txt" >&2
    exit 1
fi
printf 'AVAILABLE: %s only; no cascade bitstream, connector assignment, or timing signoff\n' \
    "$mode" | tee "$out/status.txt"
