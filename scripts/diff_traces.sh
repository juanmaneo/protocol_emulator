#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Runs the four emulators on every examples/*.hex with several pin inputs and checks that
# stdout, stderr and the exit status are identical. Rust is the reference; the OCaml software
# model, the Hardcaml netlist and the SystemC model are compared with it.
#
# Run it inside the dev container, which has the Hardcaml and SystemC toolchains.
# Usage: scripts/diff_traces.sh [cycles]   (default 200)
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cycles=${1:-200}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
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

runs=0
failed=0
for hex in "$root"/examples/*.hex; do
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
echo "all $runs runs identical across 4 models ($cycles cycles)"
