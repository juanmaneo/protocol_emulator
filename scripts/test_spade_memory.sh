#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Regenerate and co-simulate the supported leaf memories, not the full brick.
# Requires OCaml/Dune, Spade 0.21, Icarus and standard POSIX utilities; see spade/test/README.md.
set -eu

readonly SCRIPT_NAME=test_spade_memory.sh

report_error() {
  printf '%s: %s\n' "${SCRIPT_NAME}" "$1" >&2
}

require_tool() {
  if ! command -v "$1" >/dev/null; then
    report_error "required tool '$1' was not found"
    return 1
  fi
}

# Some HDL tools exit successfully after a diagnostic. Check both streams as well as status.
# A subshell keeps helper variables from overwriting the caller's case/seed/log names.
clean() (
  log=$1
  shift
  if ! "$@" >"${log}" 2>&1; then
    cat "${log}"
    report_error "command failed: $* (log: ${log})"
    exit 1
  fi
  cat "${log}"
  if grep -Eiq '(^|[^[:alnum:]_])(warnings?|errors?|fatal|sorry)([^[:alnum:]_]|$)' "${log}"; then
    report_error "tool diagnostic in ${log}"
    exit 1
  fi
)

sim_pass() (
  log=$1
  expected=$2
  shift 2
  clean "${log}" vvp -N "$@"
  if ! grep -Fxq "${expected}" "${log}"; then
    report_error "missing '${expected}' in ${log}"
    exit 1
  fi
)

check_sram() (
  words=$1
  width=$2
  case_dir=${artifacts}/sram_${words}_${width}
  mkdir -p "${case_dir}"
  if [ "${words}:${width}" = 64:16 ]; then
    generated=${repository_root}/spade/src/br_sram.spade
  else
    # Spade specializes defaults, not instance overrides. Alter only defaults in a scratch RTL
    # copy; the reference below is independently parameterized from the untouched original RTL.
    sed -e "s/parameter int WORDS = [0-9][0-9]*/parameter int WORDS = ${words}/" \
        -e "s/parameter int WIDTH = [0-9][0-9]*/parameter int WIDTH = ${width}/" \
        rtl/br_sram.sv >"${case_dir}/br_sram.sv"
    grep -Eq "parameter int WORDS = ${words}," "${case_dir}/br_sram.sv"
    grep -Eq "parameter int WIDTH = ${width}$" "${case_dir}/br_sram.sv"
    clean "${case_dir}/transpile.log" "${transpiler}" spade "${case_dir}" "${case_dir}/br_sram.sv"
    generated=${case_dir}/br_sram.spade
  fi
  rm -f "${case_dir}/dut.v" "${case_dir}/test.vvp"
  clean "${case_dir}/spade.log" "${spade}" --no-color -o "${case_dir}/dut.v" "${generated}"
  clean "${case_dir}/iverilog.log" iverilog -g2012 -Wall -c scripts/timescale.f \
    -s tb_spade_sram "-Ptb_spade_sram.WORDS=${words}" "-Ptb_spade_sram.WIDTH=${width}" \
    -o "${case_dir}/test.vvp" "${artifacts}/sv_br_sram.sv" "${case_dir}/dut.v" spade/test/tb_sram.sv
  for seed in 1 42 999; do
    sim_pass "${case_dir}/seed_${seed}.log" "PASS: Spade SRAM WORDS=${words} WIDTH=${width} seed=${seed}" \
      "${case_dir}/test.vvp" "+seed=${seed}" +cycles=20000
  done
)

check_imem() (
  words=$1
  case_dir=${artifacts}/imem_${words}
  mkdir -p "${case_dir}"
  if [ "${words}" = 8 ]; then
    generated=${repository_root}/spade/src/pe_instruction_memory_bank.spade
  else
    sed "s/parameter int WORDS = [0-9][0-9]*/parameter int WORDS = ${words}/" \
      rtl/pe_instruction_memory_bank.sv >"${case_dir}/pe_instruction_memory_bank.sv"
    grep -Eq "parameter int WORDS = ${words}$" "${case_dir}/pe_instruction_memory_bank.sv"
    clean "${case_dir}/transpile.log" "${transpiler}" spade "${case_dir}" \
      "${case_dir}/pe_instruction_memory_bank.sv"
    generated=${case_dir}/pe_instruction_memory_bank.spade
  fi
  rm -f "${case_dir}/dut.v" "${case_dir}/test.vvp"
  clean "${case_dir}/spade.log" "${spade}" --no-color -o "${case_dir}/dut.v" "${generated}"
  clean "${case_dir}/iverilog.log" iverilog -g2012 -Wall -c scripts/timescale.f \
    -s tb_spade_imem "-Ptb_spade_imem.WORDS=${words}" -o "${case_dir}/test.vvp" \
    "${artifacts}/sv_pe_instruction_memory_bank.sv" "${case_dir}/dut.v" \
    spade/test/tb_instruction_memory_bank.sv
  for seed in 1 42 999; do
    sim_pass "${case_dir}/seed_${seed}.log" "PASS: Spade imem WORDS=${words} seed=${seed}" \
      "${case_dir}/test.vvp" "+seed=${seed}" +cycles=10000
  done
)

run_checks() (
  artifacts=${repository_root}/target/spade-memory
  build_dir=${artifacts}/dune
  mkdir -p "${artifacts}"
  cd "${repository_root}/ocaml"
  clean "${artifacts}/build.log" dune build --build-dir "${build_dir}" ./transpiler
  clean "${artifacts}/tests.log" dune runtest --force --build-dir "${build_dir}" ./transpiler
  transpiler=${build_dir}/default/transpiler/bin/main.exe
  cd "${repository_root}"
  # Only these two checked-in/generated sources are refreshed. No Veryl or ALU output is touched.
  clean "${artifacts}/generate.log" "${transpiler}" spade spade/src \
    rtl/br_sram.sv rtl/pe_instruction_memory_bank.sv
  sed 's/^module br_sram /module sv_br_sram /' rtl/br_sram.sv >"${artifacts}/sv_br_sram.sv"
  sed 's/^module pe_instruction_memory_bank /module sv_pe_instruction_memory_bank /' \
    rtl/pe_instruction_memory_bank.sv >"${artifacts}/sv_pe_instruction_memory_bank.sv"
  grep -Fq 'module sv_br_sram ' "${artifacts}/sv_br_sram.sv"
  grep -Fq 'module sv_pe_instruction_memory_bank ' "${artifacts}/sv_pe_instruction_memory_bank.sv"

  check_sram 64 16
  check_sram 2 1
  check_sram 4 7
  check_sram 8 13
  check_imem 8
  check_imem 4
  check_imem 2
  printf '%s\n' 'PASS: Spade memory suite (21 seeded runs, 330000 random cycles plus directed checks)'
)

main() {
  invocation_directory=${PWD}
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
  spade=${SPADE:-spade}
  case "${spade}" in
  /*) ;;
  */*) spade=${invocation_directory}/${spade} ;;
  esac
  for required_tool in dune iverilog vvp sed grep dirname mkdir cat rm "${spade}"; do
    require_tool "${required_tool}"
  done
  run_checks
}

main "$@"
