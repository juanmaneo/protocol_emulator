#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Harden br_bridge with the containerized LibreLane used by this repo.
#
# Usage: scripts/librelane/br_bridge_harden.sh <run-tag> [extra librelane args...]
# LibreLane writes runs to scripts/librelane/runs/<run-tag>; that path is made a (gitignored)
# symlink to target/librelane/runs so results stay out of the source tree. An existing run dir is
# never reused.
# Scratch (HOME, TMPDIR) lives under target/tmp/librelane-home, never in /tmp.
set -euo pipefail

if [[ $# -lt 1 ]]; then
  echo "usage: $0 <run-tag> [extra librelane args...]" >&2
  exit 2
fi
run_tag=$1
shift

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd -- "${script_dir}/../.." && pwd)
# The PDK lives in the main checkout; follow a target/pdk symlink if present.
pdk_root=$(cd -- "${root}/target/pdk" && pwd -P)
image=${LIBRELANE_IMAGE:-ghcr.io/librelane/librelane:3.1.0.dev8}
scratch="${root}/target/tmp/librelane-home"
runs="${root}/target/librelane/runs"
if [[ -e "${runs}/${run_tag}" ]]; then
  echo "error: ${runs}/${run_tag} already exists; pick a new run tag" >&2
  exit 1
fi
mkdir -p "${scratch}" "${runs}"
if [[ ! -e "${script_dir}/runs" ]]; then
  ln -s ../../target/librelane/runs "${script_dir}/runs"
fi
if [[ -e "${script_dir}/runs/${run_tag}" ]]; then
  echo "error: ${script_dir}/runs/${run_tag} already exists; pick a new run tag" >&2
  exit 1
fi

mounts=(-v "${root}:${root}")
if [[ ${pdk_root} != "${root}"/* ]]; then
  mounts+=(-v "${pdk_root}:${pdk_root}")
fi

exec docker run --rm \
  --user "$(id -u):$(id -g)" \
  "${mounts[@]}" \
  -w "${root}" \
  -e HOME="${scratch}" \
  -e TMPDIR="${scratch}" \
  -e PDK_ROOT="${pdk_root}" \
  "${image}" \
  librelane --manual-pdk --pdk-root "${pdk_root}" --pdk ihp-sg13cmos5l \
  --run-tag "${run_tag}" "$@" \
  "${script_dir}/br_bridge.json"
