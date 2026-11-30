#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Simulates the netlist from synth.sh on every examples/*.hex with several pin inputs, and
# requires its trace to match the RTL trace. The RTL is already checked against the Rust model
# by scripts/sv_check.sh, so the RTL is the reference here. The netlist's sxlib cells are
# simulated with models written from sxlib.lib (sxlib_models.py). Run synth.sh first, and
# inside the dev container, where ALLIANCE_TOP is set.
#
# Usage: vlsi/netlist_check.sh [cycles]   (default 200)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/vlsi"
lib="$ALLIANCE_TOP/cells/sxlib/sxlib.lib"
cycles=${1:-200}
rtl="$root/rtl/pe_pkg.sv $root/rtl/pe_alu_slice.sv $root/rtl/pe_instruction_memory_bank.sv $root/rtl/pe_instruction_memory.sv $root/rtl/protocol_emulator.sv"
tb="$root/tb/tb_protocol_emulator.sv"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ ! -f "$out/protocol_emulator.v" ]; then
  echo "missing $out/protocol_emulator.v: run vlsi/synth.sh first"
  exit 1
fi
python3 "$root/vlsi/sxlib_models.py" "$lib" "$out/sxlib_models.v"
iverilog -g2012 -o "$tmp/rtl.vvp" $rtl "$tb"
iverilog -g2012 -DNETLIST -o "$tmp/net.vvp" "$root/rtl/pe_pkg.sv" "$out/protocol_emulator.v" "$out/sxlib_models.v" "$tb"

runs=0
failed=0
for hex in "$root"/examples/*.hex; do
  # $readmemh does not understand comments, so strip them and pad to the full IMEM.
  sed -e 's/#.*//' "$hex" | grep -v '^[[:space:]]*$' >"$tmp/prog.hex"
  words=$(wc -l <"$tmp/prog.hex")
  yes E000 | head -n $((64 - words)) >>"$tmp/prog.hex"
  for pins in 00 02 A5 FF; do
    runs=$((runs + 1))
    vvp -n "$tmp/rtl.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" >"$tmp/rtl.out" 2>&1
    vvp -n "$tmp/net.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" >"$tmp/net.out" 2>&1
    if [ ! -s "$tmp/rtl.out" ] || ! cmp -s "$tmp/rtl.out" "$tmp/net.out"; then
      echo "MISMATCH: $(basename "$hex") pins=$pins"
      diff "$tmp/rtl.out" "$tmp/net.out" | head -n 10 || true
      failed=$((failed + 1))
    fi
  done
done

if [ "$failed" -ne 0 ]; then
  echo "$failed mismatches in $runs runs"
  exit 1
fi
echo "netlist matches the RTL in all $runs runs ($cycles cycles)"
