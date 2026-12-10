#!/bin/sh
set -eu

readonly SCRIPT_NAME=test_spade_alu.sh

report_error() {
  printf '%s: %s\n' "${SCRIPT_NAME}" "$1" >&2
}

require_tool() {
  if ! command -v "$1" >/dev/null; then
    report_error "required tool '$1' was not found"
    return 1
  fi
}

run_checks() (
  cd "${repository_root}" || {
    report_error "could not enter repository root"
    exit 1
  }

  mkdir -p target/spade-alu

  cd ocaml || {
    report_error "could not enter the OCaml transpiler directory"
    exit 1
  }
  dune build ./transpiler
  dune test ./transpiler
  dune exec ./transpiler/bin/main.exe -- spade ../spade/src \
    ../rtl/pe_pkg.sv ../rtl/pe_alu_slice.sv

  cd "${repository_root}" || {
    report_error "could not return to repository root"
    exit 1
  }
  spade -o target/spade-alu/pe_alu_slice.v \
    spade/src/pe_alu_slice.spade
  # The Spade output also defines pe_carry_hop, so the reference renames it too.
  sed -e 's/^module pe_alu_slice (/module sv_pe_alu_slice (/' \
    -e 's/\bpe_carry_hop\b/sv_pe_carry_hop/g' \
    rtl/pe_alu_slice.sv >target/spade-alu/pe_alu_slice_original.sv
  if ! grep -Fq 'module sv_pe_alu_slice (' \
    target/spade-alu/pe_alu_slice_original.sv; then
    report_error "could not rename the reference ALU module"
    exit 1
  fi
  iverilog -g2012 -Wall -c scripts/timescale.f -s tb -o target/spade-alu/alu.vvp \
    rtl/pe_pkg.sv \
    target/spade-alu/pe_alu_slice_original.sv \
    target/spade-alu/pe_alu_slice.v \
    spade/test/tb_alu.sv
  vvp target/spade-alu/alu.vvp
)

main() {
  for required_tool in dune spade sed grep iverilog vvp dirname; do
    require_tool "${required_tool}"
  done

  script_path=$0
  case "${script_path}" in
  /*) ;;
  *) script_path=${PWD}/${script_path} ;;
  esac
  script_directory=$(dirname "${script_path}")
  cd "${script_directory}/.." || {
    report_error "could not resolve the repository root"
    return 1
  }
  repository_root=${PWD}

  run_checks
}

main "$@"
