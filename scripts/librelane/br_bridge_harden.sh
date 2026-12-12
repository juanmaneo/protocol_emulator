#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Compatibility entry point for the bridge experiment.
set -eu
cd "$(dirname "$0")/../.."
exec cargo xtask librelane br_bridge "$@"
