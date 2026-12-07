#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Checks the SystemVerilog core and the Tiny Tapeout wrapper against the Rust model.
#
# Every tool warning is an error. Verilator (-Wall, warnings fatal by default) and Yosys (-e '.*'
# turns every warning into an error) exit nonzero on a warning. iverilog, vvp and cargo build exit
# 0 on a warning, so their output is also checked for "warning" and "sorry" (case-insensitive).
#
# 0. No negedge in rtl/, tb/ or tiny_tapeout/: every state change is on the rising edge of clk.
# 1. Verilator lint (-Wall) and a Yosys synthesis with `check -assert`, for the core, the
#    wrapper, the bridge (eFPGA, its serial SRAM client on arbiter client 3, SRAM arbiter, CPU
#    cache and macro), the arbiter, the eFPGA serial client, the bridge cache, the L1/L2/L3 data
#    cache hierarchy on four bridges, the eTPU, its SRAM operand port, the dual-port eTPU and the
#    four-bridge eTPU grid, followed by the grid Icarus testbench, which must print PASS.
# 1b. Icarus simulation of rtl/etpu.sv on each crates/etpu/tests/vectors/*.ops, cycle for cycle
#    against the Rust model's `--hex` output.
# 2. Icarus Verilog simulation of every examples/*.hex with several pin inputs. stdout and
#    stderr must match the Rust CLI exactly, and the exit status must be 1 exactly when
#    the Rust CLI reports a trap. (vvp always exits 0, so the status is derived from stderr.)
# 3. The same runs through the Tiny Tapeout wrapper, which loads the program through its
#    two-cycle byte loader. Its stdout (pc and pins) must match the Rust CLI stdout, and it must
#    write nothing to stderr.
#
# Usage: scripts/sv_check.sh [cycles]   (default 200)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cycles=${1:-200}
build="$root/target/sv"
etpu_build="$root/target/etpu"
mkdir -p "$build" "$etpu_build" "$root/target/tmp"
tmp=$(mktemp -d "$root/target/tmp/sv_check.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

rtl="$root/rtl"
tb="$root/tb"
tt_src="$root/tiny_tapeout/src/tt_um_protocol_emulator.sv"
tt_tb="$root/tiny_tapeout/test/tb_tt_um_protocol_emulator.sv"
sram_stub="$root/scripts/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv"
# The macro's behavioural core is the PDK's own model. It needs target/pdk (scripts/tt_precheck.sh).
pdk="$root/target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog"
timescale="$root/scripts/timescale.f"
# The PDK models carry `timescale 1ns/10ps. scripts/timeunit.sv goes first and the PDK models
# last, so every other design element has an explicit 1ns/1ps unit (see that file).
timeunit="$root/scripts/timeunit.sv"

# Runs a command; fails, showing its output, if it exits nonzero or prints a warning.
clean() {
  if ! "$@" >"$tmp/tool.log" 2>&1 || grep -Eiq 'warning|sorry' "$tmp/tool.log"; then
    cat "$tmp/tool.log"
    echo "failed or warned: $*"
    exit 1
  fi
}

no_negedge() {
  if grep -n negedge "$@"; then
    echo "negedge found: all state changes must be on posedge clk"
    exit 1
  fi
}

# lint TOP FILE...
lint() {
  top=$1
  shift
  clean verilator --lint-only -Wall --top-module "$top" "$@"
}

# synth TOP FILE...
synth() {
  top=$1
  shift
  (cd "$tmp" && clean yosys -q -e '.*' -p "hierarchy -check -top $top; synth -top $top; check -assert" "$@")
}

icarus() {
  clean iverilog -g2012 -Wall -c "$timescale" "$@"
}

# sim_pass NAME VVP [PLUSARG...]: the testbench must print a PASS line and no warning.
sim_pass() {
  name=$1
  shift
  clean vvp -n "$@"
  if ! grep -qx PASS "$tmp/tool.log"; then
    cat "$tmp/tool.log"
    echo "$name testbench failed"
    exit 1
  fi
}

# Core and Tiny Tapeout wrapper.
set -- "$rtl/pe_pkg.sv" "$rtl/pe_alu_slice.sv" "$rtl/pe_instruction_memory_bank.sv" \
  "$rtl/pe_instruction_memory.sv" "$rtl/protocol_emulator.sv"
no_negedge "$@" "$tt_src" "$tb/tb_protocol_emulator.sv" "$tt_tb"
lint protocol_emulator "$@"
lint tt_um_protocol_emulator "$@" "$tt_src"
synth protocol_emulator "$@"
synth tt_um_protocol_emulator "$@" "$tt_src"
icarus -o "$build/tb.vvp" "$@" "$tb/tb_protocol_emulator.sv"
icarus -o "$build/tt.vvp" "$@" "$tt_src" "$tt_tb"

# eFPGA fabric and behavioural SRAM.
no_negedge "$rtl/br_efpga.sv" "$rtl/br_sram.sv" "$tb/tb_bridge.sv"
lint br_efpga "$rtl/br_efpga.sv"
lint br_sram "$rtl/br_sram.sv"
(cd "$tmp" && clean yosys -q -e '.*' -p 'synth -top br_efpga -flatten; check -assert' \
  "$rtl/br_efpga.sv" "$rtl/br_sram.sv")
icarus -o "$build/bridge.vvp" "$rtl/br_efpga.sv" "$rtl/br_sram.sv" "$tb/tb_bridge.sv"
sim_pass bridge "$build/bridge.vvp"

# SRAM arbiter.
no_negedge "$rtl/br_sram_arbiter.sv" "$tb/tb_br_sram_arbiter.sv"
lint br_sram_arbiter "$rtl/br_sram_arbiter.sv"
synth br_sram_arbiter "$rtl/br_sram_arbiter.sv"
icarus -s tb_br_sram_arbiter -o "$build/br_sram_arbiter.vvp" \
  "$rtl/br_sram_arbiter.sv" "$rtl/br_sram.sv" "$tb/tb_br_sram_arbiter.sv"
sim_pass "SRAM arbiter" "$build/br_sram_arbiter.vvp"

# eFPGA serial SRAM client.
no_negedge "$rtl/br_efpga_client.sv" "$tb/tb_br_efpga_client.sv"
lint br_efpga_client "$rtl/br_efpga_client.sv"
synth br_efpga_client "$rtl/br_efpga_client.sv"
icarus -s tb_br_efpga_client -o "$build/br_efpga_client.vvp" \
  "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_sram.sv" "$tb/tb_br_efpga_client.sv"
sim_pass "eFPGA SRAM client" "$build/br_efpga_client.vvp"

# SRAM macro wrapper on the PDK model.
no_negedge "$rtl/br_sram_macro.sv" "$tb/tb_br_sram_macro.sv"
lint br_sram_macro "$rtl/br_sram_macro.sv" "$sram_stub"
icarus -DFUNCTIONAL -o "$build/sram_macro.vvp" "$timeunit" \
  "$rtl/br_sram.sv" "$rtl/br_sram_macro.sv" "$tb/tb_br_sram_macro.sv" \
  "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "SRAM macro wrapper" "$build/sram_macro.vvp"

# The wired bridge: four arbiter clients on the macro, client 0 through the CPU cache and client 3
# the eFPGA through its serial client.
set -- "$rtl/br_efpga.sv" "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_cache.sv" \
  "$rtl/br_sram_macro.sv" "$rtl/br_bridge.sv"
no_negedge "$@" "$tb/tb_br_bridge.sv"
lint br_bridge "$@" "$sram_stub"
synth br_bridge "$@" "$sram_stub"
icarus -DFUNCTIONAL -s tb_br_bridge -o "$build/br_bridge.vvp" "$timeunit" "$@" \
  "$tb/tb_br_bridge.sv" "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "wired bridge" "$build/br_bridge.vvp"

# Bridge cache.
no_negedge "$rtl/br_cache.sv" "$tb/tb_br_cache.sv"
lint br_cache "$rtl/br_cache.sv"
synth br_cache "$rtl/br_cache.sv"
icarus -s tb_br_cache -o "$build/br_cache.vvp" \
  "$rtl/br_cache.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_sram.sv" "$tb/tb_br_cache.sv"
sim_pass "bridge cache" "$build/br_cache.vvp"

# Grid data cache hierarchy (L1 per slice, L2 per tiny CPU, L3) on four wired bridges.
set -- "$rtl/pe_cache.sv" "$rtl/pe_cache_bridge.sv" "$rtl/pe_cache_hier.sv"
no_negedge "$@" "$tb/tb_pe_cache_hier.sv"
lint pe_cache "$rtl/pe_cache.sv"
synth pe_cache "$rtl/pe_cache.sv"
lint pe_cache_bridge "$rtl/pe_cache_bridge.sv"
synth pe_cache_bridge "$rtl/pe_cache_bridge.sv"
lint pe_cache_hier "$@"
synth pe_cache_hier "$@"
icarus -DFUNCTIONAL -s tb_pe_cache_hier -o "$build/pe_cache_hier.vvp" "$timeunit" \
  "$rtl/br_efpga.sv" "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_cache.sv" \
  "$rtl/br_sram_macro.sv" "$rtl/br_bridge.sv" "$@" "$tb/tb_pe_cache_hier.sv" \
  "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "cache hierarchy" "$build/pe_cache_hier.vvp"

# eTPU and its SRAM operand port.
no_negedge "$rtl/etpu.sv" "$tb/tb_etpu.sv" "$rtl/etpu_port.sv" "$tb/tb_etpu_port.sv"
lint etpu "$rtl/etpu.sv"
synth etpu "$rtl/etpu.sv"
lint etpu_port "$rtl/etpu_port.sv"
synth etpu_port "$rtl/etpu_port.sv"
icarus -s tb_etpu_port -o "$build/etpu_port.vvp" \
  "$rtl/etpu_port.sv" "$rtl/etpu.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_sram.sv" "$tb/tb_etpu_port.sv"
sim_pass "eTPU operand port" "$build/etpu_port.vvp"

# Dual-port eTPU and the four-bridge eTPU grid.
set -- "$rtl/etpu.sv" "$rtl/etpu_port.sv" "$rtl/etpu_dual.sv"
no_negedge "$@"
lint etpu_dual "$@"
synth etpu_dual "$@"

set -- "$rtl/br_efpga.sv" "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_cache.sv" \
  "$rtl/br_sram_macro.sv" "$rtl/br_bridge.sv" "$rtl/etpu.sv" "$rtl/etpu_port.sv" \
  "$rtl/etpu_dual.sv" "$rtl/br_etpu_grid.sv"
no_negedge "$@" "$tb/tb_br_etpu_grid.sv"
lint br_etpu_grid "$@" "$sram_stub"
synth br_etpu_grid "$@" "$sram_stub"
icarus -DFUNCTIONAL -s tb_br_etpu_grid -o "$build/br_etpu_grid.vvp" "$timeunit" "$@" \
  "$tb/tb_br_etpu_grid.sv" "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "eTPU grid" "$build/br_etpu_grid.vvp"
icarus -o "$etpu_build/tb.vvp" "$rtl/etpu.sv" "$tb/tb_etpu.sv"

clean cargo build -q --manifest-path "$root/Cargo.toml" -p protocol_emulator -p etpu

rust="$root/target/x86_64-unknown-linux-musl/debug/protocol_emulator"
runs=0
failed=0
for hex in "$root"/examples/*.hex; do
  # $readmemh does not understand comments, so strip them and pad to the full IMEM.
  sed -e 's/#.*//' "$hex" | grep -v '^[[:space:]]*$' >"$tmp/prog.hex"
  words=$(wc -l <"$tmp/prog.hex")
  yes E000 | head -n $((64 - words)) >>"$tmp/prog.hex"
  for pins in 00 02 A5 FF; do
    runs=$((runs + 1))
    rc_rust=0
    "$rust" "$hex" "$cycles" "$pins" >"$tmp/rust.out" 2>"$tmp/rust.err" || rc_rust=$?
    vvp -n "$build/tb.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" \
      >"$tmp/sv.out" 2>"$tmp/sv.err"
    vvp -n "$build/tt.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" \
      >"$tmp/tt.out" 2>"$tmp/tt.err"
    expect_rc=0
    if [ -s "$tmp/rust.err" ]; then expect_rc=1; fi
    if [ "$rc_rust" -ne "$expect_rc" ] ||
      ! cmp -s "$tmp/rust.out" "$tmp/sv.out" ||
      ! cmp -s "$tmp/rust.err" "$tmp/sv.err"; then
      echo "MISMATCH: $(basename "$hex") pins=$pins (rust exit $rc_rust)"
      diff "$tmp/rust.out" "$tmp/sv.out" | head -n 10 || true
      diff "$tmp/rust.err" "$tmp/sv.err" | head -n 10 || true
      failed=$((failed + 1))
    fi
    if ! cmp -s "$tmp/rust.out" "$tmp/tt.out" || [ -s "$tmp/tt.err" ]; then
      echo "MISMATCH (Tiny Tapeout wrapper): $(basename "$hex") pins=$pins"
      diff "$tmp/rust.out" "$tmp/tt.out" | head -n 10 || true
      head -n 10 "$tmp/tt.err"
      failed=$((failed + 1))
    fi
  done
done

# The eTPU runs each operation file through the Rust model and checks {valid, data} every clock.
etpu_rust="$root/target/x86_64-unknown-linux-musl/debug/etpu"
for ops in "$root"/crates/etpu/tests/vectors/*.ops; do
  name=$(basename "$ops" .ops)
  "$etpu_rust" "$ops" --hex "$tmp/etpu_$name" >/dev/null
  runs=$((runs + 1))
  if ! vvp -n "$etpu_build/tb.vvp" +OPS="$tmp/etpu_$name/ops.hex" \
    +EXPECTED="$tmp/etpu_$name/expected.hex" >"$tmp/etpu.log" 2>&1 ||
    grep -Eiq 'warning|sorry' "$tmp/etpu.log" || ! grep -qx PASS "$tmp/etpu.log"; then
    echo "MISMATCH: eTPU RTL on $name.ops"
    head -n 10 "$tmp/etpu.log"
    failed=$((failed + 1))
  fi
done

if [ "$failed" -ne 0 ]; then
  echo "$failed mismatches in $runs runs"
  exit 1
fi
echo "lint, synthesis and simulation warning-free; all $runs core, wrapper and eTPU runs identical to Rust ($cycles cycles)"
