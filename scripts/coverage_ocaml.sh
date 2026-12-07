#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Gates the OCaml models on 100% coverage of every file (the software model, the Hardcaml
# netlist and their executables), using bisect_ppx. The rules and the excluded expressions
# are in docs/verification.md.
#
# Run it inside the dev container (dune, bisect_ppx and bisect-ppx-report are installed there).
# Usage: scripts/coverage_ocaml.sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root/ocaml"
mkdir -p "$root/target/tmp"
tmp=$(mktemp -d "$root/target/tmp/coverage_ocaml.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
# Instrumented builds get their own directory and no dune cache, so they never reach
# target/ocaml. Dune does not track BISECT_ENABLE.
export DUNE_BUILD_DIR="$root/target/ocaml-coverage"
export DUNE_CACHE=disabled
# Coverage files are written by the test runs under default/, so every directory is searched.
# ports.ml holds only the records ppx_hardcaml derives code from, so it is built without bisect.
set -- --expect=src/ --expect=bin/ --expect=hardcaml/src/ --expect=hardcaml/bin/ \
  --do-not-expect=hardcaml/src/ports.ml

dune clean
BISECT_ENABLE=yes dune test --force

summary=$(bisect-ppx-report summary --per-file --coverage-path "$DUNE_BUILD_DIR/default" "$@")
echo "$summary"
echo "$summary" | awk '
  /%/ { lines++; if ($1 != "100.00") bad = 1 }
  END { if (lines < 2 || bad) { print "OCaml coverage below 100%" > "/dev/stderr"; exit 1 } }'

bisect-ppx-report html --coverage-path "$DUNE_BUILD_DIR/default" --source-path . \
  "$@" -o "$tmp/html"
if grep -rq --include='*.html' 'data-count="0"' "$tmp/html"; then
  echo "OCaml coverage: points with a zero count:" >&2
  grep -rn --include='*.html' 'data-count="0"' "$tmp/html" >&2
  exit 1
fi
echo "OCaml coverage: 100% of files, lines and branches"
