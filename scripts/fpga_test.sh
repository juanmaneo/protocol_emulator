#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Runs an Icarus test of the Arty top, decoding the OLED SPI stream to catch pin-map regressions.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/fpga"
mkdir -p "$out"

(cd "$root" && cargo xtask fpga)
iverilog -g2012 -Wall -c "$root/scripts/timescale.f" -s tb_arty_a7_top -o "$out/tb_arty_a7_top.vvp" \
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
(cd "$out" && vvp -n ./tb_arty_a7_top.vvp)
