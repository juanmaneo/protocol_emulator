#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Pin-only TT integration with the production ASIC wrapper and synchronous IHP SRAM.
# Usage: sh tiny_tapeout/test/run_qdf.sh
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
out=target/tt-qdf
pdk=target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog
mkdir -p "$out"

for tool in iverilog vvp verilator yosys timeout awk; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf 'FAIL: required tool not found: %s\n' "$tool" >&2
        exit 1
    fi
done
for model in RM_IHPSG13_1P_64x16_c2.v RM_IHPSG13_1P_core_behavioral.v; do
    if [ ! -r "$pdk/$model" ]; then
        printf 'FAIL: missing %s/%s; install the project PDK with cargo xtask tt-precheck pdk\n' "$pdk" "$model" >&2
        exit 1
    fi
done

run_checked() {
    label=$1
    shift
    log="$out/$label.log"
    printf '== %s ==\n' "$label"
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

# Read the manifest's one-quoted-filename-per-line source_files block, not a parallel list.
# Reject unsupported entries instead of silently skipping them if the manifest layout changes.
# The wrapper hides awk from ShellCheck; these field expressions must not expand in the shell.
# shellcheck disable=SC2016
run_checked manifest-sources awk '
    /^  source_files:[[:space:]]*$/ { active = 1; sections++; next }
    active && /^[^ ]/ { active = 0 }
    active && /^[[:space:]]*(#.*)?$/ { next }
    active {
        if ($0 !~ /^    - "[A-Za-z0-9_]+[.]sv"[[:space:]]*(#.*)?$/) {
            print "FAIL: unsupported source_files entry at line " NR > "/dev/stderr"
            failed = 1
            exit 1
        }
        filename = $0
        sub(/^    - "/, "", filename)
        sub(/".*$/, "", filename)
        print "tiny_tapeout/src/" filename
        count++
    }
    END {
        if (!failed && (sections != 1 || count == 0)) {
            print "FAIL: expected one nonempty source_files block" > "/dev/stderr"
            exit 1
        }
    }
' tiny_tapeout/info.yaml
# Icarus reads command-file sources before positional files. Keep timeunit.sv first by
# passing the extracted filenames as ordinary arguments, preserving manifest order.
set --
while IFS= read -r source; do
    set -- "$@" "$source"
done < "$out/manifest-sources.log"

# Independently gate the production top before adding either testbench.
run_checked manifest-elaboration iverilog -g2012 -Wall \
    -c systemverilog/tools/timescale.f -s tt_um_protocol_emulator \
    -o "$out/manifest.vvp" -DFUNCTIONAL systemverilog/tools/timeunit.sv "$@" \
    "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"

stub=systemverilog/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv
run_checked manifest-lint verilator --lint-only -Wall --top-module tt_um_protocol_emulator \
    "$@" "$stub"
run_checked manifest-synth yosys -q -e '.*' -p \
    'hierarchy -check -top tt_um_protocol_emulator; synth -top tt_um_protocol_emulator; check -assert' \
    "$@" "$stub"

# Keep default narrow Bricks legal, exercise the exact host minimum and wider lanes,
# and require the intentional parameter diagnostic (not an accidental range failure).
for dimensions in 1_1_0 3_1_0 4_1_0 4_2_1 4_3_1 8_2_1 3_2_1 4_1_1 1_1_1; do
    n_ext=${dimensions%%_*}
    remaining=${dimensions#*_}
    n_out=${remaining%%_*}
    host=${remaining#*_}
    case_name="brick-$dimensions"
    run_checked "$case_name-lint" verilator --lint-only -Wall --top-module br_brick \
        "-GN_EXT=$n_ext" "-GN_OUT=$n_out" "-GSRAM_HOST=$host" "$@" "$stub"
    run_checked "$case_name-compile" iverilog -g2012 -Wall \
        -c systemverilog/tools/timescale.f -s tb_br_sram_host_params \
        "-Ptb_br_sram_host_params.N_EXT=$n_ext" "-Ptb_br_sram_host_params.N_OUT=$n_out" \
        "-Ptb_br_sram_host_params.SRAM_HOST=$host" -o "$out/$case_name.vvp" \
        -DFUNCTIONAL systemverilog/tools/timeunit.sv "$@" \
        tiny_tapeout/test/tb_br_sram_host_params.sv \
        "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
    if [ "$host" -eq 1 ] && { [ "$n_ext" -lt 4 ] || [ "$n_out" -lt 2 ]; }; then
        reject_log="$out/$case_name-rejected.log"
        if timeout 10s vvp -n "$out/$case_name.vvp" >"$reject_log" 2>&1; then
            cat "$reject_log" >&2
            printf 'FAIL: invalid host widths were accepted: %s\n' "$dimensions" >&2
            exit 1
        else
            reject_status=$?
        fi
        cat "$reject_log"
        if [ "$reject_status" -ne 1 ] || \
            ! grep -Fq 'SRAM_HOST requires N_EXT >= 4 and N_OUT >= 2' "$reject_log"; then
            printf 'FAIL: invalid host widths did not fail with their contract diagnostic\n' >&2
            exit 1
        fi
    else
        run_checked "$case_name-synth" yosys -q -e '.*' -p \
            "chparam -set N_EXT $n_ext -set N_OUT $n_out -set SRAM_HOST $host br_brick; hierarchy -check -top br_brick; synth -top br_brick; check -assert" \
            "$@" "$stub"
        run_checked "$case_name-sim" timeout 10s vvp -n "$out/$case_name.vvp"
        if ! grep -Fxq PASS "$out/$case_name-sim.log"; then
            printf 'FAIL: no standalone PASS line in %s/%s-sim.log\n' "$out" "$case_name" >&2
            exit 1
        fi
    fi
done

for bench in tb_tt_qdf tb_tt_um_protocol_emulator; do
    run_checked "$bench-compile" iverilog -g2012 -Wall \
        -c systemverilog/tools/timescale.f -s "$bench" -o "$out/$bench.vvp" \
        -DFUNCTIONAL systemverilog/tools/timeunit.sv "$@" \
        "tiny_tapeout/test/$bench.sv" \
        "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
    run_checked "$bench-sim" timeout 120s vvp -n "$out/$bench.vvp" +SELFTEST
    if ! grep -Fxq PASS "$out/$bench-sim.log"; then
        printf 'FAIL: no standalone PASS line in %s/%s-sim.log\n' "$out" "$bench" >&2
        exit 1
    fi
done
printf 'PASS: manifest-driven TT elaboration/lint/synthesis, Brick width contracts, SRAM preload/live-refill and legacy loader; logs in %s/\n' "$out"
