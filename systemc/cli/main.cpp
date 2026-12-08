// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The SystemC command line: runs one program and prints one trace line per cycle, as the
// Rust and OCaml models do. `--slices N` (1 to 4) selects the datapath width; the default
// is two slices, the width of the other models.
//
// Usage: protocol_emulator [--slices N] <program.hex> <cycles> [pins-in hex]

#include <algorithm>
#include <array>
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <exception>
#include <expected>
#include <format>
#include <iterator>
#include <limits>
#include <new>
#include <optional>
#include <print>
#include <span>
#include <string>
#include <string_view>

#include <sysc/communication/sc_clock.h>
#include <sysc/kernel/sc_externs.h>
#include <sysc/kernel/sc_time.h>

#include "bench.h"
#include "datapath.h"
#include "error.h"
#include "hexfile.h"
#include "machine.h"
#include "panic.h"
#include "result.h"
#include "slices.h"

namespace {

constexpr std::string_view kProgramName = "protocol_emulator";
constexpr std::string_view kUsage =
    "usage: protocol_emulator [--slices N] <program.hex> <cycles> [pins-in hex]";
constexpr std::string_view kSlicesFlag = "--slices";
// The `--slices` option takes its value as the next argument, so the flag occupies two positions.
constexpr std::size_t kSlicesArgs = 2;
// The program and the cycle count are required, and pins-in is optional, so a run takes two or
// three arguments.
constexpr std::size_t kRunArgs = 2;
constexpr std::size_t kRunArgsWithPins = 3;

// The longest trace line is 27 characters: at most 20 digits of cycle count, two hex digits each
// for pc and pins_out, two spaces and the newline. The buffer is larger, because a cut line would
// be a wrong trace.
constexpr std::size_t kTraceLineChars = 32;

// This text is written when the heap is exhausted. It is a constant, so reporting it needs no
// memory.
constexpr pe::StaticString<64> kOutOfMemory{"protocol_emulator: out of memory\n"};

// Returns the usage line as an error. It matches the Rust binary's, with --slices added because
// only this model accepts that option.
pe::Error usage_error() { return pe::Error{kUsage}; }

// Parses the arguments, runs the program and prints its trace. `--slices` is taken first, so the
// positional arguments are the same with or without it. Failures are returned, and sc_main prints
// them.
pe::Result<void, pe::Error> run(std::span<char* const> args) {
    pe::Slices slices = pe::kDefaultSlices;
    if (!args.empty() && kSlicesFlag == std::string_view{args.front()}) {
        if (args.size() < kSlicesArgs) {
            return std::unexpected(usage_error());
        }
        pe::Result<pe::Slices, pe::Error> parsed =
            pe::parse_slice_count(std::string_view{args.subspan(1).front()});
        if (!parsed) {
            return std::unexpected(parsed.error());
        }
        slices = *parsed;
        args = args.subspan(kSlicesArgs);
    }
    if (kRunArgs != args.size() && kRunArgsWithPins != args.size()) {
        return std::unexpected(usage_error());
    }

    const std::string_view program_path{args.front()};
    const std::string_view cycles_text{args.subspan(1).front()};

    pe::Result<pe::Program, pe::Error> program = pe::read_program(std::string{program_path});
    if (!program) {
        return std::unexpected(program.error());
    }

    const pe::ParseResult cycles = pe::parse_unsigned(cycles_text, pe::Radix::Decimal,
                                                      std::numeric_limits<std::uint64_t>::max());
    if (!cycles) {
        const auto context = pe::format_static<pe::kMessageCapacity>(
            "bad cycle count {}", std::string_view{pe::quoted(cycles_text)});
        return std::unexpected(cycles.error().to_error().with_context(std::string_view{context}));
    }

    std::uint8_t pins = 0;
    if (kRunArgsWithPins == args.size()) {
        const std::string_view text{args.back()};
        const std::string_view digits =
            text.starts_with(pe::kHexPrefix) ? text.substr(pe::kHexPrefix.size()) : text;
        const pe::ParseResult value =
            pe::parse_unsigned(digits, pe::Radix::Hex, std::numeric_limits<std::uint8_t>::max());
        if (!value) {
            const auto context = pe::format_static<pe::kMessageCapacity>(
                "bad pins-in value {}", std::string_view{pe::quoted(text)});
            return std::unexpected(
                value.error().to_error().with_context(std::string_view{context}));
        }
        pins = static_cast<std::uint8_t>(*value);
    }

    // Load and store (sub-opcode 7) need a data memory, which this model does not have. The program
    // is refused before its first cycle, as the OCaml model refuses it. NOPs are never memory words.
    const auto memory = std::ranges::find_if(
        program->image, [](std::uint16_t word) { return 0xF000U == (word & 0xF000U); });
    if (memory != program->image.end()) {
        const auto message = pe::format_static<pe::kMessageCapacity>(
            "load or store 0x{:04X} at pc 0x{:02X} is not modelled here, use the Rust emulator",
            *memory, static_cast<std::size_t>(std::distance(program->image.begin(), memory)));
        return std::unexpected(pe::Error{std::string_view{message}}.with_context(program_path));
    }

    // The sink runs on the monitor thread, once per transaction. A failed write is kept, and the
    // trace stops there. A trap is kept and reported after the trace.
    std::optional<pe::Trap> trap;
    std::optional<pe::Error> output_error;
    const pe::Sink sink = [&trap, &output_error](const pe::Transaction& transaction) {
        if (pe::Outcome::Trapped == transaction.outcome) {
            trap = transaction.trap;
            return;
        }
        if (output_error) {
            return;
        }
        std::array<char, kTraceLineChars> line{};
        const auto written =
            std::format_to_n(line.data(), std::ssize(line), "{} {:02X} {:02X}\n", transaction.cycle,
                             transaction.pc, transaction.pins_out);
        const std::size_t size = std::min(static_cast<std::size_t>(written.size), line.size());
        if (std::fwrite(line.data(), 1, size, stdout) != size) {
            output_error = pe::Error::from_os(errno);
        }
    };

    // The clock is declared before the node, which is bound to it, so the node is destroyed first.
    const sc_core::sc_clock clock{"clk", sc_core::sc_time{pe::kPeriodPs, sc_core::SC_PS}};
    pe::Node node{"node", slices, *program, sink};
    node.clk()(clock);
    node.pins_in().write(pins);
    pe::run_cycles(*cycles);

    if (0 != std::fflush(stdout) && !output_error) {
        output_error = pe::Error::from_os(errno);
    }
    if (output_error) {
        return std::unexpected(*output_error);
    }
    if (trap) {
        const auto message = pe::format_static<pe::kMessageCapacity>(
            "illegal instruction 0x{:04X} at pc 0x{:02X}", trap->word, trap->pc);
        return std::unexpected(pe::Error{std::string_view{message}});
    }
    return {};
}

}  // namespace

// SystemC calls sc_main after its own start-up. Out of memory is the one failure that cannot
// build an Error, so it is reported from a constant text instead.
int sc_main(int argc, char* argv[]) {
    try {
        const auto count = static_cast<std::size_t>(argc);
        // argv[0] is the program name and is not an argument. A host may pass no arguments at all,
        // so a count of zero must not underflow.
        const std::span<char* const> arguments =
            std::span<char* const>{argv, count}.last(0 == count ? 0 : count - 1);
        const pe::Result<void, pe::Error> result = run(arguments);
        if (!result) {
            std::println(stderr, "{}: {}", kProgramName, result.error().message());
            return EXIT_FAILURE;
        }
    } catch (const std::bad_alloc&) {
        // Not std::println, because printing may allocate again.
        pe::write_stderr(std::string_view{kOutOfMemory});
        return EXIT_FAILURE;
    } catch (const std::exception& error) {
        // Library code reports failures as Result, so an exception is a bug or an exhausted
        // resource that no caller handles. It panics, as a Rust program does.
        return pe::panic({.program = kProgramName, .what = error.what()});
    }
    return EXIT_SUCCESS;
}
