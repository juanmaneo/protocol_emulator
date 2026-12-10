#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Lints and synthesises the Arty A7 top level (fpga/arty_a7_top.sv, one Matriochki brick) with Yosys
# only, for the Artix-7 (XC7A35T). It writes a hierarchical Verilog netlist for Vivado and the cell
# usage to target/fpga/. The brick uses fpga/br_sram_macro.sv, the FPGA stand-in for the IHP macro,
# so rtl/br_sram_macro.sv is not in the list. Run it inside the dev container.
#
# Every tool warning is an error: Verilator (-Wall) and Yosys (-e '.*') exit nonzero on one.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/fpga"
mkdir -p "$out"
set -- "$root/rtl/pe_pkg.sv" \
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
  "$root/fpga/arty_a7_top.sv"

verilator --lint-only -Wall --top-module arty_a7_top "$@"

# Cell usage of a plain synthesis, then the netlist for Vivado. The netlist run splits partially used
# primitive buses so dead aliases can be removed before Vivado reads them. It also makes unspecified
# power-up state deterministic, because Vivado rejects unknown FF INIT values, and it omits Yosys's
# integer-valued keep metadata. Yosys reads the .sv files given as arguments with read_verilog -sv.
(cd "$out" && yosys -q -e '.*' -p "synth_xilinx -family xc7 -top arty_a7_top; check -assert; tee -o $out/utilization_plain.txt stat" "$@")
(cd "$out" && yosys -q -e '.*' -p "synth_xilinx -family xc7 -nocarry -top arty_a7_top; splitnets -driver; clean -purge; setundef -zero -params; check -assert; write_verilog -noattr $out/arty_a7_top.v; tee -o $out/utilization.txt stat" "$@")

# The design totals are the cell counts after the second "Count including submodules" header of the
# hierarchy report. Distributed RAM cells are counted apart from the LUT primitives.
awk '
  /Count including submodules/ { n++ }
  n == 2 && NF == 2 && $1 ~ /^[0-9]+$/ {
    if ($2 ~ /^LUT[1-6]$/) lut += $1
    else if ($2 ~ /^FD/) ff += $1
    else if ($2 ~ /^RAMB36/) bram36 += $1
    else if ($2 ~ /^RAMB18/) bram18 += $1
    else if ($2 ~ /^DSP48/) dsp += $1
    else if ($2 ~ /^RAM/) lutram += $1
  }
  END {
    printf "Arty A7-35T (XC7A35T) utilisation from Yosys synth_xilinx, plain run:\n"
    printf "  LUT1-6        %6d of 20800  (%.0f%%)\n", lut, 100 * lut / 20800
    printf "  LUTRAM cells  %6d (RAM32M, RAM64X1S; not in the LUT count)\n", lutram
    printf "  FF            %6d of 41600  (%.0f%%)\n", ff, 100 * ff / 41600
    printf "  BRAM36        %6.1f of 50     (%.0f%%; RAMB18 halved)\n", bram36 + bram18 / 2,
      100 * (bram36 + bram18 / 2) / 50
    printf "  DSP48E1       %6d of 90     (%.0f%%)\n", dsp, 100 * dsp / 90
  }' "$out/utilization_plain.txt"
echo "full reports: $out/utilization_plain.txt (plain), $out/utilization.txt (netlist run)"
echo "netlist: $out/arty_a7_top.v (Vivado, see fpga/build.tcl)"
