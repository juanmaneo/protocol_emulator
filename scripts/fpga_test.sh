#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Runs an Icarus test of the Arty top, decoding the OLED SPI stream to catch pin-map regressions.
#
# Every tool warning is an error: iverilog and vvp exit 0 on a warning, so their output must not
# contain "warning" or "sorry" (case-insensitive). The simulation must also print its final PASS.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/fpga"
mkdir -p "$out" "$root/target/tmp"
tmp=$(mktemp -d "$root/target/tmp/fpga_test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

# Runs a command; fails, showing its output, if it exits nonzero or prints a warning. The output
# is shown either way.
clean() {
  status=0
  "$@" >"$tmp/tool.log" 2>&1 || status=$?
  cat "$tmp/tool.log"
  if [ "$status" -ne 0 ] || grep -Eiq 'warning|sorry' "$tmp/tool.log"; then
    echo "failed or warned: $*"
    exit 1
  fi
}

(cd "$root" && clean cargo xtask fpga)
clean iverilog -g2012 -Wall -c "$root/scripts/timescale.f" -s tb_arty_a7_top \
  -o "$out/tb_arty_a7_top.vvp" \
  "$root/rtl/pe_pkg.sv" \
  "$root/rtl/pe_alu_slice.sv" \
  "$root/rtl/pe_instruction_memory_bank.sv" \
  "$root/rtl/pe_instruction_memory.sv" \
  "$root/rtl/protocol_emulator.sv" \
  "$root/fpga/arty_a7_oled_init.sv" \
  "$root/fpga/arty_a7_spi_monitor.sv" \
  "$root/fpga/arty_a7_oled_spi_demo.sv" \
  "$root/fpga/arty_a7_top.sv" \
  "$out/spi_master_rom.sv" \
  "$root/fpga/tb_arty_a7_top.sv"
(cd "$out" && clean vvp -n ./tb_arty_a7_top.vvp)
if ! grep -q '^PASS: OLED refreshes' "$tmp/tool.log"; then
  echo "Arty A7 testbench did not pass"
  exit 1
fi
