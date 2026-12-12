#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Checks the SystemVerilog core, the Matriochki brick and the Tiny Tapeout top against the Rust model.
#
# Every tool warning is an error. Verilator (-Wall, warnings fatal by default) and Yosys (-e '.*'
# turns every warning into an error) exit nonzero on a warning. iverilog, vvp and cargo build exit
# 0 on a warning, so their output is also checked for "warning" and "sorry" (case-insensitive).
#
# 0. No negedge in rtl/, tb/ or tiny_tapeout/: every state change is on the rising edge of clk.
# 1. Verilator lint (-Wall) and a Yosys synthesis with `check -assert`, for the core, its 4-bit
#    slice (pe_nibble), the 32-bit CPU (the core at eight slices), the bridge (eFPGA, its serial
#    SRAM client on arbiter client 3, SRAM arbiter, CPU cache and macro), the arbiter, the eFPGA
#    serial client, the bridge cache, the L1/L2/L3 data cache hierarchy on four bridges, the 32-bit
#    CPU memory port on it, the core with MEM_EN = 0, the eTPU, its SRAM operand port, the
#    dual-port eTPU, the four-bridge eTPU grid and the Matriochki brick, followed by the Icarus
#    testbenches, which must print PASS.
# 1b. Icarus simulation of rtl/etpu.sv, cycle for cycle against the Rust model's `--hex` output:
#    crates/etpu/tests/vectors/*.ops at ACC_W 32 and 8, and vectors/acc24/*.ops at ACC_W 24.
# 2. Icarus Verilog simulation of every examples/*.hex with several pin inputs. stdout and
#    stderr must match the Rust CLI exactly, and the exit status must be 1 exactly when
#    the Rust CLI reports a trap. (vvp always exits 0, so the status is derived from stderr.)
#    The 8-bit core runs against the Rust CLI. The 32-bit CPU (pe_cpu32, the core at eight
#    slices) runs against `protocol_emulator --slices 8`, under the same rules.
#    A program with LD or ST (a word with bit 15 set and bits 14:12 = 111) cannot be compared
#    cycle for cycle: the cache stalls the CPU, and the 8-bit and 32-bit benches tie the memory
#    port off. Its events (out, ld, st, trap: `protocol_emulator --events`) are compared with the
#    events tb_pe_mem_run prints on the 32-bit CPU memory port instead.
# 3. The same runs through the Tiny Tapeout top, which is one Matriochki brick behind a byte-wide
#    loader. Its stdout (pc and pins) must match `protocol_emulator --slices 8`, and it must write
#    nothing to stderr. A program with LD or ST is only run and must write nothing to stderr: the
#    brick's SRAMs are not zero-initialised, so its loads differ from the Rust zero memory.
# 4. The Tiny Tapeout self-test (+SELFTEST) of the loader's other commands.
#
# Usage: scripts/sv_check.sh [cycles]   (default 200)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cycles=${1:-200}
build="$root/target/sv"
etpu_build="$root/target/etpu"
mkdir -p "$build" "$etpu_build" "$root/target/tmp"
(cd "$root" && cargo xtask lint-stubs)
tmp=$(mktemp -d "$root/target/tmp/sv_check.XXXXXX")

rtl="$root/rtl"
tb="$root/tb"
tt_src="$root/tiny_tapeout/src/tt_um_protocol_emulator.sv"
tt_tb="$root/tiny_tapeout/test/tb_tt_um_protocol_emulator.sv"
sram_stub="$root/target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv"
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

# trace_matches RUST SIM RUST_STATUS: the stdout and stderr of the Icarus run SIM must equal those
# of the Rust run RUST (files in $tmp). The Rust status is 1 exactly when it wrote to stderr.
trace_matches() {
  expect_rc=0
  if [ -s "$tmp/$1.err" ]; then expect_rc=1; fi
  [ "$3" -eq "$expect_rc" ] && cmp -s "$tmp/$1.out" "$tmp/$2.out" &&
    cmp -s "$tmp/$1.err" "$tmp/$2.err"
}

# has_memory_op HEX: true if the listing holds an LD or ST. Those words have bit 15 set and bits
# 14:12 = 111, the memory opcode group (CTL_MEM in pe_pkg).
has_memory_op() {
  for w in $(sed -e 's/#.*//' "$1"); do
    if [ $(( (0x$w >> 15) & 1 )) -eq 1 ] && [ $(( (0x$w >> 12) & 7 )) -eq 7 ]; then
      return 0
    fi
  done
  return 1
}

# Core.
set -- "$rtl/pe_pkg.sv" "$rtl/pe_alu_slice.sv" "$rtl/pe_nibble.sv" "$rtl/pe_instruction_memory_bank.sv" \
  "$rtl/pe_instruction_memory.sv" "$rtl/protocol_emulator.sv"
no_negedge "$@" "$tb/tb_protocol_emulator.sv"
lint protocol_emulator "$@"
synth protocol_emulator "$@"
icarus -o "$build/tb.vvp" "$@" "$tb/tb_protocol_emulator.sv"

# The 32-bit CPU is the core at eight slices: one shared fetch block, four 8-bit datapaths. Its
# traces are checked against `protocol_emulator --slices 8` in the example loop below.
set -- "$rtl/pe_pkg.sv" "$rtl/pe_alu_slice.sv" "$rtl/pe_nibble.sv" "$rtl/pe_instruction_memory_bank.sv" \
  "$rtl/pe_instruction_memory.sv" "$rtl/protocol_emulator.sv" "$rtl/pe_cpu32.sv"
no_negedge "$@" "$tb/tb_pe_cpu32.sv"
lint pe_cpu32 "$@"
synth pe_cpu32 "$@"
icarus -s tb_pe_cpu32 -o "$build/pe_cpu32.vvp" "$@" "$tb/tb_pe_cpu32.sv"
sim_pass "32-bit CPU" "$build/pe_cpu32.vvp"

# MEM_EN = 0, as in the Tiny Tapeout core: LD and ST trap, and the memory port stays idle.
set -- "$rtl/pe_pkg.sv" "$rtl/pe_alu_slice.sv" "$rtl/pe_nibble.sv" "$rtl/pe_instruction_memory_bank.sv" \
  "$rtl/pe_instruction_memory.sv" "$rtl/protocol_emulator.sv"
no_negedge "$@" "$tb/tb_pe_mem_off.sv"
lint protocol_emulator -GMEM_EN=0 "$@"
icarus -s tb_pe_mem_off -o "$build/pe_mem_off.vvp" "$@" "$tb/tb_pe_mem_off.sv"
sim_pass "memory-off core" "$build/pe_mem_off.vvp"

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

# The 32-bit CPU memory port: pe_cpu32 on the grid cache hierarchy and four wired bridges.
set -- "$rtl/pe_pkg.sv" "$rtl/pe_alu_slice.sv" "$rtl/pe_nibble.sv" "$rtl/pe_instruction_memory_bank.sv" \
  "$rtl/pe_instruction_memory.sv" "$rtl/protocol_emulator.sv" "$rtl/pe_cpu32.sv" \
  "$rtl/pe_cache.sv" "$rtl/pe_cache_bridge.sv" "$rtl/pe_cache_hier.sv"
no_negedge "$@" "$tb/tb_pe_mem.sv"
icarus -DFUNCTIONAL -s tb_pe_mem -o "$build/pe_mem.vvp" "$timeunit" \
  "$rtl/br_efpga.sv" "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_cache.sv" \
  "$rtl/br_sram_macro.sv" "$rtl/br_bridge.sv" "$@" "$tb/tb_pe_mem.sv" \
  "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "32-bit CPU memory port" "$build/pe_mem.vvp"

# The events runner on the same memory port, with the listing read from a file. The programs with
# LD or ST are checked against the Rust events in the example loop below.
no_negedge "$@" "$tb/tb_pe_mem_run.sv"
icarus -DFUNCTIONAL -s tb_pe_mem_run -o "$build/pe_mem_run.vvp" "$timeunit" \
  "$rtl/br_efpga.sv" "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_cache.sv" \
  "$rtl/br_sram_macro.sv" "$rtl/br_bridge.sv" "$@" "$tb/tb_pe_mem_run.sv" \
  "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"

# Two 32-bit CPUs chained by the brick link, as one 64-bit CPU. The self-check takes no plusargs.
set -- "$rtl/pe_pkg.sv" "$rtl/pe_alu_slice.sv" "$rtl/pe_nibble.sv" "$rtl/pe_instruction_memory_bank.sv" \
  "$rtl/pe_instruction_memory.sv" "$rtl/protocol_emulator.sv" "$rtl/pe_cpu32.sv"
no_negedge "$@" "$tb/tb_pe_link.sv"
icarus -s tb_pe_link -o "$build/pe_link.vvp" "$@" "$tb/tb_pe_link.sv"
sim_pass "two 32-bit CPUs as 64-bit CPU" "$build/pe_link.vvp"

# The Matriochki brick: one stand-alone brick, and two bricks chained as one 64-bit CPU, on the PDK
# macro model.
set -- "$rtl/br_efpga.sv" "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_cache.sv" \
  "$rtl/br_sram_macro.sv" "$rtl/br_bridge.sv" "$rtl/pe_pkg.sv" "$rtl/pe_alu_slice.sv" \
  "$rtl/pe_nibble.sv" "$rtl/pe_instruction_memory_bank.sv" "$rtl/pe_instruction_memory.sv" \
  "$rtl/protocol_emulator.sv" "$rtl/pe_cpu32.sv" "$rtl/pe_cache.sv" "$rtl/pe_cache_bridge.sv" \
  "$rtl/pe_cache_hier.sv" "$rtl/etpu.sv" "$rtl/etpu_port.sv" "$rtl/etpu_dual.sv" \
  "$rtl/br_etpu_grid.sv" "$rtl/br_brick.sv"
no_negedge "$@" "$tb/tb_br_brick.sv" "$tb/tb_brick_pair.sv"
lint br_brick "$@" "$sram_stub"
synth br_brick "$@" "$sram_stub"
icarus -DFUNCTIONAL -s tb_br_brick -o "$build/br_brick.vvp" "$timeunit" "$@" \
  "$tb/tb_br_brick.sv" "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "stand-alone brick" "$build/br_brick.vvp"
icarus -DFUNCTIONAL -s tb_brick_pair -o "$build/brick_pair.vvp" "$timeunit" "$@" \
  "$tb/tb_brick_pair.sv" "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "two bricks as 64-bit CPU" "$build/brick_pair.vvp"

# The Tiny Tapeout top: the brick behind the byte-wide loader, with its self-test.
no_negedge "$@" "$tt_src" "$tt_tb"
lint tt_um_protocol_emulator "$@" "$tt_src" "$sram_stub"
synth tt_um_protocol_emulator "$@" "$tt_src" "$sram_stub"
icarus -DFUNCTIONAL -s tb_tt_um_protocol_emulator -o "$build/tt.vvp" "$timeunit" "$@" \
  "$tt_src" "$tt_tb" "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "Tiny Tapeout self-test" "$build/tt.vvp" +SELFTEST

# eTPU and its SRAM operand port.
no_negedge "$rtl/etpu.sv" "$tb/tb_etpu.sv" "$rtl/etpu_port.sv" "$tb/tb_etpu_port.sv"
lint etpu "$rtl/etpu.sv"
lint etpu -GACC_W=8 "$rtl/etpu.sv"
lint etpu -GACC_W=24 "$rtl/etpu.sv"
synth etpu "$rtl/etpu.sv"
lint etpu_port "$rtl/etpu_port.sv"
synth etpu_port "$rtl/etpu_port.sv"
icarus -s tb_etpu_port -o "$build/etpu_port.vvp" \
  "$rtl/etpu_port.sv" "$rtl/etpu.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_sram.sv" "$tb/tb_etpu_port.sv"
sim_pass "eTPU operand port" "$build/etpu_port.vvp"

# Dual-port eTPU and the four-bridge eTPU grid.
set -- "$rtl/etpu.sv" "$rtl/etpu_port.sv" "$rtl/etpu_dual.sv"
no_negedge "$@" "$tb/tb_etpu_dual_width.sv"
lint etpu_dual "$@"
lint etpu_dual -GACC_W=24 "$@"
synth etpu_dual "$@"
icarus -s tb_etpu_dual_width -o "$build/etpu_dual_width.vvp" "$@" \
  "$tb/tb_etpu_dual_width.sv"
sim_pass "16-bit eTPU dual" "$build/etpu_dual_width.vvp"

set -- "$rtl/br_efpga.sv" "$rtl/br_efpga_client.sv" "$rtl/br_sram_arbiter.sv" "$rtl/br_cache.sv" \
  "$rtl/br_sram_macro.sv" "$rtl/br_bridge.sv" "$rtl/etpu.sv" "$rtl/etpu_port.sv" \
  "$rtl/etpu_dual.sv" "$rtl/br_etpu_grid.sv"
no_negedge "$@" "$tb/tb_br_etpu_grid.sv"
lint br_etpu_grid "$@" "$sram_stub"
lint br_etpu_grid -GACC_W=24 "$@" "$sram_stub"
synth br_etpu_grid "$@" "$sram_stub"
icarus -DFUNCTIONAL -s tb_br_etpu_grid -o "$build/br_etpu_grid.vvp" "$timeunit" "$@" \
  "$tb/tb_br_etpu_grid.sv" "$pdk/RM_IHPSG13_1P_64x16_c2.v" "$pdk/RM_IHPSG13_1P_core_behavioral.v"
sim_pass "eTPU grid" "$build/br_etpu_grid.vvp"
icarus -o "$etpu_build/tb.vvp" "$rtl/etpu.sv" "$tb/tb_etpu.sv"
icarus -Ptb_etpu.ACC_W=24 -o "$etpu_build/tb_acc24.vvp" "$rtl/etpu.sv" "$tb/tb_etpu.sv"
icarus -Ptb_etpu.ACC_W=8 -o "$etpu_build/tb_acc8.vvp" "$rtl/etpu.sv" "$tb/tb_etpu.sv"

clean cargo build -q --manifest-path "$root/Cargo.toml" -p protocol_emulator -p etpu

rust="$root/target/x86_64-unknown-linux-musl/debug/protocol_emulator"
runs=0
failed=0
event_programs=0
for hex in "$root"/examples/*.hex; do
  # $readmemh does not understand comments, so strip them and pad to the full IMEM.
  sed -e 's/#.*//' "$hex" | grep -v '^[[:space:]]*$' >"$tmp/prog.hex"
  words=$(wc -l <"$tmp/prog.hex")
  yes E000 | head -n $((64 - words)) >>"$tmp/prog.hex"
  mem=0
  if has_memory_op "$hex"; then
    mem=1
    event_programs=$((event_programs + 1))
  fi
  for pins in 00 02 A5 FF; do
    rc_rust=0
    "$rust" "$hex" "$cycles" "$pins" >"$tmp/rust.out" 2>"$tmp/rust.err" || rc_rust=$?
    rc32=0
    "$rust" --slices 8 "$hex" "$cycles" "$pins" >"$tmp/rust32.out" 2>"$tmp/rust32.err" || rc32=$?
    if [ "$mem" -eq 0 ]; then
      runs=$((runs + 1))
      vvp -n "$build/tb.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" \
        >"$tmp/sv.out" 2>"$tmp/sv.err"
      if ! trace_matches rust sv "$rc_rust"; then
        echo "MISMATCH: $(basename "$hex") pins=$pins (rust exit $rc_rust)"
        diff "$tmp/rust.out" "$tmp/sv.out" | head -n 10 || true
        diff "$tmp/rust.err" "$tmp/sv.err" | head -n 10 || true
        failed=$((failed + 1))
      fi

      runs=$((runs + 1))
      vvp -n "$build/pe_cpu32.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" \
        >"$tmp/cpu32.out" 2>"$tmp/cpu32.err"
      if ! trace_matches rust32 cpu32 "$rc32"; then
        echo "MISMATCH (32-bit CPU): $(basename "$hex") pins=$pins (rust --slices 8 exit $rc32)"
        diff "$tmp/rust32.out" "$tmp/cpu32.out" | head -n 10 || true
        diff "$tmp/rust32.err" "$tmp/cpu32.err" | head -n 10 || true
        failed=$((failed + 1))
      fi

      runs=$((runs + 1))
      vvp -n "$build/tt.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" \
        >"$tmp/tt.out" 2>"$tmp/tt.err"
      if ! cmp -s "$tmp/rust32.out" "$tmp/tt.out" || [ -s "$tmp/tt.err" ]; then
        echo "MISMATCH (Tiny Tapeout brick): $(basename "$hex") pins=$pins"
        diff "$tmp/rust32.out" "$tmp/tt.out" | head -n 10 || true
        head -n 10 "$tmp/tt.err"
        failed=$((failed + 1))
      fi
    else
      runs=$((runs + 1))
      rc_ev=0
      "$rust" --slices 8 --events "$hex" "$cycles" "$pins" >"$tmp/rust_ev.out" 2>"$tmp/rust_ev.err" ||
        rc_ev=$?
      vvp -n "$build/pe_mem_run.vvp" +HEX="$hex" +CYCLES="$cycles" +PINS="$pins" \
        >"$tmp/mem.out" 2>"$tmp/mem.err"
      if ! grep -qx PASS "$tmp/mem.out" || grep -Eiq 'warning|sorry' "$tmp/mem.out" "$tmp/mem.err"; then
        echo "FAILED (32-bit CPU events): $(basename "$hex") pins=$pins"
        head -n 10 "$tmp/mem.out"
        head -n 10 "$tmp/mem.err"
        failed=$((failed + 1))
      else
        sed -e '/^PASS$/d' "$tmp/mem.out" >"$tmp/mem_ev.out"
        cp "$tmp/mem.err" "$tmp/mem_ev.err"
        if ! trace_matches rust_ev mem_ev "$rc_ev"; then
          echo "MISMATCH (32-bit CPU events): $(basename "$hex") pins=$pins (rust --slices 8 --events exit $rc_ev)"
          diff "$tmp/rust_ev.out" "$tmp/mem_ev.out" | head -n 10 || true
          diff "$tmp/rust_ev.err" "$tmp/mem_ev.err" | head -n 10 || true
          failed=$((failed + 1))
        fi
      fi

      runs=$((runs + 1))
      vvp -n "$build/tt.vvp" +HEX="$tmp/prog.hex" +CYCLES="$cycles" +PINS="$pins" \
        >"$tmp/tt.out" 2>"$tmp/tt.err"
      if [ -s "$tmp/tt.err" ]; then
        echo "FAILED (Tiny Tapeout brick, LD/ST program): $(basename "$hex") pins=$pins"
        head -n 10 "$tmp/tt.err"
        failed=$((failed + 1))
      fi
    fi
  done
done

# etpu_vectors WIDTH VVP OPS...: runs each operation file through the Rust model at ACC_W = WIDTH,
# and checks {valid, data} from the RTL simulation VVP against it on every clock.
etpu_vectors() {
  width=$1
  vvp_file=$2
  shift 2
  for ops in "$@"; do
    name=$(basename "$ops" .ops)
    dir="$tmp/etpu_${width}_$name"
    "$etpu_rust" "$ops" --acc-width "$width" --hex "$dir" >/dev/null
    runs=$((runs + 1))
    if ! vvp -n "$vvp_file" +OPS="$dir/ops.hex" +EXPECTED="$dir/expected.hex" \
      >"$tmp/etpu.log" 2>&1 ||
      grep -Eiq 'warning|sorry' "$tmp/etpu.log" || ! grep -qx PASS "$tmp/etpu.log"; then
      echo "MISMATCH: eTPU RTL on $name.ops at ACC_W=$width"
      head -n 10 "$tmp/etpu.log"
      failed=$((failed + 1))
    fi
  done
}

# The eTPU runs each operation file through the Rust model and checks {valid, data} every clock.
etpu_rust="$root/target/x86_64-unknown-linux-musl/debug/etpu"
etpu_vectors 32 "$etpu_build/tb.vvp" "$root"/crates/etpu/tests/vectors/*.ops
etpu_vectors 24 "$etpu_build/tb_acc24.vvp" "$root"/crates/etpu/tests/vectors/acc24/*.ops
etpu_vectors 8 "$etpu_build/tb_acc8.vvp" "$root"/crates/etpu/tests/vectors/*.ops

if [ "$failed" -ne 0 ]; then
  echo "$failed mismatches in $runs runs"
  exit 1
fi
echo "lint, synthesis and simulation warning-free; all $runs core, 32-bit CPU, brick, wrapper and eTPU runs match Rust ($cycles cycles; $event_programs programs with LD/ST compared by events)"
