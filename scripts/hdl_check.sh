#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Checks the Veryl and Spade designs by compiling each to SystemVerilog and linting the output.
#
# 1. Veryl: `veryl build` in veryl/ writes one .sv per module to veryl/sv/.
# 2. Spade: `spade --omit-stdlib` compiles every spade/src/*.spade into spade/build/spade.sv.
#    The files form one flat namespace, so they need no `mod` or `use` between them.
# 3. Verilator lint (-Wall) and a grep for negedge on both outputs.
#
# A design with no sources yet is skipped.
#
# Usage: scripts/hdl_check.sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
checked=0

# DECLFILENAME: a generated file cannot match each of its modules. EOFNEWLINE: spade omits the
# final newline. MULTITOP: a design can have several entities that no other entity instantiates.
lint() {
  verilator --lint-only -Wall -Wno-DECLFILENAME -Wno-EOFNEWLINE -Wno-MULTITOP "$@"
}

if ls "$root"/veryl/src/*.veryl >/dev/null 2>&1; then
  rm -rf "$root/veryl/sv"
  (cd "$root/veryl" && veryl build --quiet)
  if grep -n negedge "$root"/veryl/sv/*.sv; then
    echo "negedge found in Veryl output: all state changes must be on posedge clk"
    exit 1
  fi
  lint "$root"/veryl/sv/*.sv
  checked=$((checked + 1))
else
  echo "skipped Veryl: no sources in veryl/src"
fi

if ls "$root"/spade/src/*.spade >/dev/null 2>&1; then
  mkdir -p "$root/spade/build"
  spade --omit-stdlib -o "$root/spade/build/spade.sv" "$root"/spade/src/*.spade
  if grep -n negedge "$root/spade/build/spade.sv"; then
    echo "negedge found in Spade output: all state changes must be on posedge clk"
    exit 1
  fi
  lint "$root/spade/build/spade.sv"
  checked=$((checked + 1))
else
  echo "skipped Spade: no sources in spade/src"
fi

if [ "$checked" -eq 0 ]; then
  echo "no HDL sources yet: nothing checked"
  exit 0
fi
echo "Veryl and Spade lint clean ($checked design(s) checked)"
