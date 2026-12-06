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
readonly target="${root}/target"
readonly tools="${target}/tt-support-tools"
readonly test_python_version="${TT_TEST_PYTHON_VERSION:-3.11.14}"
readonly uv_python_dir="${target}/tt-python-${test_python_version}"
venv_dir=${TT_VENV_DIR:-${target}/tt-venv-${test_python_version}}
case "${venv_dir}" in
    /*) ;;
    *) venv_dir="${root}/${venv_dir}" ;;
esac
readonly venv="${venv_dir}"
readonly precheck_venv="${target}/tt-precheck-venv"
build_dir=${TT_BUILD_DIR:-${target}/tt-build}
case "${build_dir}" in
    /*) ;;
    *) build_dir="${root}/${build_dir}" ;;
esac
readonly build="${build_dir}"
readonly PDK_ROOT="${target}/pdk"
export PDK_ROOT
readonly pdk=ihp-sg13cmos5l
# Pins match ttihp27a and the development image. Environment overrides let the Dockerfile be
# the single pin source inside the container; the defaults keep host runs reproducible too.
readonly tools_commit="${TT_SUPPORT_TOOLS_COMMIT:-53ac72e47ea11d042505263ca35e0a7683d12a86}"
readonly pdk_commit="${TT_PDK_VERSION:-e73adb4045731ddec21634146d536380057f6a26}"
readonly librelane_version="${TT_LIBRELANE_VERSION:-3.1.0.dev8}"
# The base nixpkgs of precheck/default.nix. Python comes from the same pin, so it matches the
# magic and klayout that the precheck runs.
readonly nixpkgs_url=https://github.com/NixOS/nixpkgs/archive/cee01fe2c16da2d972b56c595d96b53fdd8ecc3f.tar.gz
readonly nix_image=nixos/nix:2.36.0
# Docker by default because more people have it. CONTAINER_ENGINE=podman selects Podman.
readonly engine="${CONTAINER_ENGINE:-docker}"

# Checks out the tools and installs the Python and PDK that both stages use.
setup() {
    if [ ! -d "${tools}" ]; then
        git clone -q https://github.com/TinyTapeout/tt-support-tools "${tools}"
    fi
    git -c safe.directory="${tools}" -C "${tools}" -c advice.detachedHead=false checkout -q "${tools_commit}"

    if [ -e "${venv}" ]; then
        if [ ! -x "${venv}/bin/python" ]; then
            printf 'venv exists without an executable Python: %s (set TT_VENV_DIR to a new path)\n' \
                "${venv}" >&2
            exit 1
        fi
    else
        UV_PYTHON_INSTALL_DIR="${uv_python_dir}" uv venv -q --python "${test_python_version}" \
            "${venv}"
    fi
    uv pip install -q --python "${venv}/bin/python" -r "${tools}/requirements.txt" \
        "librelane==${librelane_version}" "ciel>=3.2.0,<4"

    # ciel stores the CMOS5L variant under the ihp-sg13 family.
    if [ ! -d "${PDK_ROOT}/ciel/ihp-sg13/versions/${pdk_commit}" ]; then
        "${venv}/bin/ciel" fetch --pdk-root "${PDK_ROOT}" --pdk-family ihp-sg13 "${pdk_commit}"
        "${venv}/bin/ciel" enable --pdk-root "${PDK_ROOT}" --pdk-family ihp-sg13 "${pdk_commit}"
    fi
}

# Hardens the project and writes the submission. A fresh, fixed build path gives the tools the
# local remote and commit they expect without deleting artifacts from a previous run.
build_submission() {
    worktree_status=$(git -c safe.directory="${root}" -C "${root}" status --porcelain -- tiny_tapeout rtl LICENSE)
    if [ -n "${worktree_status}" ]; then
        printf '%s\n' "warning: uncommitted changes in tiny_tapeout/, rtl/ or LICENSE are in this build" >&2
    fi
    if [ -e "${build}" ]; then
        printf 'build directory already exists: %s (move it aside before rebuilding)\n' "${build}" >&2
        exit 1
    fi
    mkdir -p "${build}"
    cp -RL -- "${root}/tiny_tapeout/." "${build}/"
    cp -- "${root}/LICENSE" "${build}/"
    cp -r -- "${tools}" "${build}/tt"
    # The tools checkout sits in the build tree, so its files stay out of the build's own commit.
    git -C "${build}" init -q
    printf '%s\n' '/tt/' >>"${build}/.git/info/exclude"
    git -c safe.directory="${build}" -C "${build}" remote add origin "${root}"
    git -c safe.directory="${build}" -C "${build}" add -A
    root_commit=$(git -c safe.directory="${root}" -C "${root}" rev-parse --short HEAD)
    git -c safe.directory="${build}" -C "${build}" -c user.name=pe-build -c user.email=pe-build@localhost commit -q \
        -m "Tiny Tapeout build of protocol_emulator ${root_commit}"

    cd "${build}" || exit 1
    PATH="${venv}/bin:${PATH}"
    export PATH
    python="${venv}/bin/python"
    GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0="${build}" \
        "${python}" tt/tt_tool.py --create-user-config --pdk "${pdk}"
    if [ "${TT_LIBRELANE_NO_DOCKER:-0}" = 1 ]; then
        GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0="${build}" \
            "${python}" tt/tt_tool.py --no-docker --harden --pdk "${pdk}"
    else
        GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0="${build}" \
            "${python}" tt/tt_tool.py --harden --pdk "${pdk}"
    fi
    GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0="${build}" \
        "${python}" tt/tt_tool.py --create-tt-submission --pdk "${pdk}"
    printf 'submission: %s/tt_submission\n' "${build}"
}

# The Nix store is a named volume, so only the first run downloads packages. The container runs
# as root, so the files it writes are handed back to this user when it exits.
run_precheck() {
    if [ ! -d "${build}/tt_submission" ]; then
        printf 'no submission in %s: run the build stage first\n' "${build}" >&2
        exit 1
    fi
    owner_uid=$(id -u)
    owner_gid=$(id -g)
    owner="${owner_uid}:${owner_gid}"
    "${engine}" run --rm -i \
        -e PDK_ROOT="${PDK_ROOT}" -e PDK="${pdk}" -e BUILD="${build}" -e VENV="${precheck_venv}" \
        -e NIX_PATH="nixpkgs=${nixpkgs_url}" -e OWNER="${owner}" \
        -v "${target}:${target}" -v pe-nix-store:/nix -w "${tools}/precheck" \
        "${nix_image}" sh -s <<'EOF'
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
    printf 'reports: %s/precheck/reports\n' "${tools}"
}

usage() {
    printf 'usage: %s [-h|--help|build|precheck]\n' "$0"
}

main() {
    if [ "$#" -gt 1 ]; then
        usage >&2
        return 2
    fi

    case "${1:-all}" in
        -h | --help) usage ;;
        all)
            setup
            build_submission
            run_precheck
            ;;
        build)
            setup
            build_submission
            ;;
        precheck)
            setup
            run_precheck
            ;;
        *)
            usage >&2
            return 2
            ;;
    esac
}

main "$@"
