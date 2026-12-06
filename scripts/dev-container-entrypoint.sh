#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
set -eu

if [ -r /opt/librelane/path ]; then
    IFS= read -r librelane_path < /opt/librelane/path
    PATH=$librelane_path:$PATH
    export PATH
fi

# LibreLane ships its own Python, which must not shadow the cocotb venv.
PATH=/home/dev/.venv/bin:$PATH
export PATH

if [ "$#" -eq 0 ]; then
    set -- bash
fi
exec "$@"
