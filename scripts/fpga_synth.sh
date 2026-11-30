#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Lints and synthesises the Arty A7 top level (fpga/arty_a7_top.sv) with Yosys only, for the
# Artix-7. It writes a hierarchical Verilog netlist for Vivado and cell usage to target/fpga/, and it
# regenerates the program ROM first. Run it inside the dev container.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/fpga"
rtl="$root/rtl/pe_pkg.sv $root/rtl/pe_alu_slice.sv $root/rtl/pe_instruction_memory_bank.sv $root/rtl/pe_instruction_memory.sv $root/rtl/protocol_emulator.sv"
top="$root/fpga/arty_a7_top.sv"
init="$root/fpga/arty_a7_oled_init.sv"
monitor="$root/fpga/arty_a7_spi_monitor.sv"
demo="$root/fpga/arty_a7_oled_spi_demo.sv"
rom="$out/spi_master_rom.sv"
mkdir -p "$out"

(cd "$root" && cargo xtask fpga)
verilator --lint-only -Wall --top-module arty_a7_top $rtl "$init" "$monitor" "$demo" "$top" "$rom"
# Split partially used primitive buses so dead aliases can be removed before Vivado reads them.
# Vivado rejects unknown FF INIT values and Yosys's integer-valued keep metadata; these are no
# longer needed after synthesis, so make unspecified power-up state deterministic and omit metadata.
(cd "$out" && yosys -q -p "read_verilog -sv $rtl $init $monitor $demo $top $rom; synth_xilinx -family xc7 -nocarry -top arty_a7_top; splitnets -driver; clean -purge; setundef -zero -params; check -assert; write_verilog -noattr $out/arty_a7_top.v; tee -o $out/utilization.txt stat")
cat "$out/utilization.txt"
echo "netlist: $out/arty_a7_top.v (Vivado, see fpga/build.tcl)"
