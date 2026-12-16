#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Run from the repository root. Rust's usb_firmware_peripheral_tx integration test
# creates program.hex/vectors.txt first. No replacement CPU, memory model or top.
set -eu
out=target/usb-cpu-tx
pdk=target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog
mkdir -p "$out/tmp"
TMPDIR="$PWD/$out/tmp"
export TMPDIR
checked() {
    label=$1
    shift
    if "$@" >"$out/$label.log" 2>&1; then
        :
    else
        cat "$out/$label.log" >&2
        exit 1
    fi
    if grep -Ein 'warning|sorry' "$out/$label.log"; then
        printf 'FAIL: diagnostics from %s\n' "$label" >&2
        exit 1
    else
        status=$?
        if [ "$status" -ne 1 ]; then exit "$status"; fi
    fi
}
checked lint verilator --lint-only --Wall --top-module usb_cpu_tx systemverilog/rtl/usb_cpu_tx.sv
# Map the combinational ABC partition without sequential-correlation commands.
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
checked synth yosys -Q -T -p "read_verilog -sv systemverilog/rtl/usb_cpu_tx.sv; hierarchy -check -top usb_cpu_tx; synth -noabc -top usb_cpu_tx; abc -script $PWD/$out/abc.script; opt_clean; select -assert-none t:\$_DLATCH_*; check -assert; stat; write_verilog -noattr $out/usb_cpu_tx_netlist.v"
checked standalone-compile iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s tb_usb_cpu_tx -o "$out/standalone.vvp" systemverilog/tools/timeunit.sv \
    systemverilog/rtl/usb_cpu_tx.sv systemverilog/testbench/rtl/tb_usb_cpu_tx.sv
checked standalone-sim vvp -n "$out/standalone.vvp"
grep -Fx PASS "$out/standalone-sim.log"
checked mapped-compile iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s tb_usb_cpu_tx -o "$out/mapped.vvp" systemverilog/tools/timeunit.sv \
    "$out/usb_cpu_tx_netlist.v" systemverilog/testbench/rtl/tb_usb_cpu_tx.sv
checked mapped-sim vvp -n "$out/mapped.vvp"
cmp "$out/standalone-sim.log" "$out/mapped-sim.log"
# One-quoted-filename-per-line production manifest; reject unrecognized entries.
manifest_sources() {
    awk '
    /^  source_files:[[:space:]]*$/ { active = 1; sections++; next }
    active && /^[^ ]/ { active = 0 }
    active && /^[[:space:]]*(#.*)?$/ { next }
    active {
        if ($0 !~ /^    - "[A-Za-z0-9_]+[.]sv"[[:space:]]*(#.*)?$/) {
            print "FAIL: unsupported source_files entry" > "/dev/stderr"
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
        if (!failed && (sections != 1 || count == 0)) exit 1
    }
' tiny_tapeout/info.yaml
}
checked manifest manifest_sources
set --
while IFS= read -r source; do set -- "$@" "$source"; done < "$out/manifest.log"
sha256sum "$@" tiny_tapeout/info.yaml systemverilog/rtl/usb_cpu_tx.sv \
    systemverilog/testbench/rtl/tb_usb_cpu_tx_tt.sv \
    "$out/program.hex" "$out/vectors.txt" \
    "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v" \
    >"$out/production-sources.sha256"
checked production-compile iverilog -g2012 -Wall -DFUNCTIONAL \
    -c systemverilog/tools/timescale.f -s tb_usb_cpu_tx_tt -o "$out/production.vvp" \
    systemverilog/tools/timeunit.sv "$@" systemverilog/rtl/usb_cpu_tx.sv \
    systemverilog/testbench/rtl/tb_usb_cpu_tx_tt.sv \
    "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
checked production-sim vvp -n "$out/production.vvp" \
    "+PROGRAM=$out/program.hex" "+VECTORS=$out/vectors.txt"
cat "$out/production-sim.log"
checked source-stability sha256sum --check "$out/production-sources.sha256"
grep -Fxq PASS "$out/production-sim.log"
printf 'PASS: serializer RTL/mapped traces match; production TT/PDK pin-only streaming verified\n'
