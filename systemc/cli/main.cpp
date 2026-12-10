// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The SystemC command line: runs one program and prints one trace line per cycle, or its events,
// as the Rust model does. `--brick` runs the program on one whole brick: the 32-bit CPU with its
// bridge SRAM, eTPUs and eFPGAs. Without it, `--slices N` (1 to 4) selects the width of a bare CPU;
// the default is two slices, the width of the other models.
//
// Usage: protocol_emulator [--slices N] [--events] [--brick] <program.hex> <cycles> [pins-in hex]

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
#include <utility>
#include <vector>

#include <sysc/communication/sc_clock.h>
#include <sysc/kernel/sc_externs.h>
#include <sysc/kernel/sc_time.h>

#include "bench.h"
#include "brick.h"
#include "datapath.h"
#include "error.h"
#include "hexfile.h"
#include "isa.h"
#include "machine.h"
#include "panic.h"
#include "result.h"
#include "slices.h"

namespace {

constexpr std::string_view kProgramName = "protocol_emulator";
constexpr std::string_view kUsage = "usage: protocol_emulator [--slices N] [--events] [--brick] "
                                    "<program.hex> <cycles> [pins-in hex]";
constexpr std::string_view kSlicesFlag = "--slices";
constexpr std::string_view kSlicesPrefix = "--slices=";
constexpr std::string_view kEventsFlag = "--events";
constexpr std::string_view kBrickFlag = "--brick";
// The positional arguments are the program, the cycle count and, optionally, the pins-in value. A
// run takes two or three of them.
constexpr std::size_t kProgramArg = 0;
constexpr std::size_t kCyclesArg = 1;
constexpr std::size_t kPinsArg = 2;
constexpr std::size_t kRunArgs = 2;
constexpr std::size_t kRunArgsWithPins = 3;
// The brick's CPU is 32 bits wide, so --brick accepts this slice count and no other.
constexpr std::uint64_t kBrickSliceCount = std::to_underlying(pe::kBrickSlices);

// The longest trace line is 27 characters: at most 20 digits of cycle count, two hex digits each
// for pc and pins_out, two spaces and the newline. The buffer is larger, because a cut line would
// be a wrong trace.
constexpr std::size_t kTraceLineChars = 32;

// This text is written when the heap is exhausted. It is a constant, so reporting it needs no
// memory.
constexpr pe::StaticString<64> kOutOfMemory{"protocol_emulator: out of memory\n"};

// Holds the command line after option parsing. The options may stand anywhere, as the Rust CLI
// accepts them.
struct Options {
    bool events = false;
    bool brick = false;
    // Holds the text of the --slices value, when the option is given.
    std::optional<std::string_view> slices;
    // Holds the positional arguments, in order.
    std::vector<std::string_view> positional;
};

// Holds the cycle count and the pins-in value of a run.
struct RunArgs {
    std::uint64_t cycles = 0;
    std::uint8_t pins = 0;
};

// Returns the usage line as an error.
pe::Error usage_error() { return pe::Error{kUsage}; }

// Returns an error whose message is `first`, on a line of its own, followed by the usage line.
pe::Error with_usage(std::string_view first) {
    const auto message = pe::format_static<pe::kMessageCapacity>("{}\n{}", first, kUsage);
    return pe::Error{std::string_view{message}};
}

// Returns the error that reports a trap, which names the word and where it sits.
pe::Error trap_error(const pe::Trap& trap) {
    const auto message = pe::format_static<pe::kMessageCapacity>(
        "illegal instruction 0x{:04X} at pc 0x{:02X}", trap.word, trap.pc);
    return pe::Error{std::string_view{message}};
}

// Splits the arguments into the options and the positional arguments. `--slices` takes its value
// after the flag or after `=`, and the other options are flags.
pe::Result<Options, pe::Error> parse_options(std::span<char* const> args) {
    Options options;
    auto next = args.begin();
    while (next != args.end()) {
        const std::string_view arg{*next};
        ++next;
        if (kSlicesFlag == arg) {
            if (next == args.end()) {
                return std::unexpected(with_usage("--slices needs a value"));
            }
            options.slices = std::string_view{*next};
            ++next;
        } else if (arg.starts_with(kSlicesPrefix)) {
            options.slices = arg.substr(kSlicesPrefix.size());
        } else if (kEventsFlag == arg) {
            options.events = true;
        } else if (kBrickFlag == arg) {
            options.brick = true;
        } else {
            options.positional.push_back(arg);
        }
    }
    return options;
}

// Chooses the model that the options name. `--brick` runs the 32-bit brick, which has one slice
// count, so a count given with it must be that one. Without it, the bare CPU takes its count.
pe::Result<pe::Unit, pe::Error> select_unit(const Options& options) {
    if (options.brick) {
        if (options.slices) {
            const pe::Result<std::uint64_t, pe::Error> count =
                pe::parse_slices_number(*options.slices);
            if (!count) {
                return std::unexpected(count.error());
            }
            if (kBrickSliceCount != *count) {
                return std::unexpected(
                    with_usage("--brick is the 32-bit brick, so --slices must be 8 or omitted"));
            }
        }
        return pe::Unit{pe::BrickUnit{}};
    }
    if (!options.slices) {
        return pe::Unit{pe::kDefaultSlices};
    }
    const pe::Result<pe::Slices, pe::Error> slices = pe::parse_slice_count(*options.slices);
    if (!slices) {
        return std::unexpected(slices.error());
    }
    return pe::Unit{*slices};
}

// Parses the cycle count and the optional pins-in value, which the last positional arguments hold.
pe::Result<RunArgs, pe::Error> parse_run_args(const Options& options) {
    const std::string_view cycles_text = options.positional.at(kCyclesArg);
    const pe::ParseResult cycles = pe::parse_unsigned(cycles_text, pe::Radix::Decimal,
                                                      std::numeric_limits<std::uint64_t>::max());
    if (!cycles) {
        const auto context = pe::format_static<pe::kMessageCapacity>(
            "bad cycle count {}", std::string_view{pe::quoted(cycles_text)});
        return std::unexpected(cycles.error().to_error().with_context(std::string_view{context}));
    }

    RunArgs run_args{.cycles = *cycles};
    if (kRunArgsWithPins == options.positional.size()) {
        const std::string_view text = options.positional.at(kPinsArg);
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
        run_args.pins = static_cast<std::uint8_t>(*value);
    }
    return run_args;
}

// Refuses a bare-CPU program that holds LD or ST, because the bare CPU has no data memory. The
// program is refused before its first cycle, as the OCaml model refuses it. NOPs are never memory
// words. A brick has data memory, so it does not call this.
pe::Result<void, pe::Error> refuse_memory_words(const pe::Program& program,
                                                std::string_view program_path) {
    const auto* const memory = std::ranges::find_if(program.image, pe::is_memory_word);
    if (memory == program.image.end()) {
        return {};
    }
    const auto message = pe::format_static<pe::kMessageCapacity>(
        "load or store 0x{:04X} at pc 0x{:02X} is not modelled here, use the Rust emulator",
        *memory, static_cast<std::size_t>(std::distance(program.image.begin(), memory)));
    return std::unexpected(pe::Error{std::string_view{message}}.with_context(program_path));
}

// Prints the transactions of one run, which the monitor thread passes on in cycle order. The trace
// prints one line per cycle that ran. The events print the out, ld or st, and trap lines of every
// cycle, including a trapping one. The first failed write is kept, and no line is written after it,
// so the output stops where it failed.
class Printer {
public:
    explicit Printer(bool events) : events_(events) {}

    // Prints one transaction.
    void print(const pe::Transaction& transaction) {
        if (pe::Outcome::Trapped == transaction.outcome) {
            trap_ = transaction.trap;
        }
        if (events_) {
            print_events(transaction);
        } else if (pe::Outcome::Ran == transaction.outcome) {
            write_formatted("{} {:02X} {:02X}\n", transaction.cycle, transaction.pc,
                            transaction.pins_out);
        }
    }

    // Returns the trap that the run hit, or nothing if it ran clean.
    [[nodiscard]] std::optional<pe::Trap> trap() const { return trap_; }

    // Flushes the output and returns the first failure, if there was one.
    [[nodiscard]] pe::Result<void, pe::Error> finish() {
        if (0 != std::fflush(stdout) && !output_error_) {
            output_error_ = pe::Error::from_os(errno);
        }
        if (output_error_) {
            return std::unexpected(*output_error_);
        }
        return {};
    }

private:
    // Prints the events of one transaction in the order the cycle performs them: the pin write, the
    // memory access, then the trap.
    void print_events(const pe::Transaction& transaction) {
        if (transaction.out) {
            write_formatted("out {:02X}\n", *transaction.out);
        }
        if (transaction.access) {
            const pe::Access& access = *transaction.access;
            write_formatted("{} {:02X} {:08X}\n", access.write ? "st" : "ld", access.addr,
                            access.value);
        }
        if (pe::Outcome::Trapped == transaction.outcome) {
            write_formatted("trap {:02X} {:04X}\n", transaction.trap.pc, transaction.trap.word);
        }
    }

    // Formats one line into a buffer and writes it, unless an earlier write failed.
    template <typename... Args>
    void write_formatted(std::format_string<Args...> fmt, Args&&... args) {
        if (output_error_) {
            return;
        }
        std::array<char, kTraceLineChars> line{};
        const auto written =
            std::format_to_n(line.data(), std::ssize(line), fmt, std::forward<Args>(args)...);
        const std::size_t size = std::min(static_cast<std::size_t>(written.size), line.size());
        if (std::fwrite(line.data(), 1, size, stdout) != size) {
            output_error_ = pe::Error::from_os(errno);
        }
    }

    bool events_ = false;
    std::optional<pe::Trap> trap_;
    std::optional<pe::Error> output_error_;
};

// Runs the program on the model and prints its trace or its events. A trap is returned as the
// error, after the output that came before it.
pe::Result<void, pe::Error> execute(const pe::Unit& unit, const pe::Program& program,
                                    const RunArgs& run_args, bool events) {
    Printer printer{events};
    const pe::Sink sink = [&printer](const pe::Transaction& transaction) {
        printer.print(transaction);
    };
    // The clock is declared before the node, which is bound to it, so the node is destroyed first.
    const sc_core::sc_clock clock{"clk", sc_core::sc_time{pe::kPeriodPs, sc_core::SC_PS}};
    pe::Node node{"node", unit, program, sink};
    node.clk()(clock);
    node.pins_in().write(run_args.pins);
    pe::run_cycles(run_args.cycles);

    if (const pe::Result<void, pe::Error> flushed = printer.finish(); !flushed) {
        return flushed;
    }
    if (const std::optional<pe::Trap> trap = printer.trap(); trap) {
        return std::unexpected(trap_error(*trap));
    }
    return {};
}

// Parses the arguments, runs the program and prints its trace. Failures are returned, and sc_main
// prints them.
pe::Result<void, pe::Error> run(std::span<char* const> args) {
    const pe::Result<Options, pe::Error> options = parse_options(args);
    if (!options) {
        return std::unexpected(options.error());
    }
    const pe::Result<pe::Unit, pe::Error> unit = select_unit(*options);
    if (!unit) {
        return std::unexpected(unit.error());
    }
    if (kRunArgs != options->positional.size() && kRunArgsWithPins != options->positional.size()) {
        return std::unexpected(usage_error());
    }

    const std::string_view program_path = options->positional.at(kProgramArg);
    const pe::Result<pe::Program, pe::Error> program = pe::read_program(std::string{program_path});
    if (!program) {
        return std::unexpected(program.error());
    }
    const pe::Result<RunArgs, pe::Error> run_args = parse_run_args(*options);
    if (!run_args) {
        return std::unexpected(run_args.error());
    }
    if (!options->brick) {
        const pe::Result<void, pe::Error> refused = refuse_memory_words(*program, program_path);
        if (!refused) {
            return std::unexpected(refused.error());
        }
    }
    return execute(*unit, *program, *run_args, options->events);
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
