#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Runs Vivado on the hierarchical Yosys netlist; Vivado is kept out of the development image because its install
# is user-managed and its license terms are separate from this project.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
: "${VIVADO_ROOT:?Set VIVADO_ROOT to the Vivado installation directory}"
vivado="$VIVADO_ROOT/bin/vivado"
if [ ! -x "$vivado" ]; then
  echo "Vivado executable not found: $vivado" >&2
  exit 1
fi

# The installed Vivado bundle includes its compatible ncurses runtime here, but its launcher does
# not add this directory to the loader path on non-Ubuntu hosts.
LD_LIBRARY_PATH="$VIVADO_ROOT/lib/lnx64.o/Ubuntu/24${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export LD_LIBRARY_PATH
mkdir -p "$root/target/fpga"
cd "$root/target/fpga"
exec "$vivado" -mode batch -source "$root/fpga/build.tcl" -log vivado.log -journal vivado.jou
