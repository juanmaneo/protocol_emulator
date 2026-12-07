#!/bin/sh
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Builds libstdc++_libbacktrace.a, which libstdc++ needs to link std::stacktrace. Neither Debian
# nor the official gcc images package it, and g++ and clang++ both fail to link without it. It is
# built from the same gcc source release as the compiler, so the symbols match what stacktrace.cc
# calls.
#
# Usage: [CC=gcc] [CXX=g++] scripts/build_libstdcxx_backtrace.sh <gcc-source-root> <output-dir>
# CC and CXX must be the compiler of that source release. The Dockerfile and
# scripts/compiler_matrix.sh run it where that compiler is installed.
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <gcc-source-root> <output-dir>" >&2
  exit 2
fi
cc=${CC:-gcc}
cxx=${CXX:-g++}
# Absolute paths, because the build runs in a temporary directory.
gcc_src=$(cd "$1" && pwd)
mkdir -p "$2"
out=$(cd "$2" && pwd)

libbt=$gcc_src/libbacktrace
rename=$gcc_src/libstdc++-v3/src/libbacktrace/backtrace-rename.h
stacktrace=$gcc_src/libstdc++-v3/src/c++23/stacktrace.cc
for path in "$libbt/configure" "$rename" "$stacktrace"; do
  # A wrong source root would otherwise fail later, deep inside configure or the compiler.
  if [ ! -f "$path" ]; then
    echo "missing $path: is $gcc_src the gcc source root?" >&2
    exit 1
  fi
done

build=$(mktemp -d)
trap 'rm -rf "$build"' EXIT
cd "$build"

# --with-pic, because the archive is linked into position-independent executables. CC is set so
# that configure's checks run with the compiler that builds the objects.
if ! CC=$cc "$libbt/configure" --with-pic >configure.log 2>&1; then
  tail -n 30 configure.log >&2
  exit 1
fi

# The source list below is the one for these choices. Another choice would leave some symbols
# unresolved at link time, in every program that uses std::stacktrace.
for setting in 'FORMAT_FILE = elf.lo' 'VIEW_FILE = mmapio.lo' 'ALLOC_FILE = mmap.lo' \
  'BACKTRACE_SUPPORTED = 1'; do
  if ! grep -qxF "$setting" Makefile; then
    echo "configure chose another libbacktrace build: expected '$setting'" >&2
    exit 1
  fi
done

# The rename gives the symbols the __glibcxx_backtrace_ names that stacktrace.cc calls. Without
# it, the archive would export the generic backtrace_ names, which clash with a system
# libbacktrace when a program links both.
for name in atomic backtrace dwarf elf fileline mmap mmapio posix print simple sort state; do
  "$cc" -g -O2 -fPIC -funwind-tables -DHAVE_CONFIG_H -include "$rename" \
    -I. -I"$libbt" -I"$gcc_src/include" -c "$libbt/$name.c" -o "$name.o"
done
"$cxx" -std=gnu++23 -O2 -fPIC -c "$stacktrace" -o stacktrace.o

ar rcs "$out/libstdc++_libbacktrace.a" ./*.o
