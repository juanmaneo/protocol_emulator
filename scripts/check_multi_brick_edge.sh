#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Focused opt-in gate; does not alter the shared xtask or PDK.
# Usage: sh scripts/check_multi_brick_edge.sh
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
out=target/multi-brick-edge
pdk=target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog
mkdir -p "$out"

for tool in iverilog vvp verilator yosys; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf 'FAIL: required tool not found: %s\n' "$tool" >&2
        exit 1
    fi
done
for model in RM_IHPSG13_1P_64x16_c2.v RM_IHPSG13_1P_core_behavioral.v; do
    if [ ! -r "$pdk/$model" ]; then
        printf 'FAIL: install the project PDK models; missing %s/%s\n' "$pdk" "$model" >&2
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

require_pass() {
    if ! grep -Fxq PASS "$1"; then
        printf 'FAIL: no standalone PASS line in %s\n' "$1" >&2
        exit 1
    fi
}

run_checked runner_syntax sh -n scripts/check_multi_brick_edge.sh
for bricks in 1 2 3; do
    run_checked "supervisor_lint_$bricks" verilator --lint-only -Wall --timing \
        --timescale 1ns/1ps --top-module tb_br_cascade_supervisor \
        --Mdir "$out/verilator_supervisor_$bricks" "-GBRICKS=$bricks" \
        systemverilog/rtl/br_cascade_supervisor.sv \
        systemverilog/testbench/rtl/tb_br_cascade_supervisor.sv
    run_checked "supervisor_compile_$bricks" iverilog -g2012 -Wall \
        -c systemverilog/tools/timescale.f -s tb_br_cascade_supervisor \
        "-Ptb_br_cascade_supervisor.BRICKS=$bricks" -o "$out/supervisor_$bricks.vvp" \
        systemverilog/rtl/br_cascade_supervisor.sv \
        systemverilog/testbench/rtl/tb_br_cascade_supervisor.sv
    run_checked "supervisor_sim_$bricks" vvp -n "$out/supervisor_$bricks.vvp"
    require_pass "$out/check_supervisor_sim_$bricks.log"
    run_checked "supervisor_synth_$bricks" yosys -Q -T -e '.*' -p \
        "read_verilog -sv systemverilog/rtl/br_cascade_supervisor.sv; chparam -set BRICKS $bricks br_cascade_supervisor; hierarchy -check -top br_cascade_supervisor; synth -noabc -top br_cascade_supervisor; check -assert; write_verilog -noattr $out/supervisor_$bricks.v"
    run_checked "supervisor_netlist_compile_$bricks" iverilog -g2012 -Wall \
        -c systemverilog/tools/timescale.f -s tb_br_cascade_supervisor -DSYNTH_NETLIST \
        "-Ptb_br_cascade_supervisor.BRICKS=$bricks" -o "$out/supervisor_netlist_$bricks.vvp" \
        "$out/supervisor_$bricks.v" systemverilog/testbench/rtl/tb_br_cascade_supervisor.sv
    run_checked "supervisor_netlist_sim_$bricks" vvp -n "$out/supervisor_netlist_$bricks.vvp"
    require_pass "$out/check_supervisor_netlist_sim_$bricks.log"
done

for lo in 0 1; do
    for hi in 0 1; do
        tag="$lo$hi"
        run_checked "edge_lint_$tag" verilator --lint-only -Wall \
            --top-module br_cascade_edge --Mdir "$out/verilator_edge_$tag" \
            "-GHAS_LO=1'b$lo" "-GHAS_HI=1'b$hi" systemverilog/rtl/br_cascade_edge.sv
        run_checked "edge_bench_lint_$tag" verilator --lint-only -Wall --timing \
            --timescale 1ns/1ps --top-module tb_br_cascade_edge \
            --Mdir "$out/verilator_edge_bench_$tag" "-GHAS_LO=1'b$lo" "-GHAS_HI=1'b$hi" \
            systemverilog/rtl/br_cascade_edge.sv systemverilog/testbench/rtl/tb_br_cascade_edge.sv
        run_checked "edge_compile_$tag" iverilog -g2012 -Wall \
            -c systemverilog/tools/timescale.f -s tb_br_cascade_edge \
            "-Ptb_br_cascade_edge.HAS_LO=$lo" "-Ptb_br_cascade_edge.HAS_HI=$hi" \
            -o "$out/edge_$tag.vvp" systemverilog/rtl/br_cascade_edge.sv \
            systemverilog/testbench/rtl/tb_br_cascade_edge.sv
        run_checked "edge_sim_$tag" vvp -n "$out/edge_$tag.vvp"
        require_pass "$out/check_edge_sim_$tag.log"

        # This connector must synthesize to wires/constants only, not registers or buffers.
        run_checked "edge_synth_$tag" yosys -Q -T -e '.*' -p \
            "read_verilog -sv systemverilog/rtl/br_cascade_edge.sv; chparam -set HAS_LO $lo -set HAS_HI $hi br_cascade_edge; hierarchy -check -top br_cascade_edge; synth -top br_cascade_edge; select -assert-none t:*; check -assert; write_verilog -noattr $out/edge_$tag.v"
        run_checked "edge_netlist_compile_$tag" iverilog -g2012 -Wall \
            -c systemverilog/tools/timescale.f -s tb_br_cascade_edge -DSYNTH_NETLIST \
            "-Ptb_br_cascade_edge.HAS_LO=$lo" "-Ptb_br_cascade_edge.HAS_HI=$hi" \
            -o "$out/edge_netlist_$tag.vvp" "$out/edge_$tag.v" \
            systemverilog/testbench/rtl/tb_br_cascade_edge.sv
        run_checked "edge_netlist_sim_$tag" vvp -n "$out/edge_netlist_$tag.vvp"
        require_pass "$out/check_edge_netlist_sim_$tag.log"
    done
done

set -- \
    systemverilog/rtl/pe_pkg.sv \
    systemverilog/rtl/pe_alu_slice.sv \
    systemverilog/rtl/pe_nibble.sv \
    systemverilog/rtl/pe_instruction_memory_bank.sv \
    systemverilog/rtl/pe_instruction_memory.sv \
    systemverilog/rtl/protocol_emulator.sv \
    systemverilog/rtl/pe_cpu32.sv \
    systemverilog/rtl/br_cascade_edge.sv
for bricks in 1 2 3; do
    run_checked "control_lint_$bricks" verilator --lint-only -Wall --timing --timescale 1ns/1ps \
        --top-module tb_pe_cascade_control --Mdir "$out/verilator_control_$bricks" "-GBRICKS=$bricks" \
        "$@" systemverilog/rtl/br_cascade_supervisor.sv \
        systemverilog/testbench/rtl/tb_pe_cascade_control.sv
    run_checked "control_compile_$bricks" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
        -s tb_pe_cascade_control "-Ptb_pe_cascade_control.BRICKS=$bricks" \
        -o "$out/control_$bricks.vvp" "$@" systemverilog/rtl/br_cascade_supervisor.sv \
        systemverilog/testbench/rtl/tb_pe_cascade_control.sv
    run_checked "control_sim_$bricks" vvp -n "$out/control_$bricks.vvp"
    require_pass "$out/check_control_sim_$bricks.log"
done
run_checked standalone_lint verilator --lint-only -Wall --timing --timescale 1ns/1ps \
    --top-module tb_br_cascade_standalone --Mdir "$out/verilator_standalone" \
    "$@" systemverilog/testbench/rtl/tb_br_cascade_standalone.sv
run_checked standalone_compile iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s tb_br_cascade_standalone -o "$out/standalone.vvp" \
    "$@" systemverilog/testbench/rtl/tb_br_cascade_standalone.sv
run_checked standalone_sim vvp -n "$out/standalone.vvp"
require_pass "$out/check_standalone_sim.log"

set -- "$@" \
    systemverilog/rtl/br_cpu_sram_client.sv \
    systemverilog/rtl/br_efpga.sv \
    systemverilog/rtl/br_efpga_client.sv \
    systemverilog/rtl/br_sram_arbiter.sv \
    systemverilog/rtl/br_sram_macro.sv \
    systemverilog/rtl/etpu.sv \
    systemverilog/rtl/etpu_port.sv \
    systemverilog/rtl/etpu_single.sv \
    systemverilog/rtl/br_brick.sv
run_checked rejected_host_compile iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s br_brick -Pbr_brick.CASCADE_SYNC=1 -Pbr_brick.SRAM_HOST=1 \
    -o "$out/rejected_host.vvp" "$@" \
    systemverilog/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv
if vvp -n "$out/rejected_host.vvp" >"$out/check_rejected_host_sim.log" 2>&1; then
    printf 'FAIL: independent host reset accepted in coordinated mode\n' >&2
    exit 1
fi
cat "$out/check_rejected_host_sim.log"
if ! grep -Fq 'CASCADE_SYNC requires SRAM_HOST=0' "$out/check_rejected_host_sim.log"; then
    printf 'FAIL: invalid host configuration failed for an unexpected reason\n' >&2
    exit 1
fi
run_checked integration_lint verilator --lint-only -Wall --timing --timescale 1ns/1ps \
    --top-module tb_br_cascade_integration --Mdir "$out/verilator_integration" \
    "$@" systemverilog/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv \
    systemverilog/testbench/rtl/tb_br_cascade_integration.sv
run_checked integration_compile iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
    -s tb_br_cascade_integration -o "$out/integration.vvp" -DFUNCTIONAL \
    systemverilog/tools/timeunit.sv "$@" systemverilog/testbench/rtl/tb_br_cascade_integration.sv \
    "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
run_checked integration_sim vvp -n "$out/integration.vvp"
require_pass "$out/check_integration_sim.log"

set -- "$@" systemverilog/rtl/br_cascade_supervisor.sv systemverilog/rtl/br_cascade_chain.sv
for bricks in 1 2 3; do
    run_checked "chain_lint_$bricks" verilator --lint-only -Wall --timing --timescale 1ns/1ps \
        --top-module tb_br_cascade_chain --Mdir "$out/verilator_chain_$bricks" "-GBRICKS=$bricks" \
        "$@" systemverilog/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv \
        systemverilog/testbench/rtl/tb_br_cascade_chain.sv
    run_checked "chain_compile_$bricks" iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
        -s tb_br_cascade_chain "-Ptb_br_cascade_chain.BRICKS=$bricks" \
        -o "$out/chain_$bricks.vvp" -DFUNCTIONAL systemverilog/tools/timeunit.sv \
        "$@" systemverilog/testbench/rtl/tb_br_cascade_chain.sv \
        "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
    run_checked "chain_sim_$bricks" vvp -n "$out/chain_$bricks.vvp"
    require_pass "$out/check_chain_sim_$bricks.log"
    run_checked "chain_synth_$bricks" yosys -Q -T -e '.*' -p \
        "chparam -set BRICKS $bricks br_cascade_chain; hierarchy -check -top br_cascade_chain; synth -noabc -top br_cascade_chain; check -assert; write_verilog -noattr $out/chain_$bricks.v" \
        "$@" systemverilog/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv
done
printf 'PASS: coordinated multi-brick edge checks; logs and netlists in %s/\n' "$out"
