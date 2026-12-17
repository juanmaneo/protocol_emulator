#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
set -eu

fail() {
  printf 'Icarus install: %s\n' "$*" >&2
  exit 1
}

[ "$#" -eq 2 ] || fail 'usage: sh install.sh ABSOLUTE_PREFIX NEW_ABSOLUTE_WORK_DIR'
prefix=$1
work=$2
case "$prefix" in /*) ;; *) fail 'prefix must be absolute' ;; esac
case "$work" in /*) ;; *) fail 'work directory must be absolute' ;; esac
[ "$prefix" != / ] || fail 'prefix must not be /'
[ "$work" != / ] || fail 'work directory must not be /'
for binary in iverilog vvp iverilog-vpi; do
  if [ -e "$prefix/bin/$binary" ] || [ -L "$prefix/bin/$binary" ]; then
    fail "refusing to replace $prefix/bin/$binary"
  fi
done

tool_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=scripts/iverilog/pins.sh
. "$tool_dir/pins.sh"
printf '%s  %s\n' "$IVERILOG_PATCH_SHA256" "$tool_dir/v13_0-input-var.patch" | sha256sum -c -
# mkdir, rather than mkdir -p, prevents reusing a partial or concurrently owned build.
mkdir -- "$work"
git init -q "$work/source"
git -C "$work/source" fetch --depth=1 --no-tags "$IVERILOG_REPOSITORY" "$IVERILOG_BASE" ||
  fail "cannot fetch $IVERILOG_BASE from $IVERILOG_REPOSITORY"
git -C "$work/source" checkout -q --detach FETCH_HEAD
actual_head=$(git -C "$work/source" rev-parse --verify HEAD)
[ "$actual_head" = "$IVERILOG_BASE" ] || fail "unexpected HEAD: $actual_head"
git -C "$work/source" apply --check "$tool_dir/v13_0-input-var.patch" ||
  fail "patch does not apply to $IVERILOG_BASE"
git -C "$work/source" apply "$tool_dir/v13_0-input-var.patch"
git -C "$work/source" diff --check || fail 'patched source has whitespace errors'

mkdir -- "$work/build"
cd -- "$work/build"
"$work/source/configure" --prefix="$prefix" --libdir="$prefix/lib"
make -j1 GIT=none version
make -j1 GIT=none
make -j1 GIT=none install

# Ship preferred-form patched source AND the recipe, not just a link to a mutable release.
cp -R -- "$tool_dir" "$work/recipe"
tar --exclude=.git -czf "$work/corresponding-source.tar.gz" -C "$work" source recipe
doc_dir=$prefix/share/doc/iverilog
mkdir -p -- "$doc_dir"
cp -- "$work/source/COPYING" "$work/source/tgt-vvp/COPYING.lesser" \
  "$tool_dir/README.md" "$work/corresponding-source.tar.gz" "$doc_dir/"
printf 'repository=%s\nbase=%s\nfix=%s\nversion=%s\npatch_sha256=%s\n' \
  "$IVERILOG_REPOSITORY" "$IVERILOG_BASE" "$IVERILOG_FIX" \
  "$IVERILOG_VERSION" "$IVERILOG_PATCH_SHA256" >"$doc_dir/provenance.txt"
sh "$tool_dir/check.sh" "$prefix" "$work/check"
printf 'Installed Icarus %s in %s; corresponding source: %s\n' \
  "$IVERILOG_VERSION" "$prefix" "$doc_dir/corresponding-source.tar.gz"
