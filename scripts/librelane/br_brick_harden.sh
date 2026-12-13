#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Compatibility entry point for the bridge-based brick experiment.
set -eu
cd "$(dirname "$0")/../.."
if [ "${1-}" = --dry-run ]; then
  shift
  exec cargo xtask librelane --dry-run br_brick "$@"
fi
exec cargo xtask librelane br_brick "$@"
