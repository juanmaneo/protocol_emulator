#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Sequential standalone gate; all artifacts in target, no top-level build.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
out=target/usb-ulpi-integration
mkdir -p "$out/tmp"
TMPDIR="$root/$out/tmp"
LC_ALL=C
export TMPDIR LC_ALL
# One process at a time, <=2 GiB address space; each tool has its own deadline.
ulimit -v 2097152
for tool in timeout iverilog vvp verilator yosys dune veryl; do
    command -v "$tool" >/dev/null 2>&1 || { printf 'FAIL: missing %s\n' "$tool" >&2; exit 1; }
done
{
    iverilog -V
    verilator --version
    yosys -V
} >"$out/versions.log" 2>&1
run() {
    label=$1
    shift
    log="$out/check_$label.log"
    printf '== %s ==\n' "$label"
    if timeout 120 "$@" >"$log" 2>&1; then :; else
        cat "$log" >&2
        printf 'FAIL: %s (including per-tool deadline)\n' "$label" >&2
        exit 1
    fi
    if grep -Ein 'warning|sorry' "$log"; then
        printf 'FAIL: diagnostic in %s\n' "$label" >&2
        exit 1
    else
        scan=$?
        [ "$scan" -eq 1 ] || exit "$scan"
    fi
}
simulate() {
    run "$1" timeout 20 vvp "$2"
    grep -Fxq PASS "$out/check_$1.log" || { cat "$out/check_$1.log"; exit 1; }
    grep -E '^(TRACE|COUNTS|MAX_PACKET_BYTES=)' "$out/check_$1.log" >"$out/$1.trace"
}
run syntax sh -n scripts/check_usb_ulpi_integration.sh
# Keep the original frontend public-port regression, including mapped simulation.
run frontend sh scripts/check_usb_ulpi_fs_frontend.sh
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

check_invalid() {
    invalid_unit=$1
    invalid_parameter=$2
    invalid_value=$3
    expected=$4
    if iverilog -g2012 -Wall -s "$invalid_unit" -P"$invalid_unit.$invalid_parameter=$invalid_value" \
        -t null systemverilog/rtl/usb_ulpi*.sv >"$out/invalid_$invalid_parameter.log" 2>&1; then
        printf 'FAIL: invalid %s accepted\n' "$invalid_parameter" >&2
        exit 1
    fi
    grep -Fq "$expected" "$out/invalid_$invalid_parameter.log"
}
check_invalid usb_ulpi_cdc_mailbox WIDTH 0 'WIDTH must be at least 1'
check_invalid usb_ulpi_phy_config TIMEOUT_CYCLES 15 'TIMEOUT_CYCLES must be at least 16'
check_invalid usb_ulpi_fs_cdc_link MAX_PACKET_BYTES 0 'MAX_PACKET_BYTES must be at least 1'
# Each variant uses identical public-port stimulus for authored and mapped RTL.
# New benches compare all sampled outputs; the legacy buffer compares summaries.
check_variant() {
    unit=$1
    variant=$2
    svparams=$3
    yosysparams=$4
    lintparams=$5
    bench="systemverilog/testbench/rtl/tb_$unit.sv"
    # Parameter argument strings below are fixed literals in this script.
    # shellcheck disable=SC2086
    run "${variant}_compile" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
        -s "tb_$unit" $svparams -o "$out/$variant.vvp" systemverilog/rtl/usb_ulpi*.sv "$bench"
    simulate "${variant}_rtl" "$out/$variant.vvp"
    # shellcheck disable=SC2086
    run "${variant}_lint" verilator --lint-only -Wall --timing --timescale 1ns/1ps \
        --top-module "tb_$unit" $lintparams --Mdir "$out/lint_$variant" \
        systemverilog/rtl/usb_ulpi*.sv "$bench"
    {
        printf 'read_verilog -sv ../../systemverilog/rtl/usb_ulpi*.sv\n'
        printf 'chparam %s %s\n' "$yosysparams" "$unit"
        printf 'hierarchy -check -top %s\nproc\n' "$unit"
        printf 'select -assert-none t:$dlatch t:$adlatch\n'
        printf 'synth -flatten -noabc -encfile %s.enc -top %s\n' "$variant" "$unit"
        printf 'abc -script abc.script\nopt_clean\n'
        printf 'select -assert-none t:$_DLATCH_* t:$mem* t:$_DFF_N* t:$_DFFE_N* t:$_SDFF_N* t:$_SDFFE_N* t:$_SDFFCE_N*\n'
        printf 'check -assert\nstat\nwrite_json %s.json\nwrite_verilog -noattr %s_netlist.v\n' "$variant" "$variant"
    } >"$out/$variant.ys"
    run "${variant}_synth" sh -c 'cd "$1" && yosys -Q -T -e ".*" -s "$2"' sh "$out" "$variant.ys"
    # shellcheck disable=SC2086
    run "${variant}_netcompile" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
        -DULPI_NETLIST -DULPI_BUFFER_NETLIST -s "tb_$unit" $svparams \
        -o "$out/${variant}_net.vvp" "$out/${variant}_netlist.v" "$bench"
    simulate "${variant}_net" "$out/${variant}_net.vvp"
    run "${variant}_equivalence" cmp "$out/${variant}_rtl.trace" "$out/${variant}_net.trace"
    # Prove the new standalone engines. The flattened packet-buffer/controller
    # composition is covered by full public traces, not an unbounded proof.
    if [ "$unit" = usb_ulpi_phy_config ] || [ "$unit" = usb_ulpi_cdc_mailbox ]; then
        {
            printf 'read_verilog -sv ../../systemverilog/rtl/usb_ulpi*.sv\n'
            printf 'chparam %s %s\nhierarchy -top %s\nproc\nflatten\nmemory\nopt\n' "$yosysparams" "$unit" "$unit"
            printf 'rename %s gold\nread_verilog %s_netlist.v\nrename %s gate\n' "$unit" "$variant" "$unit"
            printf 'proc\nmemory\nopt\nclk2fflogic\n'
            printf 'equiv_make -encfile %s.enc gold gate equiv\n' "$variant"
            printf 'hierarchy -top equiv\nequiv_simple\nequiv_induct -seq 4\nequiv_status -assert\n'
        } >"$out/${variant}_formal.ys"
        run "${variant}_formal" sh -c 'cd "$1" && yosys -Q -T -e ".*" -s "$2"' sh "$out" "${variant}_formal.ys"
    fi
}
for speed in 0 1; do
    check_variant usb_ulpi_phy_config "config_$speed" \
        "-Ptb_usb_ulpi_phy_config.LOW_SPEED=$speed" \
        "-set LOW_SPEED $speed -set TIMEOUT_CYCLES 160" "-GLOW_SPEED=1'b$speed"
done
for width in 1 3 9 12; do
    for ratio in slow fast; do
        if [ "$ratio" = slow ]; then src=3; dst=11; else src=11; dst=3; fi
        check_variant usb_ulpi_cdc_mailbox "cdc_${width}_$ratio" \
            "-Ptb_usb_ulpi_cdc_mailbox.WIDTH=$width -Ptb_usb_ulpi_cdc_mailbox.SRC_HALF=$src -Ptb_usb_ulpi_cdc_mailbox.DST_HALF=$dst" \
            "-set WIDTH $width" "-GWIDTH=$width -GSRC_HALF=$src -GDST_HALF=$dst"
    done
done
for size in 1 3 5; do
    for speed in 0 1; do
        if [ "$speed" = 0 ]; then half=3; else half=17; fi
        check_variant usb_ulpi_fs_cdc_link "link_${size}_$speed" \
            "-Ptb_usb_ulpi_fs_cdc_link.MAX_PACKET_BYTES=$size -Ptb_usb_ulpi_fs_cdc_link.LOW_SPEED=$speed -Ptb_usb_ulpi_fs_cdc_link.SYS_HALF=$half" \
            "-set MAX_PACKET_BYTES $size -set LOW_SPEED $speed -set CONFIG_TIMEOUT_CYCLES 256" \
            "-GMAX_PACKET_BYTES=$size -GLOW_SPEED=1'b$speed -GSYS_HALF=$half"
    done
done
# Recheck the unchanged packet buffer across its original capacity matrix.
for size in 1 2 3 5 128; do
    check_variant usb_ulpi_fs_packet_buffer "buffer_$size" \
        "-Ptb_usb_ulpi_fs_packet_buffer.MAX_PACKET_BYTES=$size" \
        "-set MAX_PACKET_BYTES $size" "-GMAX_PACKET_BYTES=$size"
done
run transpiler sh -c 'cd ocaml && dune build --build-dir "$1" -j 1 ./transpiler' sh "$root/$out/dune"
mkdir -p "$out/veryl/src"
cp veryl/Veryl.toml veryl/Veryl.lock "$out/veryl/"
run generate "$out/dune/default/transpiler/bin/main.exe" veryl "$out/veryl/src" \
    systemverilog/rtl/usb_ulpi*.sv
run veryl_multiclock sh -c 'cd "$1" && veryl fmt && veryl fmt && veryl fmt --check && veryl build' \
    sh "$out/veryl"
for generated_unit in usb_ulpi_cdc_mailbox usb_ulpi_fs_cdc_link usb_ulpi_fs_frontend \
    usb_ulpi_fs_packet_buffer usb_ulpi_phy_config; do
    run "${generated_unit}_source_parity" cmp "$out/veryl/src/$generated_unit.veryl" \
        "veryl/src/$generated_unit.veryl"
    run "${generated_unit}_generated_lint" verilator --lint-only -Wall \
        --top-module "$generated_unit" --Mdir "$out/lint-generated-$generated_unit" \
        "$out"/veryl/sv/usb_ulpi*.sv
done
check_generated() {
    generated_unit=$1
    generated_variant=$2
    generated_params=$3
    # Parameter argument strings below are fixed literals in this script.
    # shellcheck disable=SC2086
    run "${generated_variant}_generated_compile" iverilog -g2012 -Wall \
        -c systemverilog/tools/timescale.f -s "tb_$generated_unit" $generated_params \
        -o "$out/${generated_variant}_generated.vvp" "$out"/veryl/sv/usb_ulpi*.sv \
        "systemverilog/testbench/rtl/tb_$generated_unit.sv"
    simulate "${generated_variant}_generated" "$out/${generated_variant}_generated.vvp"
    run "${generated_variant}_generated_compare" cmp "$out/${generated_variant}_rtl.trace" \
        "$out/${generated_variant}_generated.trace"
}
for speed in 0 1; do
    check_generated usb_ulpi_phy_config "config_$speed" \
        "-Ptb_usb_ulpi_phy_config.LOW_SPEED=$speed"
done
for width in 1 3 9 12; do
    for ratio in slow fast; do
        if [ "$ratio" = slow ]; then src=3; dst=11; else src=11; dst=3; fi
        check_generated usb_ulpi_cdc_mailbox "cdc_${width}_$ratio" \
            "-Ptb_usb_ulpi_cdc_mailbox.WIDTH=$width -Ptb_usb_ulpi_cdc_mailbox.SRC_HALF=$src -Ptb_usb_ulpi_cdc_mailbox.DST_HALF=$dst"
    done
done
for size in 1 3 5; do
    for speed in 0 1; do
        if [ "$speed" = 0 ]; then half=3; else half=17; fi
        check_generated usb_ulpi_fs_cdc_link "link_${size}_$speed" \
            "-Ptb_usb_ulpi_fs_cdc_link.MAX_PACKET_BYTES=$size -Ptb_usb_ulpi_fs_cdc_link.LOW_SPEED=$speed -Ptb_usb_ulpi_fs_cdc_link.SYS_HALF=$half"
    done
done
for size in 1 2 3 5 128; do
    check_generated usb_ulpi_fs_packet_buffer "buffer_$size" \
        "-Ptb_usb_ulpi_fs_packet_buffer.MAX_PACKET_BYTES=$size"
done
printf 'PASS: standalone ULPI integration gate including generated CDC\n'
