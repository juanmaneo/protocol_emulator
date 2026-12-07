#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Checks the SystemVerilog core and the Tiny Tapeout wrapper against the Rust model.
#
# 0. No negedge in rtl/, tb/ or tiny_tapeout/: every state change is on the rising edge of clk.
# 1. Verilator lint (-Wall) and a Yosys synthesis with `check -assert`, for the core, the
#    wrapper, the bridge (eFPGA, SRAM arbiter and macro), the arbiter, the bridge cache, the
#    eTPU and its SRAM operand port.
# 1b. Icarus simulation of rtl/etpu.sv on each crates/etpu/tests/vectors/*.ops, cycle for cycle
#    against the Rust model's `--hex` output.
# 2. Icarus Verilog simulation of every examples/*.hex with several pin inputs. stdout and
#    stderr must match the Rust CLI exactly, and the exit status must be 1 exactly when
#    the Rust CLI reports a trap. (vvp always exits 0, so the status is derived from stderr.)
# 3. The same runs through the Tiny Tapeout wrapper, which loads the program through its
#    two-cycle byte loader. Its stdout (pc and pins) must match the Rust CLI stdout.
#
# Usage: scripts/sv_check.sh [cycles]   (default 200)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cycles=${1:-200}
build="$root/target/sv"
rtl="$root/rtl/pe_pkg.sv $root/rtl/pe_alu_slice.sv $root/rtl/pe_instruction_memory_bank.sv $root/rtl/pe_instruction_memory.sv $root/rtl/protocol_emulator.sv"
tt_src="$root/tiny_tapeout/src/tt_um_protocol_emulator.sv"
tt_tb="$root/tiny_tapeout/test/tb_tt_um_protocol_emulator.sv"
mkdir -p "$build" "$root/target/tmp"
tmp=$(mktemp -d "$root/target/tmp/sv_check.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

bridge_rtl="$root/rtl/br_efpga.sv $root/rtl/br_sram.sv"
bridge_tb="$root/tb/tb_bridge.sv"
arbiter_rtl="${root}/rtl/br_sram_arbiter.sv"
arbiter_tb="${root}/tb/tb_br_sram_arbiter.sv"
sram_macro_tb="$root/tb/tb_br_sram_macro.sv"
sram_macro_pdk="$root/target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog"
br_bridge_rtl="$root/rtl/br_efpga.sv ${arbiter_rtl} $root/rtl/br_sram_macro.sv $root/rtl/br_bridge.sv"
br_bridge_tb="$root/tb/tb_br_bridge.sv"
cache_rtl="$root/rtl/br_cache.sv"
cache_tb="$root/tb/tb_br_cache.sv"
etpu_port_rtl="$root/rtl/etpu_port.sv"
etpu_port_tb="$root/tb/tb_etpu_port.sv"

etpu_rtl="$root/rtl/etpu.sv"
etpu_tb="$root/tb/tb_etpu.sv"
timescale="$root/scripts/timescale.f"

if grep -n 'negedge' $rtl $tt_src $bridge_rtl "${arbiter_rtl}" "$root/tb/tb_protocol_emulator.sv" "$bridge_tb" "${arbiter_tb}" "$tt_tb" "$sram_macro_tb" "$etpu_rtl" "$etpu_tb" \
  $br_bridge_rtl "$br_bridge_tb" "$cache_rtl" "$cache_tb" "$etpu_port_rtl" "$etpu_port_tb"; then
  echo "negedge found: all state changes must be on posedge clk"
  exit 1
fi

verilator --lint-only -Wall --top-module protocol_emulator $rtl
verilator --lint-only -Wall --top-module tt_um_protocol_emulator $rtl $tt_src
verilator --lint-only -Wall --top-module br_efpga $root/rtl/br_efpga.sv
verilator --lint-only -Wall --top-module br_sram $root/rtl/br_sram.sv
verilator --lint-only -Wall --top-module br_sram_arbiter "${arbiter_rtl}"
verilator --lint-only -Wall --top-module br_bridge $br_bridge_rtl $root/scripts/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv
verilator --lint-only -Wall --top-module br_sram_macro $root/rtl/br_sram_macro.sv $root/scripts/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv
(cd "$tmp" && yosys -q -p "read_verilog -sv $rtl; synth -top protocol_emulator; check -assert")
(cd "$tmp" && yosys -q -p "read_verilog -sv $rtl $tt_src; synth -top tt_um_protocol_emulator; check -assert")
(cd "$tmp" && yosys -q -p "read_verilog -sv $bridge_rtl; synth -top br_efpga -flatten; check -assert")
(cd "$tmp" && yosys -q -p "read_verilog -sv ${arbiter_rtl}; synth -top br_sram_arbiter; check -assert")
(cd "$tmp" && yosys -q -p "read_verilog -sv $br_bridge_rtl $root/scripts/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv; hierarchy -check -top br_bridge; synth -top br_bridge; check -assert")
verilator --lint-only -Wall --top-module br_cache "$cache_rtl"
(cd "$tmp" && yosys -q -p "read_verilog -sv $cache_rtl; synth -top br_cache; check -assert")
verilator --lint-only -Wall --top-module etpu "$etpu_rtl"
(cd "$tmp" && yosys -q -p "read_verilog -sv $etpu_rtl; synth -top etpu; check -assert")
verilator --lint-only -Wall --top-module etpu_port "$etpu_port_rtl"
(cd "$tmp" && yosys -q -p "read_verilog -sv $etpu_port_rtl; synth -top etpu_port; check -assert")

cargo build -q --manifest-path "$root/Cargo.toml" -p protocol_emulator -p etpu
iverilog -g2012 -Wall -c "$timescale" -o "$build/tb.vvp" $rtl "$root/tb/tb_protocol_emulator.sv"
iverilog -g2012 -Wall -c "$timescale" -o "$build/tt.vvp" $rtl $tt_src "$tt_tb"
iverilog -g2012 -Wall -c "$timescale" -o "$build/bridge.vvp" $bridge_rtl "$bridge_tb"
if ! vvp -n "$build/bridge.vvp" | grep -qx PASS; then
  echo "bridge testbench failed"
  exit 1
fi
iverilog -g2012 -Wall -c "$timescale" -s tb_br_sram_arbiter -o "${build}/br_sram_arbiter.vvp" \
  "${arbiter_rtl}" "${root}/rtl/br_sram.sv" "${arbiter_tb}"
vvp -n "${build}/br_sram_arbiter.vvp" >"${tmp}/br_sram_arbiter.log"
if ! grep -qx PASS "${tmp}/br_sram_arbiter.log"; then
  cat "${tmp}/br_sram_arbiter.log"
  printf '%s\n' "SRAM arbiter testbench failed"
  exit 1
fi
# The macro's behavioural core is the PDK's own model. It needs target/pdk (scripts/tt_precheck.sh).
iverilog -g2012 -Wall -c "$timescale" -DFUNCTIONAL -o "$build/sram_macro.vvp" $root/rtl/br_sram.sv $root/rtl/br_sram_macro.sv "$sram_macro_tb" \
  "$sram_macro_pdk/RM_IHPSG13_1P_64x16_c2.v" "$sram_macro_pdk/RM_IHPSG13_1P_core_behavioral.v"
if ! vvp -n "$build/sram_macro.vvp" | grep -qx PASS; then
  echo "SRAM macro wrapper testbench failed"
  exit 1
fi
# The wired bridge: eFPGA plus four arbiter clients on the PDK macro model.
iverilog -g2012 -Wall -c "$timescale" -DFUNCTIONAL -s tb_br_bridge -o "$build/br_bridge.vvp" $br_bridge_rtl \
  "$br_bridge_tb" "$sram_macro_pdk/RM_IHPSG13_1P_64x16_c2.v" "$sram_macro_pdk/RM_IHPSG13_1P_core_behavioral.v"
if ! vvp -n "$build/br_bridge.vvp" | grep -qx PASS; then
  echo "wired bridge testbench failed"
  exit 1
fi
iverilog -g2012 -Wall -c "$timescale" -s tb_br_cache -o "$build/br_cache.vvp" \
  "$cache_rtl" "${arbiter_rtl}" "$root/rtl/br_sram.sv" "$cache_tb"
if ! vvp -n "$build/br_cache.vvp" | grep -qx PASS; then
  echo "bridge cache testbench failed"
  exit 1
fi
iverilog -g2012 -Wall -c "$timescale" -s tb_etpu_port -o "$build/etpu_port.vvp" \
  "$etpu_port_rtl" "$etpu_rtl" "${arbiter_rtl}" "$root/rtl/br_sram.sv" "$etpu_port_tb"
if ! vvp -n "$build/etpu_port.vvp" | grep -qx PASS; then
  echo "eTPU operand port testbench failed"
  exit 1
fi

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
    if ! cmp -s "$tmp/rust.out" "$tmp/tt.out"; then
      echo "MISMATCH (Tiny Tapeout wrapper): $(basename "$hex") pins=$pins"
      diff "$tmp/rust.out" "$tmp/tt.out" | head -n 10 || true
      failed=$((failed + 1))
    fi
  done
done

# The eTPU runs each operation file through the Rust model and checks {valid, data} every clock.
etpu_build="$root/target/etpu"
etpu_rust="$root/target/x86_64-unknown-linux-musl/debug/etpu"
iverilog -g2012 -Wall -c "$timescale" -o "$etpu_build/tb.vvp" "$etpu_rtl" "$etpu_tb"
for ops in "$root"/crates/etpu/tests/vectors/*.ops; do
  name=$(basename "$ops" .ops)
  rm -rf "$tmp/etpu_$name"
  "$etpu_rust" "$ops" --hex "$tmp/etpu_$name" >/dev/null
  runs=$((runs + 1))
  if ! vvp -n "$etpu_build/tb.vvp" +OPS="$tmp/etpu_$name/ops.hex" +EXPECTED="$tmp/etpu_$name/expected.hex" \
    2>/dev/null | grep -qx PASS; then
    echo "MISMATCH: eTPU RTL on $name.ops"
    failed=$((failed + 1))
  fi
done

if [ "$failed" -ne 0 ]; then
  echo "$failed mismatches in $runs runs"
  exit 1
fi
echo "lint and synthesis clean; all $runs core and wrapper runs identical to Rust ($cycles cycles)"
