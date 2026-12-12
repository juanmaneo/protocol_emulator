#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
case "${SPADE:-}" in /*) ;; */*) export SPADE="$PWD/$SPADE";; esac
cd "$root"
exec cargo xtask test-spade-memory "$@"
