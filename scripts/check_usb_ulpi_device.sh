#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Optional FS enumerating peripheral gate. Generated-source completion is a separate gate.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
out=${USB_ULPI_DEVICE_OUT:-target/usb-ulpi-device}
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
    smoke) sizes=8; ratios=7; reset_thresholds=60000 ;;
    reset) sizes=8; ratios=7; reset_thresholds='300 60000 300000' ;;
    full) sizes='8 16 32 64'; ratios='3 17'; reset_thresholds=60000 ;;
    *) printf 'usage: sh scripts/check_usb_ulpi_device.sh [smoke|reset|full]\n' >&2; exit 1 ;;
esac
sources='systemverilog/rtl/usb_ulpi_fs_device.sv systemverilog/rtl/usb_ulpi_fs_device_engine.sv systemverilog/rtl/usb_ulpi_fs_frontend.sv systemverilog/rtl/usb_ulpi_fs_session_mailbox.sv systemverilog/rtl/usb_ulpi_fs_device_phy.sv'
bench=systemverilog/testbench/rtl/tb_usb_ulpi_fs_device.sv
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
run syntax sh -n scripts/check_usb_ulpi_device.sh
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
for guard in size endpoint delay start token ack identity; do
    case "$guard" in
        identity) parameter=VENDOR_ID; value=65536; message='invalid descriptor parameter' ;;
        size) parameter=MAX_PACKET_BYTES; value=4; message='packet size must be' ;;
        endpoint) parameter=ENDPOINT; value=0; message='endpoint must be' ;;
        delay) parameter=RESPONSE_DELAY_CYCLES; value=9; message='invalid 60 MHz' ;;
        start) parameter=RESPONSE_START_CYCLES; value=40; message='invalid 60 MHz' ;;
        token) parameter=TOKEN_WAIT_CYCLES; value=1; message='invalid 60 MHz' ;;
        ack) parameter=ACK_WAIT_CYCLES; value=1; message='invalid 60 MHz' ;;
    esac
    if iverilog -g2012 -Wall -s usb_ulpi_fs_device_engine \
        -P"usb_ulpi_fs_device_engine.$parameter=$value" -t null \
        systemverilog/rtl/usb_ulpi_fs_device_engine.sv >"$out/guard-$guard.log" 2>&1; then
        printf 'FAIL: invalid %s accepted\n' "$parameter" >&2; exit 1
    fi
    grep -Fq "$message" "$out/guard-$guard.log"
done
for module in usb_ulpi_fs_device_phy usb_ulpi_fs_device; do
    for value in -1 0 150 299 300001 600000 600060; do
        # Check both the leaf guard and public top-level parameter forwarding.
        # shellcheck disable=SC2086
        if iverilog -g2012 -Wall -s "$module" \
            -P"$module.RESET_SE0_CYCLES=$value" -t null $sources \
            >"$out/guard-reset-$module-$value.log" 2>&1; then
            printf 'FAIL: %s accepted reset threshold %s\n' "$module" "$value" >&2; exit 1
        fi
        grep -Fq 'reset threshold must be 300..300000 clocks' "$out/guard-reset-$module-$value.log"
    done
done
run phy-compile iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s tb_usb_ulpi_fs_device_phy -o "$out/phy.vvp" \
    systemverilog/rtl/usb_ulpi_fs_device_phy.sv systemverilog/testbench/rtl/tb_usb_ulpi_fs_device_phy.sv
run phy-rtl vvp "$out/phy.vvp"
grep -Fxq PASS "$out/phy-rtl.log"
run phy-lint verilator --lint-only -Wall --timing --timescale 1ns/1ps \
    --top-module tb_usb_ulpi_fs_device_phy --Mdir "$out/lint-phy" \
    systemverilog/rtl/usb_ulpi_fs_device_phy.sv systemverilog/testbench/rtl/tb_usb_ulpi_fs_device_phy.sv
{
    printf 'read_verilog -sv %s/systemverilog/rtl/usb_ulpi_fs_device_phy.sv\n' "$root"
    printf 'chparam -set CONFIG_TIMEOUT_CYCLES 64 usb_ulpi_fs_device_phy\n'
    printf 'hierarchy -check -top usb_ulpi_fs_device_phy\nproc\n'
    printf 'select -assert-none t:$dlatch t:$adlatch\n'
    printf 'synth -flatten -noabc -top usb_ulpi_fs_device_phy\n'
    printf 'abc -script %s/%s/abc.script\nopt_clean\ncheck -assert\n' "$root" "$out"
    printf 'write_verilog -noattr %s/%s/phy-netlist.v\n' "$root" "$out"
} >"$out/phy.ys"
run phy-synth sh -c 'cd "$1" && yosys -Q -T -e ".*" -s phy.ys' sh "$out"
run phy-netcompile iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -DULPI_NETLIST -s tb_usb_ulpi_fs_device_phy -o "$out/phy-net.vvp" \
    "$out/phy-netlist.v" systemverilog/testbench/rtl/tb_usb_ulpi_fs_device_phy.sv
run phy-net vvp "$out/phy-net.vvp"
grep -Fxq PASS "$out/phy-net.log"
grep '^TRACE' "$out/phy-rtl.log" >"$out/phy-rtl.trace"
grep '^TRACE' "$out/phy-net.log" >"$out/phy-net.trace"
run phy-compare cmp "$out/phy-rtl.trace" "$out/phy-net.trace"
for reset_threshold in $reset_thresholds; do
for size in $sizes; do
    for ratio in $ratios; do
        variant="device-$size-$ratio-$reset_threshold"
        # All expanded source names are fixed literals above.
        # shellcheck disable=SC2086
        run "$variant-compile" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
            -s tb_usb_ulpi_fs_device -P"tb_usb_ulpi_fs_device.MAX_PACKET_BYTES=$size" \
            -P"tb_usb_ulpi_fs_device.SYS_HALF=$ratio" \
            -P"tb_usb_ulpi_fs_device.RESET_SE0_CYCLES=$reset_threshold" -o "$out/$variant.vvp" $sources "$bench"
        run "$variant-rtl" timeout 60 vvp "$out/$variant.vvp"
        grep -Fxq PASS "$out/$variant-rtl.log"
        # shellcheck disable=SC2086
        run "$variant-lint" verilator --lint-only -Wall --timing --timescale 1ns/1ps \
            --top-module tb_usb_ulpi_fs_device -GMAX_PACKET_BYTES="$size" -GSYS_HALF="$ratio" \
            -GRESET_SE0_CYCLES="$reset_threshold" --Mdir "$out/lint-$variant" $sources "$bench"
        {
            printf 'read_verilog -sv'
            for source in $sources; do printf ' %s/%s' "$root" "$source"; done
            printf '\n'
            printf 'chparam -set MAX_PACKET_BYTES %s -set CONFIG_TIMEOUT_CYCLES 256 -set VENDOR_ID 51966 -set PRODUCT_ID 1 -set RESET_SE0_CYCLES %s usb_ulpi_fs_device\n' "$size" "$reset_threshold"
            printf 'hierarchy -check -top usb_ulpi_fs_device\nproc\n'
            printf 'select -assert-none t:$dlatch t:$adlatch\n'
            printf 'synth -flatten -noabc -top usb_ulpi_fs_device\n'
            printf 'abc -script %s/%s/abc.script\nopt_clean\nsplitnets\nclean -purge\n' "$root" "$out"
            printf 'select -assert-none t:$_DLATCH_* t:$mem* t:$_DFF_N* t:$_DFFE_N* t:$_SDFF_N* t:$_SDFFE_N* t:$_SDFFCE_N*\n'
            printf 'check -assert\nstat\nwrite_json %s/%s/%s.json\n' "$root" "$out" "$variant"
            printf 'write_verilog -noattr %s/%s/%s-netlist.v\n' "$root" "$out" "$variant"
        } >"$out/$variant.ys"
        run "$variant-synth" sh -c 'cd "$1" && yosys -Q -T -e ".*" -s "$2"' \
            sh "$out" "$variant.ys"
        run "$variant-netcompile" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
            -DULPI_NETLIST -s tb_usb_ulpi_fs_device \
            -P"tb_usb_ulpi_fs_device.MAX_PACKET_BYTES=$size" \
            -P"tb_usb_ulpi_fs_device.SYS_HALF=$ratio" \
            -P"tb_usb_ulpi_fs_device.RESET_SE0_CYCLES=$reset_threshold" \
            -o "$out/$variant-net.vvp" "$out/$variant-netlist.v" "$bench"
        # Compiled simulation keeps both full host reset intervals within
        # the same per-run deadline; no reset count or assertion is bypassed.
        mkdir -p "$out/net-$variant"
        cp "$out/$variant-netlist.v" "$out/net-$variant/usb_ulpi_fs_device.v"
        run "$variant-netbuild" verilator --binary -j 1 --timing -Wall --timescale 1ns/1ps \
            -DULPI_NETLIST --top-module tb_usb_ulpi_fs_device \
            -GMAX_PACKET_BYTES="$size" -GSYS_HALF="$ratio" -GRESET_SE0_CYCLES="$reset_threshold" \
            --Mdir "$root/$out/obj-$variant" -o "$root/$out/$variant-net" \
            "$out/net-$variant/usb_ulpi_fs_device.v" "$bench"
        run "$variant-net" timeout 60 "$out/$variant-net"
        grep -Fxq PASS "$out/$variant-net.log"
        # Independent clocks can print in either order at coincident edges.
        # Compare every recorded domain/cycle/value, not simulator print order.
        grep -E '^(TRACE|COUNTS|RESET_)' "$out/$variant-rtl.log" >"$out/$variant-rtl.raw"
        grep -E '^(TRACE|COUNTS|RESET_)' "$out/$variant-net.log" >"$out/$variant-net.raw"
        sort -k1,1 -k2,2 -k3,3n "$out/$variant-rtl.raw" >"$out/$variant-rtl.trace"
        sort -k1,1 -k2,2 -k3,3n "$out/$variant-net.raw" >"$out/$variant-net.trace"
        run "$variant-compare" cmp "$out/$variant-rtl.trace" "$out/$variant-net.trace"
    done
done
done
printf 'PASS: optional full-speed enumerating peripheral RTL/netlist gate\n'
