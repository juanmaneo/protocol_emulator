#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Checks the minimum-version gate in systemc/Makefile against real compilers. Each row runs in its
# own container and reports three results: the gate (check-toolchain), the binaries built without
# the gate, and `make test`. The gate is right only if it accepts exactly the compilers that build
# the code, so a row where the three disagree fails the run.
#
# The gcc rows use the official gcc images, which have neither the dev image's SystemC nor its
# std::stacktrace archive. The script copies SystemC out of the dev image and, for gcc 14 and
# later, builds the archive from the source release of the compiler in each image. The clang rows
# install their clang into the dev image, which already has SystemC and the archive.
#
# Usage: scripts/compiler_matrix.sh [row ...]   (no rows: every row)
# Output: target/compiler-matrix/, which cargo clean removes.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out=$root/target/compiler-matrix
dev_image=protocol-emulator-dev
# Docker by default because more people have it. CONTAINER_ENGINE=podman selects Podman.
engine=${CONTAINER_ENGINE:-docker}
ROWS="dev-gcc14 dev-clang19 clang17 clang18 gcc13 gcc14 gcc15 gcc16"

# Sets the image, compiler and package for a row. The package is installed when the row runs, so
# the dev image itself stays unchanged.
row_setup() {
  case $1 in
  dev-gcc14) image=$dev_image cxx=g++ prep= ;;
  dev-clang19) image=$dev_image cxx=clang++ prep= ;;
  clang17) image=$dev_image cxx=clang++-17 prep=clang-17 ;;
  clang18) image=$dev_image cxx=clang++-18 prep=clang-18 ;;
  gcc13) image=gcc:13 cxx=g++ prep= ;;
  gcc14) image=gcc:14 cxx=g++ prep= ;;
  gcc15) image=gcc:15 cxx=g++ prep= ;;
  gcc16) image=gcc:16 cxx=g++ prep= ;;
  *)
    printf 'compiler_matrix: unknown row %s\n' "$1" >&2
    exit 2
    ;;
  esac
}

# Copies SystemC out of the dev image once, so every gcc row links the same library.
systemc_copy() {
  systemc_dir=$out/systemc-install
  if [ -d "$systemc_dir" ]; then
    return 0
  fi
  rm -rf "$out/systemc.partial"
  "$engine" run --rm --user "$(id -u):$(id -g)" -v "$out:/out" "$dev_image" \
    cp -R /opt/systemc /out/systemc.partial
  mv "$out/systemc.partial" "$systemc_dir"
}

# Builds the std::stacktrace archive from the source release that matches the image's compiler,
# because stacktrace.cc calls the libbacktrace of that release. The tarball and the archive are
# kept under $out, so a rerun downloads and builds nothing. Sets archive to the archive's path.
gcc_archive() {
  version=$1
  archive_dir=$out/libbacktrace-$version
  archive=$archive_dir/libstdc++_libbacktrace.a
  if [ -f "$archive" ]; then
    return 0
  fi
  tarball=$out/gcc-$version.tar.xz
  if [ ! -f "$tarball" ]; then
    curl --proto '=https' --tlsv1.2 -fsSL -o "$tarball.partial" \
      "https://ftp.gnu.org/gnu/gcc/gcc-$version/gcc-$version.tar.xz"
    mv "$tarball.partial" "$tarball"
  fi
  mkdir -p "$archive_dir"
  build_gcc_archive
}

build_gcc_archive() (
  # Compile in the dev image, but run with the GCC from the row image. A static
  # helper avoids depending on the row image's glibc version.
  helper_dir=$(mktemp -d "$out/backtrace-helper.XXXXXX")
  trap 'rm -rf "$helper_dir"' EXIT
  uid_gid=$(id -u):$(id -g)
  "$engine" run --rm --user "$uid_gid" \
    -e RUSTUP_HOME=/home/dev/.rustup --entrypoint /home/dev/.cargo/bin/rustc \
    -v "$root/crates/xtask:/xtask:ro" -v "$helper_dir:/helper" "$dev_image" \
    --edition=2021 --target x86_64-unknown-linux-musl /xtask/bootstrap/backtrace.rs -o /helper/build-backtrace
  "$engine" run --rm --user "$uid_gid" \
    -v "$tarball:/src/gcc.tar.xz:ro" -v "$helper_dir:/helper:ro" -v "$archive_dir:/out" \
    "$image" sh -c 'tar -xJf /src/gcc.tar.xz -C /tmp && exec /helper/build-backtrace "$1" /out' \
    sh "/tmp/gcc-$version"
)

# Returns the value of the key in a result line such as "gate=pass built=fail tested=fail".
field() {
  for word in $2; do
    case $word in
    "$1"=*)
      printf '%s\n' "${word#*=}"
      return 0
      ;;
    esac
  done
  printf 'missing\n'
}

# Runs inside a row's container. Each result is printed as key=value, so the host can compare
# them. The build step names the binaries, not the all target, because all depends on the gate.
in_row() {
  if [ -n "$PREP" ]; then
    apt-get update -qq >/dev/null
    apt-get install -y -qq --no-install-recommends "$PREP" >/dev/null
  fi
  build=/tmp/build/${ROW:?set by run_row}
  printf 'matrix-compiler: %s\n' "$("$CXX" --version | sed -n 1p)"
  gate=fail built=fail tested=fail
  if make -C /work/systemc CXX="$CXX" COMPILERS="$CXX" BUILD="$build" check-toolchain; then
    gate=pass
  fi
  if make -C /work/systemc CXX="$CXX" COMPILERS="$CXX" BUILD="$build" \
    "$build/pe_cli" "$build/pe_tests" "$build/pe_unit"; then
    built=pass
  fi
  if make -C /work/systemc CXX="$CXX" COMPILERS="$CXX" BUILD="$build" test; then
    tested=pass
  fi
  printf 'matrix-result gate=%s built=%s tested=%s\n' "$gate" "$built" "$tested"
}

# Runs one row and sets verdict: accepted or rejected when the three results agree, DISAGREE when
# they do not, and no-result when the container printed no result (see the row's log).
run_row() {
  name=$1
  row_setup "$name"
  log=$out/$name.log
  case $image in
  gcc:*)
    systemc_copy
    version=$("$engine" run --rm "$image" "$cxx" -dumpfullversion)
    set -- -v "$systemc_dir:/opt/systemc:ro" -e SYSTEMC_HOME=/opt/systemc
    # gcc 13 does not declare std::stacktrace, so there is no archive to build for it. Its row
    # runs without one and fails at the compile step, which its log shows.
    if [ "${version%%.*}" -ge 14 ]; then
      gcc_archive "$version"
      set -- "$@" -v "$archive:/usr/local/lib/libstdc++_libbacktrace.a:ro"
    fi
    ;;
  *)
    set --
    ;;
  esac
  # Root, because the clang rows install their package with apt-get. The dev image's default
  # user cannot do that, and the official gcc images run as root already.
  "$engine" run --rm --user root -v "$root:/work:ro" -v "$root/scripts:/scripts:ro" "$@" \
    -e ROW="$name" -e CXX="$cxx" -e PREP="$prep" "$image" \
    sh /scripts/compiler_matrix.sh --in-row >"$log" 2>&1 || true
  result=$(sed -n 's/^matrix-result //p' "$log" | tail -n 1)
  compiler=$(sed -n 's/^matrix-compiler: //p' "$log" | tail -n 1)
  gate=$(field gate "$result")
  built=$(field built "$result")
  tested=$(field tested "$result")
  if [ "$gate" = "$built" ] && [ "$built" = "$tested" ]; then
    case $gate in
    pass) verdict=accepted ;;
    fail) verdict=rejected ;;
    *) verdict=no-result ;;
    esac
  else
    verdict=DISAGREE
  fi
  printf '%-10s %-40s %-10s gate=%s built=%s tested=%s\n' \
    "$name" "$compiler" "$verdict" "$gate" "$built" "$tested"
}

main() {
  if ! "$engine" image inspect "$dev_image" >/dev/null 2>&1; then
    printf 'compiler_matrix: build the dev image first (see the README)\n' >&2
    exit 2
  fi
  mkdir -p "$out"
  failed=0
  for name in $ROWS; do
    if [ "$#" -gt 0 ]; then
      case " $* " in
      *" $name "*) ;;
      *) continue ;;
      esac
    fi
    run_row "$name"
    case $verdict in
    accepted | rejected) ;;
    *) failed=1 ;;
    esac
  done
  exit "$failed"
}

if [ "${1-}" = --in-row ]; then
  in_row
  exit 0
fi
main "$@"
