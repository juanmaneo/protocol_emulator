#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Lints and synthesises the Arty A7 top level (fpga/arty_a7_top.sv) with Yosys only, for the
# Artix-7. It writes a hierarchical Verilog netlist for Vivado and cell usage to target/fpga/, and it
# regenerates the program ROM first. Run it inside the dev container.
#
# Every tool warning is an error: Verilator (-Wall) and Yosys (-e '.*') exit nonzero on one.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/fpga"
mkdir -p "$out"
set -- "$root/rtl/pe_pkg.sv" "$root/rtl/pe_alu_slice.sv" "$root/rtl/pe_instruction_memory_bank.sv" \
  "$root/rtl/pe_instruction_memory.sv" "$root/rtl/protocol_emulator.sv" \
  "$root/fpga/arty_a7_oled_init.sv" "$root/fpga/arty_a7_spi_monitor.sv" \
  "$root/fpga/arty_a7_oled_spi_demo.sv" "$root/fpga/arty_a7_top.sv" "$out/spi_master_rom.sv"

(cd "$root" && cargo xtask fpga)
verilator --lint-only -Wall --top-module arty_a7_top "$@"
# Split partially used primitive buses so dead aliases can be removed before Vivado reads them.
# Vivado rejects unknown FF INIT values and Yosys's integer-valued keep metadata; these are no
# longer needed after synthesis, so make unspecified power-up state deterministic and omit metadata.
# Yosys reads the .sv files given as arguments with read_verilog -sv before running the script.
(cd "$out" && yosys -q -e '.*' -p "synth_xilinx -family xc7 -nocarry -top arty_a7_top; splitnets -driver; clean -purge; setundef -zero -params; check -assert; write_verilog -noattr $out/arty_a7_top.v; tee -o $out/utilization.txt stat" "$@")
cat "$out/utilization.txt"
echo "netlist: $out/arty_a7_top.v (Vivado, see fpga/build.tcl)"
