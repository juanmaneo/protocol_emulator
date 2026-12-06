#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
set -eu

# LibreLane's tools go after the Debian ones. Prepending them made the Nix iverilog and vvp
# win, and their glibc loader cannot load the Debian libpython that cocotb's VPI module needs.
if [ -r /opt/librelane/path ]; then
    IFS= read -r librelane_path < /opt/librelane/path
    PATH=$PATH:$librelane_path
    export PATH
fi

# The cocotb venv comes first, so its Python and tools shadow both Debian and LibreLane.
PATH=/home/dev/.venv/bin:$PATH
export PATH

if [ "$#" -eq 0 ]; then
    set -- bash
fi
exec "$@"
