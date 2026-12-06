#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Runs the Tiny Tapeout flow for the IHP CMOS5L shuttle on this machine, in two stages. `build`
# hardens the project with LibreLane and writes the submission. `precheck` runs the TinyTapeout
# precheck on that submission, in the Nix environment the TinyTapeout action uses. With no
# argument both run. The GitHub actions do the same steps, but they need the project in a hosted
# repository, so the project is generated in target/tt-build from tiny_tapeout/. The RTL is never
# copied into git.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
target="$root/target"
tools="$target/tt-support-tools"
venv="$target/tt-venv"
precheck_venv="$target/tt-precheck-venv"
build="$target/tt-build"
export PDK_ROOT="$target/pdk"
pdk=ihp-sg13cmos5l
# The versions the TinyTapeout flow was checked with: the tools commit, the PDK commit that
# precheck/action.yml installs for ihp-sg13cmos5l, and LibreLane for that PDK (ttihp27a).
tools_commit=7d2d2ef5261eb1df16d0bc342834d48a8a276881
pdk_commit=89d42ee6d2fd9b50b86a1aada6fee6673c3e6008
librelane_version=3.1.0.dev4
# The base nixpkgs of precheck/default.nix. Python comes from the same pin, so it matches the
# magic and klayout that the precheck runs.
nixpkgs_url=https://github.com/NixOS/nixpkgs/archive/cee01fe2c16da2d972b56c595d96b53fdd8ecc3f.tar.gz
nix_image=nixos/nix:2.36.0
# Docker by default because more people have it. CONTAINER_ENGINE=podman selects Podman.
engine=${CONTAINER_ENGINE:-docker}

# Checks out the tools and installs the Python and PDK that both stages use.
setup() {
    if [ ! -d "$tools" ]; then
        git clone -q https://github.com/TinyTapeout/tt-support-tools "$tools"
    fi
    git -C "$tools" -c advice.detachedHead=false checkout -q "$tools_commit"

    if [ ! -x "$venv/bin/python" ]; then
        uv venv -q --python 3.11 "$venv"
    fi
    uv pip install -q --python "$venv/bin/python" -r "$tools/requirements.txt" \
        "librelane==$librelane_version" "ciel>=3.2.0,<4"

    # ciel stores the CMOS5L variant under the ihp-sg13 family.
    if [ ! -d "$PDK_ROOT/ciel/ihp-sg13/versions/$pdk_commit" ]; then
        "$venv/bin/ciel" fetch --pdk-root "$PDK_ROOT" --pdk-family ihp-sg13 "$pdk_commit"
        "$venv/bin/ciel" enable --pdk-root "$PDK_ROOT" --pdk-family ihp-sg13 "$pdk_commit"
    fi
}

# Hardens the project and writes the submission. The tree is rebuilt from scratch, because the
# tools read the remote and the commit of the build's own git repository.
build_submission() {
    if [ -n "$(git -C "$root" status --porcelain -- tiny_tapeout rtl LICENSE)" ]; then
        echo "warning: uncommitted changes in tiny_tapeout/, rtl/ or LICENSE are in this build" >&2
    fi
    rm -rf "$build"
    mkdir -p "$build"
    cp -RL "$root/tiny_tapeout/." "$build/"
    cp "$root/LICENSE" "$build/"
    cp -r "$tools" "$build/tt"
    # The tools checkout sits in the build tree, so its files stay out of the build's own commit.
    git -C "$build" init -q
    echo "/tt/" >> "$build/.git/info/exclude"
    git -C "$build" remote add origin "$root"
    git -C "$build" add -A
    git -C "$build" -c user.name=pe-build -c user.email=pe-build@localhost commit -q \
        -m "Tiny Tapeout build of protocol_emulator $(git -C "$root" rev-parse --short HEAD)"

    cd "$build"
    export PATH="$venv/bin:$PATH"
    python="$venv/bin/python"
    "$python" tt/tt_tool.py --create-user-config --pdk "$pdk"
    "$python" tt/tt_tool.py --harden --pdk "$pdk"
    "$python" tt/tt_tool.py --create-tt-submission --pdk "$pdk"
    echo "submission: $build/tt_submission"
}

# The Nix store is a named volume, so only the first run downloads packages. The container runs
# as root, so the files it writes are handed back to this user when it exits.
run_precheck() {
    if [ ! -d "$build/tt_submission" ]; then
        echo "no submission in $build: run the build stage first" >&2
        exit 1
    fi
    "$engine" run --rm -i \
        -e PDK_ROOT="$PDK_ROOT" -e PDK="$pdk" -e BUILD="$build" -e VENV="$precheck_venv" \
        -e NIX_PATH="nixpkgs=$nixpkgs_url" -e OWNER="$(id -u):$(id -g)" \
        -v "$target:$target" -v pe-nix-store:/nix -w "$tools/precheck" \
        "$nix_image" sh -s <<'EOF'
set -eu
trap 'chown -R "$OWNER" "$PWD" "$VENV"' EXIT
if [ ! -x "$VENV/bin/python" ]; then
    nix-shell -p python311 --run "python3 -m venv '$VENV'"
fi
"$VENV/bin/python" -m pip install -q -r requirements.txt
nix-build --no-out-link default.nix
export PATH="$VENV/bin:$PATH"
# The pip wheels of gdstk and klayout load libstdc++, which the Nix container does not put on the
# library path, so the libstdc++ of the pinned nixpkgs is added for the precheck only.
libstdcxx=$(nix-build --no-out-link '<nixpkgs>' -A stdenv.cc.cc.lib)
nix-shell --run "LD_LIBRARY_PATH='$libstdcxx/lib' python precheck.py --gds '$BUILD'/tt_submission/*.gds* --tech $PDK"
EOF
    echo "reports: $tools/precheck/reports"
}

case "${1:-all}" in
    all) setup; build_submission; run_precheck ;;
    build) setup; build_submission ;;
    precheck) setup; run_precheck ;;
    *) echo "usage: $0 [build|precheck]" >&2; exit 2 ;;
esac
