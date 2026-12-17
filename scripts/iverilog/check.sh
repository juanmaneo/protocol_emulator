#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
set -eu

fail() {
  printf 'Icarus check: %s\n' "$*" >&2
  exit 1
}

[ "$#" -eq 2 ] || fail 'usage: sh check.sh ABSOLUTE_PREFIX NEW_ABSOLUTE_OUTPUT_DIR'
prefix=$1
out=$2
case "$prefix" in /*) ;; *) fail 'prefix must be absolute' ;; esac
case "$out" in /*) ;; *) fail 'output directory must be absolute' ;; esac
tool_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=scripts/iverilog/pins.sh
. "$tool_dir/pins.sh"
fixtures=$tool_dir/tests/fixtures
mkdir -- "$out"
PATH=$prefix/bin:$PATH
export PATH
for binary in iverilog vvp iverilog-vpi; do
  [ -x "$prefix/bin/$binary" ] || fail "missing installed tool: $binary"
done
for backend in ivl ivlpp vvp.tgt system.vpi; do
  [ -f "$prefix/lib/ivl/$backend" ] || fail "missing installed backend: $backend"
done
iverilog -V >"$out/compiler-version.log" 2>&1
vvp -V >"$out/runtime-version.log" 2>&1
grep -Fx "Icarus Verilog version 13.0 (stable) ($IVERILOG_VERSION)" \
  "$out/compiler-version.log" || fail 'compiler version is not the pinned backport'
grep -Fx "Icarus Verilog runtime version 13.0 (stable) ($IVERILOG_VERSION)" \
  "$out/runtime-version.log" || fail 'runtime version is not the pinned backport'

for fixture in br_gh1730 variable_input_conformance net_input_coercion vpi_probe; do
  extension=sv
  [ "$fixture" != br_gh1730 ] || extension=v
  iverilog -g2012 -Wall -s test -o "$out/$fixture.vvp" \
    "$fixtures/$fixture.$extension" >"$out/$fixture-compile.log" 2>&1 ||
    fail "compile failed: $fixture (see $out/$fixture-compile.log)"
  if [ "$fixture" = net_input_coercion ]; then
    # This test MUST retain the real net warning, and must not gain other diagnostics.
    printf '%s\n' "$fixtures/net_input_coercion.sv:12: warning: input port a is coerced to inout." \
      >"$out/expected-net-warning.log"
    diff -u "$out/expected-net-warning.log" "$out/$fixture-compile.log" ||
      fail 'genuine net coercion diagnostic changed'
  else
    [ ! -s "$out/$fixture-compile.log" ] || fail "compiler diagnostics: $fixture"
  fi
done

for fixture in br_gh1730 variable_input_conformance net_input_coercion; do
  vvp -n "$out/$fixture.vvp" >"$out/$fixture-sim.log" 2>&1 ||
    fail "simulation failed: $fixture (see $out/$fixture-sim.log)"
  case "$fixture" in
  br_gh1730) expected=PASSED ;;
  variable_input_conformance) expected='PASS variable inputs: 40 four-state/signed/two-state/old-state checks' ;;
  net_input_coercion) expected="PASS: genuine net input coercion retained" ;;
  esac
  printf '%s\n' "$expected" >"$out/expected-sim.log"
  # Icarus 13 reports explicit $finish calls; require the exact fixture footer too.
  case "$fixture" in
  variable_input_conformance)
    printf "%s:70: \$finish called at 24000 (1ps)\n" \
      "$fixtures/$fixture.sv" >>"$out/expected-sim.log"
    ;;
  net_input_coercion)
    printf "%s:17: \$finish called at 1000 (1ps)\n" \
      "$fixtures/$fixture.sv" >>"$out/expected-sim.log"
    ;;
  esac
  diff -u "$out/expected-sim.log" "$out/$fixture-sim.log" || fail "simulation mismatch: $fixture"
done

cd -- "$out"
iverilog-vpi --name=probe "$fixtures/vpi_probe.c" >vpi-build.log 2>&1 ||
  fail "VPI build failed (see $out/vpi-build.log)"
# Match diagnostic tags, not words that may appear in an echoed checkout path.
if grep -Ei '(^|: )(warning|sorry|error):' vpi-build.log; then
  fail 'VPI build diagnostics'
fi
vvp -n -M "$out" -m probe "$out/vpi_probe.vvp" >vpi-sim.log 2>&1 ||
  fail "VPI simulation failed (see $out/vpi-sim.log)"
printf 'PASS: installed VPI loaded\n' >expected-vpi.log
diff -u expected-vpi.log vpi-sim.log || fail 'VPI module did not execute'
printf 'PASS: paired Icarus backport, four-state inputs, net coercion and VPI\n'
