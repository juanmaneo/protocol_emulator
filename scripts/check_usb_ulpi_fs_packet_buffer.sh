#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Standalone RTL gate with optional isolated generation; no shared top-level changes.
# Usage: sh scripts/check_usb_ulpi_fs_packet_buffer.sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
out=target/usb-ulpi-packet-buffer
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

{
    iverilog -V
    vvp -V
    verilator --version
    yosys -V
} >"$out/check_versions.log" 2>&1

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

check_invalid_size() {
    invalid_log="$out/invalid_size_diagnostic.log"
    if iverilog -g2012 -Wall -s usb_ulpi_fs_packet_buffer \
        -Pusb_ulpi_fs_packet_buffer.MAX_PACKET_BYTES=0 -t null \
        systemverilog/rtl/usb_ulpi_fs_frontend.sv \
        systemverilog/rtl/usb_ulpi_fs_packet_buffer.sv >"$invalid_log" 2>&1; then
        printf 'FAIL: a zero packet capacity was accepted\n' >&2
        return 1
    fi
    cat "$invalid_log"
    if ! grep -Fq 'usb_ulpi_fs_packet_buffer MAX_PACKET_BYTES must be at least 1' "$invalid_log"; then
        printf 'FAIL: invalid capacity did not report its parameter contract\n' >&2
        return 1
    fi
    printf 'PASS: zero packet capacity rejected with the expected diagnostic\n'
}

run_checked runner_syntax sh -n scripts/check_usb_ulpi_fs_packet_buffer.sh
run_checked invalid_size check_invalid_size
run_checked frontend sh scripts/check_usb_ulpi_fs_frontend.sh
run_checked verilator_rtl verilator --lint-only -Wall \
    --top-module usb_ulpi_fs_packet_buffer --Mdir "$out/verilator-rtl" \
    systemverilog/rtl/usb_ulpi_fs_frontend.sv \
    systemverilog/rtl/usb_ulpi_fs_packet_buffer.sv

# Use the same combinational-only ABC mapping as the underlying frontend gate.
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

run_synthesis() {
    (cd "$out" && yosys -Q -T -e '.*' -s "synthesize_$size.ys")
}

# One-byte, power-of-two, non-power-of-two and production-default capacities.
# Every configuration runs the same public-port tests on RTL and a flattened,
# mapped netlist containing the real frontend; neither test uses DUT internals.
for size in 1 2 3 5 128; do
    run_checked "iverilog_$size" iverilog -g2012 -Wall \
        -c systemverilog/tools/timescale.f -s tb_usb_ulpi_fs_packet_buffer \
        -Ptb_usb_ulpi_fs_packet_buffer.MAX_PACKET_BYTES="$size" \
        -o "$out/tb_$size.vvp" \
        systemverilog/rtl/usb_ulpi_fs_frontend.sv \
        systemverilog/rtl/usb_ulpi_fs_packet_buffer.sv \
        systemverilog/testbench/rtl/tb_usb_ulpi_fs_packet_buffer.sv
    run_checked "simulation_$size" vvp "$out/tb_$size.vvp"
    require_pass "$out/check_simulation_$size.log"
    run_checked "verilator_bench_$size" verilator --lint-only -Wall --timing \
        --timescale 1ns/1ps --top-module tb_usb_ulpi_fs_packet_buffer \
        -GMAX_PACKET_BYTES="$size" --Mdir "$out/verilator-bench-$size" \
        systemverilog/rtl/usb_ulpi_fs_frontend.sv \
        systemverilog/rtl/usb_ulpi_fs_packet_buffer.sv \
        systemverilog/testbench/rtl/tb_usb_ulpi_fs_packet_buffer.sv
    {
        printf 'read_verilog -sv ../../systemverilog/rtl/usb_ulpi_fs_frontend.sv ../../systemverilog/rtl/usb_ulpi_fs_packet_buffer.sv\n'
        printf 'chparam -set MAX_PACKET_BYTES %s usb_ulpi_fs_packet_buffer\n' "$size"
        cat <<'YOSYS'
hierarchy -check -top usb_ulpi_fs_packet_buffer
proc
select -assert-none t:$dlatch t:$adlatch
synth -flatten -noabc -top usb_ulpi_fs_packet_buffer
abc -script abc-combinational.script
opt_clean
select -assert-none t:$_DLATCH_* t:$mem* t:$_DFF_N* t:$_DFFE_N* t:$_SDFF_N* t:$_SDFFE_N* t:$_SDFFCE_N*
check -assert
stat
YOSYS
        printf 'write_json usb_ulpi_fs_packet_buffer_%s.json\n' "$size"
        printf 'write_verilog -noattr usb_ulpi_fs_packet_buffer_%s_netlist.v\n' "$size"
    } >"$out/synthesize_$size.ys"
    run_checked "synthesis_$size" run_synthesis
    run_checked "netlist_compile_$size" iverilog -g2012 -Wall -DULPI_BUFFER_NETLIST \
        -c systemverilog/tools/timescale.f -s tb_usb_ulpi_fs_packet_buffer \
        -Ptb_usb_ulpi_fs_packet_buffer.MAX_PACKET_BYTES="$size" \
        -o "$out/tb_netlist_$size.vvp" \
        "$out/usb_ulpi_fs_packet_buffer_${size}_netlist.v" \
        systemverilog/testbench/rtl/tb_usb_ulpi_fs_packet_buffer.sv
    run_checked "netlist_simulation_$size" vvp "$out/tb_netlist_$size.vvp"
    require_pass "$out/check_netlist_simulation_$size.log"
    grep '^MAX_PACKET_BYTES=' "$out/check_simulation_$size.log" >"$out/rtl_$size.summary"
    grep '^MAX_PACKET_BYTES=' "$out/check_netlist_simulation_$size.log" >"$out/netlist_$size.summary"
    run_checked "counts_$size" cmp "$out/rtl_$size.summary" "$out/netlist_$size.summary"
done

# Optional source-to-source regeneration stays in an isolated scratch project:
# never overwrite the shared checked-in Veryl tree in a concurrent workspace.
if command -v dune >/dev/null 2>&1 && command -v veryl >/dev/null 2>&1; then
    generated="$out/veryl"
    mkdir -p "$generated/src"
    cp veryl/Veryl.toml veryl/Veryl.lock "$generated/"
    build_transpiler() {
        (cd ocaml && dune build --build-dir "$root/$out/dune" ./transpiler)
    }
    run_checked generated_transpiler build_transpiler
    run_checked generated_veryl "$out/dune/default/transpiler/bin/main.exe" \
        veryl "$generated/src" \
        systemverilog/rtl/usb_ulpi_fs_frontend.sv \
        systemverilog/rtl/usb_ulpi_fs_packet_buffer.sv
    format_build_veryl() {
        (cd "$generated" && veryl fmt && veryl fmt && veryl fmt --check && veryl build)
    }
    run_checked generated_build format_build_veryl
    run_checked generated_verilator verilator --lint-only -Wall \
        --top-module usb_ulpi_fs_packet_buffer --Mdir "$out/verilator-generated" \
        "$generated/sv/usb_ulpi_fs_frontend.sv" \
        "$generated/sv/usb_ulpi_fs_packet_buffer.sv"
    for size in 1 2 3 5 128; do
        run_checked "generated_compile_$size" iverilog -g2012 -Wall \
            -c systemverilog/tools/timescale.f -s tb_usb_ulpi_fs_packet_buffer \
            -Ptb_usb_ulpi_fs_packet_buffer.MAX_PACKET_BYTES="$size" \
            -o "$out/tb_generated_$size.vvp" \
            "$generated/sv/usb_ulpi_fs_frontend.sv" \
            "$generated/sv/usb_ulpi_fs_packet_buffer.sv" \
            systemverilog/testbench/rtl/tb_usb_ulpi_fs_packet_buffer.sv
        run_checked "generated_simulation_$size" vvp "$out/tb_generated_$size.vvp"
        require_pass "$out/check_generated_simulation_$size.log"
        grep '^MAX_PACKET_BYTES=' "$out/check_generated_simulation_$size.log" >"$out/generated_$size.summary"
        run_checked "generated_counts_$size" cmp "$out/rtl_$size.summary" "$out/generated_$size.summary"
    done
else
    printf '\nSKIP: isolated Veryl regeneration requires both dune and veryl on PATH\n'
fi

printf '\nStandalone buffered FS/LS ULPI checks passed. Logs and netlists: %s/\n' "$out"
