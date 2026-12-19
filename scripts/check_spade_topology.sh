#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Opt-in focused production-chain matrix; defaults to the native script's 1,2,3.
set -eu
root=$(CDPATH='' cd -P "$(dirname "$0")/.." && pwd)
case "${SPADE:-}" in /*) ;; */*) export SPADE="$PWD/$SPADE" ;; esac
build_dir=${DUNE_BUILD_DIR:-"$root/target/dune/ocaml"}
case "$build_dir" in /*) ;; *) build_dir="$PWD/$build_dir" ;; esac
(cd "$root/ocaml" && dune build --build-dir "$build_dir" ./transpiler)
export PYTHONPYCACHEPREFIX="$root/target/pycache"
(cd "$root" && python3 -B -m unittest spade.test.test_check_topology -v)
exec python3 "$root/spade/test/check_topology.py" \
  --transpiler "$build_dir/default/transpiler/bin/main.exe" "$@"
