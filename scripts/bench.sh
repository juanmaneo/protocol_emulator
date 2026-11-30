#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Benchmarks the Rust and OCaml software models on the same program with hyperfine.
#
# Both are built optimised and without coverage instrumentation (the OCaml build sets no
# BISECT_ENABLE and bypasses the dune cache). hyperfine runs the binaries without a shell
# and discards their stdout, so the numbers measure the models, not the terminal.
#
# Usage: scripts/bench.sh [cycles]   (default 5000000). Writes docs/benchmark.md.
# Run it inside the dev container.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cycles=${1:-5000000}
program="$root/examples/toggle.hex"
rust="$root/target/x86_64-unknown-linux-musl/release/protocol_emulator"
export DUNE_BUILD_DIR="$root/target/ocaml"
ocaml="$DUNE_BUILD_DIR/default/bin/main.exe"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cargo build -q --release --manifest-path "$root/Cargo.toml"
(cd "$root/ocaml" && dune clean && DUNE_CACHE=disabled dune build --profile release ./bin/main.exe)

hyperfine --warmup 2 --runs 10 --shell=none \
  --export-markdown "$tmp/table.md" \
  "$rust $program $cycles" \
  "$ocaml $program $cycles"

cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -n 1)
load=$(cut -d ' ' -f 1-3 /proc/loadavg)
{
  echo "# Software model benchmark"
  echo
  echo "Written by scripts/bench.sh. Re-run the script rather than editing this file."
  echo
  echo "Program: \`examples/toggle.hex\`, $cycles cycles, trace to \`/dev/null\`."
  echo "Machine: $cpu, $(nproc) threads, $(uname -sm). Load average at start: $load."
  echo "Rust: \`cargo build --release\`. OCaml: \`dune build --profile release\` (ocamlopt, native)."
  echo
  cat "$tmp/table.md"
} > "$root/docs/benchmark.md"
echo "wrote docs/benchmark.md"
