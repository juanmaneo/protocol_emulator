#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Independent loader scoreboards plus a compiled run of the full board/OLED bench.
# Usage: VERILATOR=/path/to/verilator sh fpga/check_arty_a7_reload.sh [all|loader]
# Board mode supports Verilator >= 5.054 (the project's source-build pin);
# loader mode only needs Icarus and Yosys. VERILATOR defaults to the PATH tool.
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
out=target/fpga/arty_a7_reload
mode=${1:-all}
if [ "$#" -gt 1 ]; then
    echo "usage: sh fpga/check_arty_a7_reload.sh [all|loader]" >&2
    exit 2
fi
case "$mode" in
    all|loader) ;;
    *) echo "usage: sh fpga/check_arty_a7_reload.sh [all|loader]" >&2; exit 2 ;;
esac
mkdir -p "$out"

# Keep failures and warnings visible, including tools which exit zero after a warning.
run_checked() (
    log=$1
    shift
    if "$@" >"$log" 2>&1; then
        cat "$log"
    else
        cat "$log" >&2
        exit 1
    fi
    awk 'tolower($0) ~ /warning|sorry/ { bad = 1 } END { exit bad }' "$log"
)

verilator=${VERILATOR:-verilator}
if [ "$mode" = all ]; then
    if ! command -v "$verilator" >/dev/null 2>&1; then
        printf 'FAIL: board simulation requires Verilator >= 5.054; executable not found: %s\n' "$verilator" >&2
        exit 1
    fi
    run_checked "$out/verilator_version.log" "$verilator" --version
    # Older tools reject the existing FPGA power-up-state PROCASSINIT directives.
    if ! awk '
        $1 == "Verilator" && $2 ~ /^[0-9]+[.][0-9]+$/ {
            split($2, version, /[.]/)
            if (version[1] > 5 || (version[1] == 5 && version[2] >= 54)) supported = 1
        }
        END { exit !supported }
    ' "$out/verilator_version.log"; then
        printf 'FAIL: board simulation requires Verilator >= 5.054 for PROCASSINIT; set VERILATOR to a compatible executable (selected: %s).\n' "$verilator" >&2
        exit 1
    fi
fi

run_checked "$out/loader_compile.log" \
    iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s tb_arty_a7_brick_loader -o "$out/loader.vvp" \
    fpga/arty_a7_brick_loader.sv fpga/tb_arty_a7_brick_loader.sv
run_checked "$out/loader_synth.log" \
    yosys -q -e '.*' -p "read_verilog -sv fpga/arty_a7_brick_loader.sv; synth -top arty_a7_brick_loader; check -assert; write_verilog -noattr $out/loader_netlist.v"
run_checked "$out/loader_netlist_compile.log" \
    iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s tb_arty_a7_brick_loader -o "$out/loader_netlist.vvp" \
    "$out/loader_netlist.v" fpga/tb_arty_a7_brick_loader.sv
for implementation in loader loader_netlist; do
    for scenario in reload drop reset; do
        log="$out/${implementation}_${scenario}.log"
        run_checked "$log" vvp -n "$out/$implementation.vvp" "+CASE=$scenario"
        grep -qx PASS "$log"
    done
done
if [ "$mode" = loader ]; then
    exit 0
fi

# This is the same checked-in board bench as fpga-test, not a replacement CPU or peripheral model.
set -- \
    systemverilog/rtl/pe_pkg.sv \
    systemverilog/rtl/pe_alu_slice.sv \
    systemverilog/rtl/pe_nibble.sv \
    systemverilog/rtl/pe_instruction_memory_bank.sv \
    systemverilog/rtl/pe_instruction_memory.sv \
    systemverilog/rtl/protocol_emulator.sv \
    systemverilog/rtl/pe_cpu32.sv \
    systemverilog/rtl/br_efpga.sv \
    systemverilog/rtl/br_efpga_client.sv \
    systemverilog/rtl/br_cpu_sram_client.sv \
    systemverilog/rtl/br_sram_arbiter.sv \
    fpga/br_sram_macro.sv \
    systemverilog/rtl/etpu.sv \
    systemverilog/rtl/etpu_port.sv \
    systemverilog/rtl/etpu_single.sv \
    systemverilog/rtl/br_brick.sv \
    fpga/arty_a7_uart_rx.sv \
    fpga/arty_a7_brick_loader.sv \
    fpga/arty_a7_oled_init.sv \
    fpga/arty_a7_spi_monitor.sv \
    fpga/arty_a7_oled_spi_demo.sv \
    fpga/arty_a7_top.sv \
    fpga/tb_arty_a7_top.sv
run_checked "$out/board_compile.log" \
    "$verilator" --binary --timing --timescale 1ns/1ps -j 2 \
    --top-module tb_arty_a7_top --Mdir "$root/$out/obj" \
    -o arty_a7_top_sim "$@"
awk '{ sub(/#.*/, ""); if (NF) { print $1; words++ } }
     END { if (words > 64) exit 1; while (words++ < 64) print "E000" }' \
    fpga/spi_master_brick.hex >"$out/imem.hex"
run_checked "$out/board_run.log" "$out/obj/arty_a7_top_sim" "+IMEM=$root/$out/imem.hex"
grep -qx PASS "$out/board_run.log"
