#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Pin-only TT integration with the production ASIC wrapper and synchronous IHP SRAM.
# Usage: sh tiny_tapeout/test/run_usb_fs_capture.sh VECTORS RESULTS
# The dedicated usb_firmware_tt_capture Rust test prepares vectors and validates results.
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
if [ "$#" -ne 2 ]; then
    printf 'FAIL: expected VECTORS and RESULTS paths\n' >&2
    exit 1
fi
vectors=$1
results=$2
out=target/tt-usb-fs-capture
pdk=target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog
mkdir -p "$out"

for tool in iverilog vvp timeout awk; do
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

# Strip assembler listing comments, rejecting unexpected content rather than truncating IMEM.
# shellcheck disable=SC2016
run_checked firmware-image awk '
    { sub(/#.*/, "") }
    /^[[:space:]]*$/ { next }
    {
        if ($0 !~ /^[[:xdigit:]][[:xdigit:]][[:xdigit:]][[:xdigit:]][[:space:]]*$/) {
            print "FAIL: malformed instruction at line " NR > "/dev/stderr"
            failed = 1
            exit 1
        }
        print $1
        count++
    }
    END {
        if (!failed && count != 63) {
            print "FAIL: expected 63 capture instructions" > "/dev/stderr"
            exit 1
        }
    }
' examples/usb_fs_capture.hex

# Independently gate the production top before adding the testbench.
run_checked manifest-elaboration iverilog -g2012 -Wall \
    -c systemverilog/tools/timescale.f -s tt_um_protocol_emulator \
    -o "$out/manifest.vvp" -DFUNCTIONAL systemverilog/tools/timeunit.sv "$@" \
    "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"

bench=tb_tt_usb_fs_capture
run_checked "$bench-compile" iverilog -g2012 -Wall \
    -c systemverilog/tools/timescale.f -s "$bench" -o "$out/$bench.vvp" \
    -DFUNCTIONAL systemverilog/tools/timeunit.sv "$@" \
    "tiny_tapeout/test/$bench.sv" \
    "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
run_checked "$bench-sim" timeout 120s vvp -n "$out/$bench.vvp" \
    "+VECTORS=$vectors" "+RESULTS=$results" "+PROGRAM=$out/firmware-image.log"
if ! grep -Fxq PASS "$out/$bench-sim.log"; then
    printf 'FAIL: no standalone PASS line in %s/%s-sim.log\n' "$out" "$bench" >&2
    exit 1
fi
printf 'PASS: manifest-driven TT USB pin capture via serial SRAM host; logs in %s/\n' "$out"
