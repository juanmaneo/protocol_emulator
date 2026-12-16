#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Optional FS bulk backend gate. Generated-source completion is a separate gate.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
out=${USB_ULPI_BULK_OUT:-target/usb-ulpi-bulk}
case "$out" in target/*) ;; *) printf 'FAIL: artifacts must be under target\n' >&2; exit 1;; esac
mkdir -p "$out/tmp"
TMPDIR="$root/$out/tmp"
LC_ALL=C
export TMPDIR LC_ALL
ulimit -v 2097152
for tool in timeout iverilog vvp verilator yosys; do
    command -v "$tool" >/dev/null 2>&1 || { printf 'FAIL: missing %s\n' "$tool" >&2; exit 1; }
done
case "${1:-full}" in
    smoke) sizes=8; ratios=7 ;;
    full) sizes='8 16 32 64'; ratios='3 17' ;;
    *) printf 'usage: sh scripts/check_usb_ulpi_bulk.sh [smoke|full]\n' >&2; exit 1 ;;
esac
sources='systemverilog/rtl/usb_ulpi_fs_bulk_device.sv systemverilog/rtl/usb_ulpi_fs_bulk_engine.sv systemverilog/rtl/usb_ulpi_fs_frontend.sv systemverilog/rtl/usb_ulpi_cdc_mailbox.sv systemverilog/rtl/usb_ulpi_phy_config.sv'
bench=systemverilog/testbench/rtl/tb_usb_ulpi_fs_bulk_device.sv
run() {
    label=$1
    shift
    printf '== %s ==\n' "$label"
    if timeout 120 "$@" >"$out/$label.log" 2>&1; then :; else
        cat "$out/$label.log" >&2
        printf 'FAIL: %s\n' "$label" >&2
        exit 1
    fi
    if grep -Ein 'warning|sorry' "$out/$label.log"; then
        printf 'FAIL: diagnostic in %s\n' "$label" >&2
        exit 1
    else
        scan=$?
        [ "$scan" -eq 1 ] || exit "$scan"
    fi
}
run syntax sh -n scripts/check_usb_ulpi_bulk.sh
# Map the combinational partition without ABC's sequential-correlation flow.
cat >"$out/abc.script" <<'ABC'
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
for guard in size endpoint delay start token ack; do
    case "$guard" in
        size) parameter=MAX_PACKET_BYTES; value=4; message='packet size must be' ;;
        endpoint) parameter=ENDPOINT; value=0; message='endpoint must be' ;;
        delay) parameter=RESPONSE_DELAY_CYCLES; value=9; message='invalid 60 MHz' ;;
        start) parameter=RESPONSE_START_CYCLES; value=40; message='invalid 60 MHz' ;;
        token) parameter=TOKEN_WAIT_CYCLES; value=1; message='invalid 60 MHz' ;;
        ack) parameter=ACK_WAIT_CYCLES; value=1; message='invalid 60 MHz' ;;
    esac
    if iverilog -g2012 -Wall -s usb_ulpi_fs_bulk_engine \
        -P"usb_ulpi_fs_bulk_engine.$parameter=$value" -t null \
        systemverilog/rtl/usb_ulpi_fs_bulk_engine.sv >"$out/guard-$guard.log" 2>&1; then
        printf 'FAIL: invalid %s accepted\n' "$parameter" >&2; exit 1
    fi
    grep -Fq "$message" "$out/guard-$guard.log"
done
for size in $sizes; do
    for ratio in $ratios; do
        variant="bulk-$size-$ratio"
        # All expanded source names are fixed literals above.
        # shellcheck disable=SC2086
        run "$variant-compile" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
            -s tb_usb_ulpi_fs_bulk_device -P"tb_usb_ulpi_fs_bulk_device.MAX_PACKET_BYTES=$size" \
            -P"tb_usb_ulpi_fs_bulk_device.SYS_HALF=$ratio" -o "$out/$variant.vvp" $sources "$bench"
        run "$variant-rtl" timeout 20 vvp "$out/$variant.vvp"
        grep -Fxq PASS "$out/$variant-rtl.log"
        # shellcheck disable=SC2086
        run "$variant-lint" verilator --lint-only -Wall --timing --timescale 1ns/1ps \
            --top-module tb_usb_ulpi_fs_bulk_device -GMAX_PACKET_BYTES="$size" -GSYS_HALF="$ratio" \
            --Mdir "$out/lint-$variant" $sources "$bench"
        {
            printf 'read_verilog -sv'
            for source in $sources; do printf ' %s/%s' "$root" "$source"; done
            printf '\n'
            printf 'chparam -set MAX_PACKET_BYTES %s -set CONFIG_TIMEOUT_CYCLES 256 usb_ulpi_fs_bulk_device\n' "$size"
            printf 'hierarchy -check -top usb_ulpi_fs_bulk_device\nproc\n'
            printf 'select -assert-none t:$dlatch t:$adlatch\n'
            printf 'synth -flatten -noabc -top usb_ulpi_fs_bulk_device\n'
            printf 'abc -script %s/%s/abc.script\nopt_clean\n' "$root" "$out"
            printf 'select -assert-none t:$_DLATCH_* t:$mem* t:$_DFF_N* t:$_DFFE_N* t:$_SDFF_N* t:$_SDFFE_N* t:$_SDFFCE_N*\n'
            printf 'check -assert\nstat\nwrite_json %s/%s/%s.json\n' "$root" "$out" "$variant"
            printf 'write_verilog -noattr %s/%s/%s-netlist.v\n' "$root" "$out" "$variant"
        } >"$out/$variant.ys"
        run "$variant-synth" sh -c 'cd "$1" && yosys -Q -T -e ".*" -s "$2"' \
            sh "$out" "$variant.ys"
        run "$variant-netcompile" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
            -DULPI_NETLIST -s tb_usb_ulpi_fs_bulk_device \
            -P"tb_usb_ulpi_fs_bulk_device.MAX_PACKET_BYTES=$size" \
            -P"tb_usb_ulpi_fs_bulk_device.SYS_HALF=$ratio" \
            -o "$out/$variant-net.vvp" "$out/$variant-netlist.v" "$bench"
        run "$variant-net" timeout 20 vvp "$out/$variant-net.vvp"
        grep -Fxq PASS "$out/$variant-net.log"
        grep -E '^(TRACE|COUNTS)' "$out/$variant-rtl.log" >"$out/$variant-rtl.trace"
        grep -E '^(TRACE|COUNTS)' "$out/$variant-net.log" >"$out/$variant-net.trace"
        run "$variant-compare" cmp "$out/$variant-rtl.trace" "$out/$variant-net.trace"
    done
done
printf 'PASS: optional full-speed bulk backend RTL/netlist gate\n'
