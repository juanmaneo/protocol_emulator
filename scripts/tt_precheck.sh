#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Compatibility wrapper; the workflow and its tests live in Rust xtask.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
exec cargo xtask tt-precheck "$@"
