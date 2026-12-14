#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Standalone gate only: no shared xtask, generator, container, or top-level build.
# Usage: sh scripts/check_usb_ulpi_fs_frontend.sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
out=target/usb-ulpi-front-end
mkdir -p "$out/tmp"
TMPDIR="$root/$out/tmp"
LC_ALL=C
export TMPDIR LC_ALL

for tool in iverilog vvp verilator yosys; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf 'FAIL: required native tool not found: %s\n' "$tool" >&2
        exit 1
    fi
done

# Preserve full version/build identities, including locally built suffixes.
{
    iverilog -V
    vvp -V
    verilator --version
    yosys -V
} >"$out/check_versions.log" 2>&1
cat "$out/check_versions.log"

run_checked() {
    label=$1
    shift
    log="$out/check_$label.log"
    printf '\n== %s ==\n' "$label"
    if "$@" >"$log" 2>&1; then
        cat "$log"
    else
        cat "$log" >&2
        printf 'FAIL: %s exited unsuccessfully\n' "$label" >&2
        exit 1
    fi
    if grep -Ein 'warning|sorry' "$log"; then
        printf 'FAIL: %s emitted a warning/unsupported-feature diagnostic\n' "$label" >&2
        exit 1
    else
        scan_status=$?
        if [ "$scan_status" -ne 1 ]; then
            printf 'FAIL: cannot scan %s\n' "$log" >&2
            exit 1
        fi
    fi
}

require_pass() {
    if ! grep -Fxq PASS "$1"; then
        printf 'FAIL: no standalone PASS line in %s\n' "$1" >&2
        exit 1
    fi
}

run_checked runner_syntax sh -n scripts/check_usb_ulpi_fs_frontend.sh
run_checked iverilog iverilog -g2012 -Wall \
    -c systemverilog/tools/timescale.f -s tb_usb_ulpi_fs_frontend \
    -o "$out/tb_usb_ulpi_fs_frontend.vvp" \
    systemverilog/rtl/usb_ulpi_fs_frontend.sv \
    systemverilog/testbench/rtl/tb_usb_ulpi_fs_frontend.sv
run_checked simulation vvp "$out/tb_usb_ulpi_fs_frontend.vvp"
require_pass "$out/check_simulation.log"

run_checked verilator_rtl verilator --lint-only -Wall \
    --top-module usb_ulpi_fs_frontend --Mdir "$out/verilator-rtl" \
    systemverilog/rtl/usb_ulpi_fs_frontend.sv
run_checked verilator_bench verilator --lint-only -Wall --timing \
    --timescale 1ns/1ps --top-module tb_usb_ulpi_fs_frontend \
    --Mdir "$out/verilator-bench" \
    systemverilog/rtl/usb_ulpi_fs_frontend.sv \
    systemverilog/testbench/rtl/tb_usb_ulpi_fs_frontend.sv

# ABC sees only combinational logic here. Do not run the default sequential
# correlation/retiming passes on that partition; keep its combinational mapping.
cat >"$out/abc-combinational.script" <<'ABC'
strash
&get -n
&fraig -x
&put
dc2
strash
&get -n
&dch -f
&nf
&put
ABC
cat >"$out/synthesize.ys" <<'YOSYS'
read_verilog -sv ../../systemverilog/rtl/usb_ulpi_fs_frontend.sv
hierarchy -check -top usb_ulpi_fs_frontend
proc
select -assert-none t:$dlatch t:$adlatch
synth -noabc -top usb_ulpi_fs_frontend
abc -script abc-combinational.script
opt_clean
select -assert-none t:$_DLATCH_* t:$mem* t:$_DFF_N* t:$_DFFE_N* t:$_SDFF_N* t:$_SDFFE_N* t:$_SDFFCE_N*
check -assert
stat
write_json usb_ulpi_fs_frontend.json
write_verilog -noattr usb_ulpi_fs_frontend_netlist.v
YOSYS
run_synthesis() {
    # ABC can create abc.history in its current directory, not only in TMPDIR.
    (cd "$out" && yosys -Q -T -e '.*' -s synthesize.ys)
}
run_checked synthesis run_synthesis

# The same public-port timing/error scoreboard must also pass after synthesis.
run_checked netlist_compile iverilog -g2012 -Wall \
    -c systemverilog/tools/timescale.f -s tb_usb_ulpi_fs_frontend \
    -o "$out/tb_usb_ulpi_fs_frontend_netlist.vvp" \
    "$out/usb_ulpi_fs_frontend_netlist.v" \
    systemverilog/testbench/rtl/tb_usb_ulpi_fs_frontend.sv
run_checked netlist_simulation vvp "$out/tb_usb_ulpi_fs_frontend_netlist.vvp"
require_pass "$out/check_netlist_simulation.log"
printf '\nStandalone ULPI checks passed. Logs and netlist: %s/\n' "$out"
