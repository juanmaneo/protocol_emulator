#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Full-brick four-state simulation equivalence; see veryl/test/README.md.
# VERYL selects a binary, otherwise use PATH or target/tools/bin/veryl.
set -eu
exec python3 "$(dirname "$0")/../veryl/test/brick_equivalence.py" "$@"
