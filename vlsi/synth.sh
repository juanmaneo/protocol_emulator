#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Maps the core onto the Alliance sxlib standard cells with Yosys. ABC gets the combinational
# cells as a genlib file written from sxlib.lib, because ABC cannot read that Liberty file
# (see sxlib_genlib.py). Flip-flops are mapped from the Liberty file by dfflibmap, after
# dfflegalize has turned enable and reset flops into plain flops, the only kind sxlib has
# that dfflibmap can map. read_liberty -lib gives Yosys the port directions of the cells, so
# check -assert can see that every flop output is driven. The netlist is the input of the
# place and route step, and netlist_to_vst.py turns it into the Alliance VST that Coriolis reads.
# The outputs go to target/vlsi/, and the cell usage to target/vlsi/utilization.txt. Run it
# inside the dev container, where ALLIANCE_TOP is already set.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/vlsi"
lib="$ALLIANCE_TOP/cells/sxlib/sxlib.lib"
genlib="$out/sxlib.genlib"
rtl="$root/rtl/pe_pkg.sv $root/rtl/pe_alu_slice.sv $root/rtl/pe_instruction_memory_bank.sv $root/rtl/pe_instruction_memory.sv $root/rtl/protocol_emulator.sv"
mkdir -p "$out"

python3 "$root/vlsi/sxlib_genlib.py" "$lib" "$genlib"
yosys -q -p "read_verilog -sv $rtl; synth -flatten -top protocol_emulator; dfflegalize -cell \$_DFF_P_ x; read_liberty -lib $lib; dfflibmap -liberty $lib; abc -genlib $genlib; opt_clean; check -assert; write_verilog -noattr $out/protocol_emulator.v; tee -o $out/utilization.txt stat"
python3 "$root/vlsi/netlist_to_vst.py" "$out/protocol_emulator.v" "$ALLIANCE_TOP/cells/sxlib" "$out/protocol_emulator.vst"
cat "$out/utilization.txt"
echo "netlist: $out/protocol_emulator.v"
echo "vst: $out/protocol_emulator.vst"
