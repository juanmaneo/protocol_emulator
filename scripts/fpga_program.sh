#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Programs the Arty A7-35T with target/fpga/arty_a7_top.bit via Vivado batch mode, using the
# bundled ncurses runtime so it works on non-Ubuntu hosts without launching the GUI.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
: "${VIVADO_ROOT:?Set VIVADO_ROOT to the Vivado installation directory}"
vivado="$VIVADO_ROOT/bin/vivado"
if [ ! -x "$vivado" ]; then
  echo "Vivado executable not found: $vivado" >&2
  exit 1
fi

LD_LIBRARY_PATH="$VIVADO_ROOT/lib/lnx64.o/Ubuntu/24${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export LD_LIBRARY_PATH
mkdir -p "$root/target/fpga"
cd "$root/target/fpga"
exec "$vivado" -mode batch -source "$root/fpga/program.tcl" \
  -log vivado_program.log -journal vivado_program.jou
