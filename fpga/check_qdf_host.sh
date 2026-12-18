#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Run with Bash from repository root: its ulimit supports address-space/core limits.
# One build job, <=1 GiB per process, all artifacts in target.
set -eu
ulimit -v 1048576
ulimit -c 0
out=target/fpga/qdf-host
mkdir -p "$out" "$out/tmp"
TMPDIR="$PWD/$out/tmp"
export TMPDIR
run_checked() {
    log=$1
    shift
    if "$@" >"$log" 2>&1; then cat "$log"; else cat "$log" >&2; exit 1; fi
    if grep -Ein 'warning|sorry' "$log"; then exit 1; else test "$?" -eq 1; fi
}
# Use the installed vendor primitive model, not a substitute pin buffer. Its
# electrical parameters are intentionally unused by the behavioral simulation;
# Verilator does not implement vendor specify delays (no timing signoff claimed).
awk '/^module IOBUF[ (]/ {active=1} active {print} active && /^endmodule/ {exit}' \
    /usr/share/yosys/xilinx/cells_sim.v > "$out/IOBUF.v"
printf '%s\n' '`verilator_config' 'lint_off -rule UNUSEDPARAM -file "*/IOBUF.v"' 'lint_off -rule SPECIFYIGN -file "*/IOBUF.v"' > "$out/vendor.vlt"
run_checked "$out/lint.log" verilator --lint-only -Wall --top-module arty_a7_qdf_top \
    "$out/vendor.vlt" "$out/IOBUF.v" \
    fpga/arty_a7_qdf_top.sv fpga/arty_a7_qdf_bridge.sv fpga/arty_a7_qdf_uart_tx.sv fpga/arty_a7_uart_rx.sv
# The mapped network is combinational between retained FFs; use a combinational
# ABC script instead of default sequential scorr (which warns for this network).
printf 'strash\ndch\nif -K 6\n' > "$out/abc.script"
run_checked "$out/synth.log" yosys -Q -e '.*' -p \
    "read_verilog -sv fpga/arty_a7_qdf_top.sv fpga/arty_a7_qdf_bridge.sv fpga/arty_a7_qdf_uart_tx.sv fpga/arty_a7_uart_rx.sv; synth_xilinx -flatten -top arty_a7_qdf_top -run begin:map_luts; opt_expr -mux_undef -noclkinv; abc -lut 6 -script $out/abc.script; techmap -map +/xilinx/ff_map.v; xilinx_srl -fixed -minlen 3; techmap -map +/xilinx/lut_map.v -map +/xilinx/cells_map.v -D LUT_WIDTH=6; xilinx_dffopt; opt_lut_ins -tech xilinx; synth_xilinx -top arty_a7_qdf_top -run finalize:check; check -assert; stat; write_verilog -noattr $out/arty_a7_qdf_top.v"
awk '
    /^[[:space:]]*(#.*)?$/ { next }
    {
        if ($0 !~ /^[A-Za-z0-9_]+[.]sv$/) exit 1
        print "tiny_tapeout/src/" $0
        count++
    }
    END { if (count == 0) exit 1 }
' tiny_tapeout/behavioral_sources.f > "$out/tt-sources.f"
awk '{ sub(/#.*/, ""); if (NF) { print $1; words++ } } END { if(words>64) exit 1; while(words++<64) print "E000" }' \
    examples/qdf_stream.hex > "$out/imem.hex"
pdk=target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog
set --
while IFS= read -r source; do set -- "$@" "$source"; done < "$out/tt-sources.f"
sha256sum "$@" tiny_tapeout/behavioral_sources.f \
    fpga/arty_a7_qdf_top.sv fpga/arty_a7_qdf_bridge.sv \
    fpga/arty_a7_qdf_uart_tx.sv fpga/arty_a7_uart_rx.sv fpga/tb_arty_a7_qdf_bridge.sv \
    "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v" > "$out/sources.sha256"
run_checked "$out/compile.log" verilator --binary --timing --timescale 1ns/1ps -j 1 -CFLAGS -O0 \
    --top-module tb_arty_a7_qdf_bridge --Mdir "$out/obj" -o qdf_host_sim -DFUNCTIONAL \
    -f "$out/tt-sources.f" "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v" \
    fpga/arty_a7_qdf_bridge.sv fpga/arty_a7_qdf_uart_tx.sv fpga/arty_a7_uart_rx.sv fpga/tb_arty_a7_qdf_bridge.sv
run_checked "$out/sim.log" "$out/obj/qdf_host_sim" "+IMEM=$out/imem.hex"
grep -qx PASS "$out/sim.log"
sha256sum -c "$out/sources.sha256" > "$out/source-stability.log"
