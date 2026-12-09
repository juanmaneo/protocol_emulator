#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Runs the four emulators on every examples/*.hex with several pin inputs and checks that
# stdout, stderr and the exit status are identical. Rust is the reference; the OCaml software
# model, the Hardcaml netlist and the SystemC model are compared with it.
#
# A program with LD or ST is not run here. Only the Rust model has the memory port, and the cycle
# count of a memory access differs there (the cache stalls the CPU), so sv_check.sh compares the
# events of those programs instead.
#
# Run it inside the dev container, which has the Hardcaml and SystemC toolchains.
# Usage: scripts/diff_traces.sh [cycles]   (default 200)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cycles=${1:-200}
# Scratch stays under target/, as in sv_check.sh; nothing there is deleted.
mkdir -p "$root/target/tmp"
tmp=$(mktemp -d "$root/target/tmp/diff_traces.XXXXXX")
export DUNE_BUILD_DIR="$root/target/ocaml"

cargo build -q --manifest-path "$root/Cargo.toml"
# Plain build: dune does not track BISECT_ENABLE, so a leftover instrumented build must go.
(cd "$root/ocaml" && dune clean && DUNE_CACHE=disabled dune build ./bin/main.exe ./hardcaml/bin/hardcaml_emulator.exe)
# A SystemC binary keeps the RUNPATH of the install it was linked against, so always relink.
make -C "$root/systemc" clean all >/dev/null

rust="$root/target/x86_64-unknown-linux-musl/debug/protocol_emulator"
ocaml="$DUNE_BUILD_DIR/default/bin/main.exe"
hardcaml="$DUNE_BUILD_DIR/default/hardcaml/bin/hardcaml_emulator.exe"
systemc="$root/target/systemc/pe_cli"

# Runs one emulator and keeps its stdout, stderr and exit status under $tmp/<name>.*
run_model() {
  name=$1
  exe=$2
  hex=$3
  pins=$4
  rc=0
  "$exe" "$hex" "$cycles" "$pins" >"$tmp/$name.out" 2>"$tmp/$name.err" || rc=$?
  echo "$rc" >"$tmp/$name.rc"
}

# has_memory_op HEX: true if the listing holds an LD or ST (bit 15 set, bits 14:12 = 111).
has_memory_op() {
  for w in $(sed -e 's/#.*//' "$1"); do
    if [ $(( (0x$w >> 15) & 1 )) -eq 1 ] && [ $(( (0x$w >> 12) & 7 )) -eq 7 ]; then
      return 0
    fi
  done
  return 1
}

runs=0
failed=0
skipped=0
for hex in "$root"/examples/*.hex; do
  if has_memory_op "$hex"; then
    skipped=$((skipped + 1))
    continue
  fi
  for pins in 00 02 A5 FF; do
    runs=$((runs + 1))
    run_model rust "$rust" "$hex" "$pins"
    run_model ocaml "$ocaml" "$hex" "$pins"
    run_model hardcaml "$hardcaml" "$hex" "$pins"
    run_model systemc "$systemc" "$hex" "$pins"
    for model in ocaml hardcaml systemc; do
      if ! cmp -s "$tmp/rust.out" "$tmp/$model.out" ||
        ! cmp -s "$tmp/rust.err" "$tmp/$model.err" ||
        ! cmp -s "$tmp/rust.rc" "$tmp/$model.rc"; then
        echo "MISMATCH: $model vs rust on $(basename "$hex") pins=$pins"
        diff "$tmp/rust.out" "$tmp/$model.out" | head -n 10 || true
        diff "$tmp/rust.err" "$tmp/$model.err" | head -n 10 || true
        failed=$((failed + 1))
      fi
    done
  done
done

if [ "$failed" -ne 0 ]; then
  echo "$failed of $((runs * 3)) model comparisons differ"
  exit 1
fi
echo "all $runs runs identical across 4 models ($cycles cycles); $skipped programs with LD/ST not run (no memory port in OCaml, Hardcaml or SystemC)"
