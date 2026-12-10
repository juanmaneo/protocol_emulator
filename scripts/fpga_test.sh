#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Runs an Icarus test of the Arty top, one Matriochki brick. The bench loads fpga/spi_master_brick.hex
# over the UART and checks the SPI demo and the OLED waveform stream, then loads a trapping program.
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

# The bench reads exactly 64 IMEM words. Strip the comments, then pad the program with NOPs (0xE000),
# as the brick's IMEM does after reset.
awk '{ sub(/#.*/, "") } NF { print $1; n++ } END { for (; n < 64; n++) print "E000" }' \
  "$root/fpga/spi_master_brick.hex" >"$tmp/imem.hex"

(cd "$root" && clean python3 -W error -m unittest discover -s fpga -p 'test_*.py')

clean iverilog -g2012 -Wall -c "$root/scripts/timescale.f" -s tb_arty_a7_top \
  -o "$out/tb_arty_a7_top.vvp" \
  "$root/rtl/pe_pkg.sv" \
  "$root/rtl/pe_alu_slice.sv" \
  "$root/rtl/pe_nibble.sv" \
  "$root/rtl/pe_instruction_memory_bank.sv" \
  "$root/rtl/pe_instruction_memory.sv" \
  "$root/rtl/protocol_emulator.sv" \
  "$root/rtl/pe_cpu32.sv" \
  "$root/rtl/pe_cache.sv" \
  "$root/rtl/pe_cache_bridge.sv" \
  "$root/rtl/pe_cache_hier.sv" \
  "$root/rtl/br_efpga.sv" \
  "$root/rtl/br_efpga_client.sv" \
  "$root/rtl/br_sram_arbiter.sv" \
  "$root/rtl/br_cache.sv" \
  "$root/fpga/br_sram_macro.sv" \
  "$root/rtl/br_bridge.sv" \
  "$root/rtl/etpu.sv" \
  "$root/rtl/etpu_port.sv" \
  "$root/rtl/etpu_dual.sv" \
  "$root/rtl/br_etpu_grid.sv" \
  "$root/rtl/br_brick.sv" \
  "$root/fpga/arty_a7_uart_rx.sv" \
  "$root/fpga/arty_a7_brick_loader.sv" \
  "$root/fpga/arty_a7_oled_init.sv" \
  "$root/fpga/arty_a7_spi_monitor.sv" \
  "$root/fpga/arty_a7_oled_spi_demo.sv" \
  "$root/fpga/arty_a7_top.sv" \
  "$root/fpga/tb_arty_a7_top.sv"
(cd "$out" && clean vvp -n ./tb_arty_a7_top.vvp +IMEM="$tmp/imem.hex")
if ! grep -q '^PASS: ' "$tmp/tool.log"; then
  echo "Arty A7 testbench did not pass"
  exit 1
fi
