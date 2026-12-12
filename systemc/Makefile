# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# The SystemC model: the CLI, the scenario tests and the unit tests. C++23, and every
# warning is an error. SystemC must be built as C++23 under SYSTEMC_PREFIX. The library is
# header-only (include/pe); cli/ and tests/ are the only translation units.
# SYSTEMC_PREFIX defaults to SYSTEMC_HOME, which the dev image sets, else to a host build.
CXX ?= g++
SYSTEMC_PREFIX ?= $(if $(SYSTEMC_HOME),$(SYSTEMC_HOME),$(abspath ../target/systemc-cxx23))
BUILD ?= ../target/systemc
EXAMPLES ?= ../examples
CLANG_FORMAT ?= clang-format
CLANG_TIDY ?= clang-tidy

# Headers are included by bare name ("datapath.h"), so the library directory is the include path.
# Lint reads the same INCLUDES, so a header that builds also resolves when linted.
INCLUDES := -Iinclude/pe -isystem $(SYSTEMC_PREFIX)/include \
	-isystem $(abspath third_party/magic_enum/include)
CXXFLAGS := -std=c++23 -O2 -MMD -MP -Wall -Wextra -Wpedantic -Wshadow -Wconversion \
	-Wsign-conversion -Wold-style-cast -Wnull-dereference -Wformat=2 -Werror $(INCLUDES)
LDFLAGS := -L$(SYSTEMC_PREFIX)/lib -Wl,-rpath,$(SYSTEMC_PREFIX)/lib
# libstdc++ does not link its std::stacktrace support into the shared library, so the archive is
# named here. Debian does not package it, so the dev image builds it (see the Dockerfile).
STACKTRACE_LIBS := -lstdc++_libbacktrace
LDLIBS := -lsystemc -lpthread $(STACKTRACE_LIBS)

CLI_OBJS := $(BUILD)/cli/main.o
TEST_OBJS := $(BUILD)/tests/scenarios.o
UNIT_OBJS := $(BUILD)/tests/unit.o

# Project code only. third_party/ is vendored upstream code and is never formatted or linted.
SOURCES := $(wildcard cli/*.cpp tests/*.cpp)
HEADERS := $(wildcard include/pe/*.h tests/*.h)

.PHONY: all test check-toolchain test-compilers check format format-check header-guards lint clean

all: check-toolchain $(BUILD)/pe_cli $(BUILD)/pe_tests $(BUILD)/pe_unit

$(BUILD)/pe_cli: $(CLI_OBJS)
	$(CXX) $(LDFLAGS) -o $@ $^ $(LDLIBS)

$(BUILD)/pe_tests: $(TEST_OBJS)
	$(CXX) $(LDFLAGS) -o $@ $^ $(LDLIBS)

$(BUILD)/pe_unit: $(UNIT_OBJS)
	$(CXX) -o $@ $^ $(STACKTRACE_LIBS)

$(BUILD)/%.o: %.cpp
	@mkdir -p $(dir $@)
	$(CXX) $(CXXFLAGS) -c -o $@ $<

-include $(CLI_OBJS:.o=.d) $(TEST_OBJS:.o=.d) $(UNIT_OBJS:.o=.d)

# Each scenario runs in its own process: SystemC allows one sc_start per process. The list
# goes to a file first, so a failing `--list` fails the target instead of passing silently.
test: all
	$(BUILD)/pe_unit
	$(BUILD)/pe_tests --list > $(BUILD)/scenarios.txt
	while read -r name widths; do \
		for w in $$widths; do $(BUILD)/pe_tests $(EXAMPLES) $$name $$w || exit 1; done; \
	done < $(BUILD)/scenarios.txt

format:
	$(CLANG_FORMAT) -i $(SOURCES) $(HEADERS)

format-check:
	$(CLANG_FORMAT) --dry-run --Werror $(SOURCES) $(HEADERS)

# Every project header must use #pragma once. An include guard fails, so the two forms cannot mix.
header-guards:
	@fail=0; for h in $(HEADERS); do \
		grep -qx '#pragma once' $$h || { echo "$$h: no #pragma once"; fail=1; }; \
		if grep -q '^#ifndef' $$h; then echo "$$h: include guard, use #pragma once"; fail=1; fi; \
	done; exit $$fail

lint:
	$(CLANG_TIDY) $(SOURCES) -- -std=c++23 $(INCLUDES)

# Every C++ change builds and passes with each compiler. Each compiler gets its own build tree.
COMPILERS := g++ clang++

# The oldest compilers that build this code, as cargo xtask compiler-matrix shows. gcc 13 has no
# <print>, which cli/ and tests/ use. With the libstdc++ 14 headers of the dev image, clang 17 and
# 18 cannot find std::expected, so clang 19 is the oldest clang that builds the code.
MIN_GCC := 14
MIN_CLANG := 19

# Fails before anything builds when a compiler is older than the minimum. The version comes from
# the compiler's own predefined macros, because clang also defines __GNUC__.
check-toolchain:
	@for cxx in $(COMPILERS); do \
		line=$$(printf '#if defined(__clang__)\nclang __clang_major__\n#else\ngcc __GNUC__\n#endif\n' \
			| $$cxx -E -x c++ - | tail -n 1); \
		set -- $$line; \
		case $$1 in \
			clang) min=$(MIN_CLANG) ;; \
			gcc) min=$(MIN_GCC) ;; \
			*) echo "$$cxx: not gcc or clang"; exit 1 ;; \
		esac; \
		if [ "$$2" -lt "$$min" ]; then echo "$$cxx: $$1 $$2 is older than the minimum $$min"; exit 1; fi; \
		echo "$$cxx: $$1 $$2 (minimum $$min)"; \
		mkdir -p $(BUILD); \
		printf '#include <stacktrace>\nint main() { return std::stacktrace::current().empty(); }\n' \
			> $(BUILD)/stacktrace_probe.cpp; \
		$$cxx -std=c++23 -o $(BUILD)/stacktrace_probe $(BUILD)/stacktrace_probe.cpp $(STACKTRACE_LIBS) \
			|| { echo "$$cxx: cannot link std::stacktrace, $(STACKTRACE_LIBS) is missing; use the dev container"; exit 1; }; \
	done

test-compilers: check-toolchain
	for cxx in $(COMPILERS); do \
		$(MAKE) CXX=$$cxx BUILD=$(BUILD)/$$cxx test || exit 1; \
	done

# Everything that must pass before a change is committed.
check: format-check header-guards lint test-compilers

clean:
	rm -rf $(BUILD)
