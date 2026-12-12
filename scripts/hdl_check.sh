#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Checks the Veryl and Spade designs by compiling each to SystemVerilog and linting the output.
#
# Every tool warning is an error: Verilator (-Wall) exits nonzero on a warning, and the output of
# veryl and spade must not contain "warning" (case-insensitive).
#
# 1. Veryl: `veryl build` in veryl/ writes one .sv per module to veryl/sv/ and lists them in
#    veryl/protocol_emulator.f. Each module is linted as the top, with every listed file.
# 2. Spade: `spade` compiles every spade/src/*.spade (one flat namespace, so they need no `mod`
#    or `use` between them) with the standard library into one file. The modules are split into
#    one file each, named after the module, so each entity of spade/src is linted as the top and
#    Verilator loads only the modules it instantiates (-y).
# 3. A grep for negedge on both outputs.
#
# A design with no sources yet is skipped. Scratch files go to target/tmp.
#
# Usage: scripts/hdl_check.sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
(cd "$root" && cargo xtask lint-stubs)
pdk_stub="$root/target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv"
mkdir -p "$root/target/tmp"
tmp=$(mktemp -d "$root/target/tmp/hdl_check.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
checked=0

# Runs a command; fails, showing its output, if it exits nonzero or prints a warning.
clean() {
  if ! "$@" >"$tmp/tool.log" 2>&1 || grep -iq warning "$tmp/tool.log"; then
    cat "$tmp/tool.log"
    echo "failed or warned: $*"
    exit 1
  fi
}

no_negedge() {
  name=$1
  shift
  if grep -n negedge "$@"; then
    echo "negedge found in $name output: all state changes must be on posedge clk"
    exit 1
  fi
}

if ls "$root"/veryl/src/*.veryl >/dev/null 2>&1; then
  (cd "$root/veryl" && clean veryl build)
  filelist="$root/veryl/protocol_emulator.f"
  # One absolute path per line.
  while IFS= read -r file; do
    set -- "$@" "$file"
  done <"$filelist"
  no_negedge Veryl "$@"
  # The PDK macro is the one module outside the sources (Veryl's $sv:: instance), so it is linted
  # against the generated lint stub.
  for file in "$@"; do
    if grep -q '^module ' "$file"; then
      clean verilator --lint-only -Wall --top-module "$(basename "$file" .sv)" "$@" "$pdk_stub"
    fi
  done
  checked=$((checked + 1))
else
  echo "skipped Veryl: no sources in veryl/src"
fi

if ls "$root"/spade/src/*.spade >/dev/null 2>&1; then
  clean spade -o "$tmp/spade.sv" "$root"/spade/src/*.spade
  no_negedge Spade "$tmp/spade.sv"
  mkdir -p "$tmp/spade"
  # Each module gets the shared preamble (the COCOTB_CODE macro) before its first module, and
  # ends with a newline. Escaped names (`module \std::cdc::sync2[1951]  (`) lose the backslash.
  awk -v dir="$tmp/spade" '
    /^module / {
      name = $2
      sub(/^\\/, "", name)
      file = dir "/" name ".sv"
      printf "%s", preamble >file
      seen = 1
    }
    !seen { preamble = preamble $0 "\n" }
    file != "" { print >file }
    /^endmodule/ { close(file); file = "" }
  ' "$tmp/spade.sv"
  sed -n 's/^entity \([A-Za-z0-9_]*\).*/\1/p' "$root"/spade/src/*.spade >"$tmp/entities"
  while IFS= read -r entity; do
    clean verilator --lint-only -Wall --top-module "$entity" -y "$tmp/spade" \
      "$tmp/spade/$entity.sv"
  done <"$tmp/entities"
  checked=$((checked + 1))
else
  echo "skipped Spade: no sources in spade/src"
fi

if [ "$checked" -eq 0 ]; then
  echo "no HDL sources yet: nothing checked"
  exit 0
fi
echo "Veryl and Spade compile and lint warning-free ($checked design(s) checked)"
