#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Full-brick public regression. Needs dune/Hardcaml, Icarus and vvp on PATH.
# Everything is built in fresh retained scratch; checked-in RTL is never generated.
set -eu
if [ "$#" -ne 0 ]; then
    if [ "$#" -eq 1 ] && [ "$1" = --help ]; then
        echo 'Usage: scripts/test_hardcaml_brick.sh'
        echo 'Runs Hardcaml tests, canonical RTL trace replay, four seeded full-brick traces,'
        echo 'and three real RTL mutations. Requires dune, Hardcaml, iverilog and vvp.'
        echo 'Logs, stimuli, traces and binaries are retained under target/hardcaml-brick.*.'
        exit 0
    fi
    echo 'Usage: scripts/test_hardcaml_brick.sh' >&2
    exit 2
fi
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
mkdir -p "$root/target"
work=$(mktemp -d "$root/target/hardcaml-brick.XXXXXX")
echo "Hardcaml brick artifacts: $work"
trap 'echo "Hardcaml brick artifacts retained: $work"' EXIT

run() {
    label=$1
    shift
    printf '+ %s:' "$label"
    printf ' %s' "$@"
    printf '\n'
    if "$@" >"$work/$label.log" 2>&1; then
        cat "$work/$label.log"
    else
        cat "$work/$label.log" >&2
        return 1
    fi
}

compile() {
    name=$1
    top=$2
    bench=$3
    replacement=$4
    set -- iverilog -g2012 -Wall -s "$top" -o "$work/$name.vvp" \
        "$root/systemverilog/tools/timeunit.sv" "$root/systemverilog/rtl/pe_pkg.sv"
    for source in "$root"/systemverilog/rtl/*.sv; do
        case "$source" in
        */pe_pkg.sv) continue ;;
        */br_brick.sv) source=$replacement ;;
        esac
        set -- "$@" "$source"
    done
    set -- "$@" "$bench" \
        "$root/systemverilog/testbench/macro/RM_IHPSG13_1P_64x16_c2_sim.sv"
    echo "+ compile $name (see $work/$name-compile.log)"
    if ! "$@" >"$work/$name-compile.log" 2>&1; then
        cat "$work/$name-compile.log" >&2
        return 1
    fi
    if [ -s "$work/$name-compile.log" ]; then
        echo "compile $name: compiler diagnostics are fatal" >&2
        cat "$work/$name-compile.log" >&2
        return 1
    fi
}

run unit-tests dune runtest --root "$root/ocaml" --build-dir "$work/dune" ./hardcaml
run build dune build --root "$root/ocaml" --build-dir "$work/dune" ./hardcaml/test/brick_trace.exe
replay=$work/dune/default/hardcaml/test/brick_trace.exe
rtl=$root/systemverilog/rtl/br_brick.sv
stress_bench=$root/ocaml/hardcaml/test/tb_hardcaml_brick_trace.sv
compile canonical tb_brick_equivalence \
    "$root/systemverilog/testbench/veryl/tb_brick_equivalence.sv" "$rtl"
run canonical-sim vvp -n "$work/canonical.vvp" "+TRACE=$work/canonical.trace"
grep -qx PASS "$work/canonical-sim.log"
run canonical-replay "$replay" replay "$work/canonical.trace"

compile seeded tb_hardcaml_brick_trace "$stress_bench" "$rtl"
for seed in 1 7 42 99; do
    run "stimulus-$seed" "$replay" stimulus "$seed" "$work/seed-$seed.inputs"
    run "seed-$seed-sim" vvp -n "$work/seeded.vvp" \
        "+STIMULUS=$work/seed-$seed.inputs" "+TRACE=$work/seed-$seed.trace"
    grep -qx PASS "$work/seed-$seed-sim.log"
    run "seed-$seed-replay" "$replay" stress "$work/seed-$seed.trace"
done

# Mutate only scratch copies of the RTL. Compile failures, incomplete traces and
# unknown outputs do not count as detections: require a concrete bit mismatch.
mutate() {
    mutation=$1
    before=$2
    after=$3
    if [ "$(grep -Fc "$before" "$rtl")" -ne 1 ]; then
        echo "mutation $mutation: source site is not unique" >&2
        return 1
    fi
    awk -v before="$before" -v after="$after" '
        { position = index($0, before)
          if (position) print substr($0, 1, position - 1) after substr($0, position + length(before))
          else print }
    ' "$rtl" >"$work/$mutation.sv"
    compile "$mutation" tb_hardcaml_brick_trace "$stress_bench" "$work/$mutation.sv"
    run "$mutation-sim" vvp -n "$work/$mutation.vvp" \
        "+STIMULUS=$work/seed-1.inputs" "+TRACE=$work/$mutation.trace"
    grep -qx PASS "$work/$mutation-sim.log"
    if [ "$(wc -l <"$work/$mutation.trace")" -ne "$(wc -l <"$work/seed-1.trace")" ]; then
        echo "mutation $mutation: incomplete trace" >&2
        return 1
    fi
    if "$replay" replay "$work/$mutation.trace" >"$work/$mutation-replay.log" 2>&1; then
        echo "mutation $mutation escaped detection" >&2
        return 1
    fi
    cat "$work/$mutation-replay.log"
    grep -Eq 'cycle [0-9]+ field [a-z_]+: RTL=[01]+ Hardcaml=[01]+' "$work/$mutation-replay.log"
    grep -qx END "$work/$mutation.trace"
    echo "PASS mutation $mutation: complete simulation, concrete public-output divergence"
}
mutate cpu-store 'req_wdata[0] = cpu_sram_req_wdata;' "req_wdata[0] = cpu_sram_req_wdata ^ 16'h0001;"
mutate serial-store 'req_wdata[2] = efpga_req_wdata;' "req_wdata[2] = efpga_req_wdata ^ 16'h0001;"
mutate etpu-count "ETPU_STREAM_COUNT = 6'd2" "ETPU_STREAM_COUNT = 6'd1"
echo 'PASS full-brick Hardcaml/RTL validation: canonical + 4 seeds; 3/3 RTL mutations detected'
