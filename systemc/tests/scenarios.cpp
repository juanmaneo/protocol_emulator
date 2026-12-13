// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Scenario tests on the SystemC model. Each scenario runs one program on the bench and
// checks the trace cycle by cycle against the timing in docs/isa.md. SystemC allows one
// sc_start per process, so every scenario runs in its own process (`cargo xtask systemc test` does
// this).
//
// Usage: pe_tests --list
//        pe_tests <examples-dir> <scenario> [slices|brick]

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <exception>
#include <expected>
#include <format>
#include <limits>
#include <optional>
#include <print>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <variant>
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
#include "report.h"
#include "result.h"
#include "slices.h"
#include "words.h"

namespace {

using pe::test::expect_equal;
using pe::test::expect_true;
using pe::test::Report;

using Trace = std::vector<pe::Transaction>;

// Both nodes of the UART loopback share the serial line on pin 0.
constexpr std::uint8_t kSerialPin = 0;
constexpr std::uint8_t kSerialMask = static_cast<std::uint8_t>(1U << kSerialPin);
constexpr std::uint64_t kBitCycles = 16;
// A frame is a start bit, eight data bits and a stop bit, so the stop bit is the last slot.
constexpr std::uint64_t kFrameBits = 10;
constexpr std::uint64_t kStopSlot = kFrameBits - 1;
// Holds the first byte that examples/uart_tx.asm sends, so the test can check it on the wire.
constexpr std::uint8_t kFrameByte = 0x48;
// Bit periods one or two cycles away from kBitCycles must not decode, so a loose timing check
// cannot pass.
constexpr std::uint64_t kOffByOne = 1;
constexpr std::uint64_t kOffByTwo = 2;

// The transmitter in examples/uart_tx.asm sends "Hi" from cycle 22. The echo in
// examples/rs232_echo.asm answers one frame after the start edge it receives.
constexpr std::uint64_t kUartCycles = 400;
constexpr std::uint64_t kFirstStart = 22;
// A pins_out written at edge n is read as pins_in at edge n+1, so the receiver sees the start
// bit one cycle after the transmitter drives it.
constexpr std::uint64_t kWireLatency = 1;
constexpr std::uint64_t kEchoDelay = kFrameBits * kBitCycles;

// Describes the cycles from `first` to `last`, which must all drive `value` on pins_out.
struct PinsRun {
    std::uint64_t first = 0;
    std::uint64_t last = 0;
    std::uint8_t value = 0;
};

// Places a frame on the trace: where its start bit begins and how many cycles each bit lasts.
struct Timing {
    std::uint64_t start = 0;
    std::uint64_t period = 0;
};

// Holds the transmit and receive traces of the UART loopback, so each can be checked on its own.
struct Traces {
    Trace tx;
    Trace rx;
};

// Carry and UART loopback hold a byte in one register, so they run at the default width, where
// a byte fits.
constexpr auto kDefaultWidth = std::to_array<pe::Unit>({pe::kDefaultSlices});
// The other scenarios run at every slice count of the bare CPU, and on the brick.
constexpr auto kAllWidths = std::to_array<pe::Unit>({
    pe::Slices::One,
    pe::Slices::Two,
    pe::Slices::Three,
    pe::Slices::Four,
    pe::BrickUnit{},
});
// The LD and ST scenarios need data memory, which only the brick has.
constexpr auto kBrickOnly = std::to_array<pe::Unit>({pe::BrickUnit{}});

// Holds the input that every scenario receives: the examples directory and the model it runs on.
struct Context {
    std::string examples;
    pe::Unit unit = pe::kDefaultSlices;
};

// A scenario runs one program and reports any mismatch to its Report.
using ScenarioFn = void (*)(Report&, const Context&);

// Describes one scenario of the suite: its name, its check and the models it runs on.
struct Scenario {
    std::string_view name;
    ScenarioFn check;
    std::span<const pe::Unit> widths;
};

// Returns the slice count of the CPU that `unit` runs. The brick's CPU has eight slices.
pe::Slices slices_of(const pe::Unit& unit) {
    if (std::holds_alternative<pe::BrickUnit>(unit)) {
        return pe::kBrickSlices;
    }
    return std::get<pe::Slices>(unit);
}

// Returns the word that names `unit` on the command line: its slice count, or brick.
std::string unit_word(const pe::Unit& unit) {
    if (std::holds_alternative<pe::BrickUnit>(unit)) {
        return "brick";
    }
    return std::to_string(std::to_underlying(std::get<pe::Slices>(unit)));
}

// Describes `unit` in a result line: its slice count, or the brick.
std::string describe_unit(const pe::Unit& unit) {
    if (std::holds_alternative<pe::BrickUnit>(unit)) {
        return "brick";
    }
    return std::format("slices {}", std::to_underlying(std::get<pe::Slices>(unit)));
}

// Cycles count from 1 but trace entries from 0, so cycle N is entry N - 1 of the trace.
bool has_cycle(const Trace& trace, std::uint64_t cycle) {
    return cycle >= 1 && cycle <= trace.size();
}

std::uint8_t pins_at(const Trace& trace, std::uint64_t cycle) {
    return trace.at(cycle - 1).pins_out;
}

unsigned bit_of(const Trace& trace, std::uint64_t cycle, std::uint8_t pin) {
    return (static_cast<unsigned>(pins_at(trace, cycle)) >> pin) & 1U;
}

// Checks that the first `count` entries are running cycles 1 to `count`, so a trap or a short
// trace fails here, before a pin check reads it.
void expect_ran(Report& report, const Trace& trace, std::size_t count) {
    if (trace.size() < count) {
        report.fail(std::format("trace has {} entries, expected at least {}", trace.size(), count));
        return;
    }
    for (std::size_t i = 0; i < count; ++i) {
        if (pe::Outcome::Ran != trace.at(i).outcome || trace.at(i).cycle != i + 1) {
            report.fail(std::format("entry {} is not running cycle {}", i, i + 1));
            return;
        }
    }
}

// Checks that every cycle in `run` drives `run.value` on pins_out, so a test names a waveform by
// its cycles.
void expect_pins(Report& report, const Trace& trace, const PinsRun& run) {
    for (std::uint64_t cycle = run.first; cycle <= run.last; ++cycle) {
        if (!has_cycle(trace, cycle)) {
            report.fail(std::format("cycle {} is missing from the trace", cycle));
            return;
        }
        if (pins_at(trace, cycle) != run.value) {
            report.fail(std::format("cycle {}: pins_out {:02X}, expected {:02X}", cycle,
                                    pins_at(trace, cycle), run.value));
            return;
        }
    }
}

// Checks that no cycle drives a pin outside `mask`, so traffic stays on the serial line.
void expect_pins_within(Report& report, const Trace& trace, std::uint8_t mask) {
    const auto outside = static_cast<std::uint8_t>(~mask);
    for (const pe::Transaction& transaction : trace) {
        if (0 != (transaction.pins_out & outside)) {
            report.fail(std::format("cycle {}: pins_out {:02X} outside the mask {:02X}",
                                    transaction.cycle, transaction.pins_out, mask));
            return;
        }
    }
}

// Returns the cycles where `pin` rises, so a test can check edge positions against
// docs/isa.md section 7.
std::vector<std::uint64_t> rising_edges(const Trace& trace, std::uint8_t pin) {
    std::vector<std::uint64_t> edges;
    for (std::uint64_t cycle = 2; has_cycle(trace, cycle); ++cycle) {
        if (0 == bit_of(trace, cycle - 1, pin) && 1 == bit_of(trace, cycle, pin)) {
            edges.push_back(cycle);
        }
    }
    return edges;
}

std::string join_cycles(const std::vector<std::uint64_t>& cycles) {
    std::string out;
    for (const std::uint64_t cycle : cycles) {
        if (!out.empty()) {
            out += ' ';
        }
        out += std::to_string(cycle);
    }
    return out;
}

// Returns the events of a trace in the form `--events` prints them, one line each, so a check
// compares the whole list as one text.
std::string events_text(const Trace& trace) {
    std::string text;
    for (const pe::Transaction& transaction : trace) {
        if (transaction.out) {
            text += std::format("out {:02X}\n", *transaction.out);
        }
        if (transaction.access) {
            const pe::Access& access = *transaction.access;
            text += std::format("{} {:02X} {:08X}\n", access.write ? "st" : "ld", access.addr,
                                access.value);
        }
        if (pe::Outcome::Trapped == transaction.outcome) {
            text += std::format("trap {:02X} {:04X}\n", transaction.trap.pc, transaction.trap.word);
        }
    }
    return text;
}

// Decodes the byte of an 8N1 frame whose start bit begins at `timing.start`, with
// `timing.period` cycles per bit. The line must be idle before the start bit, every bit must hold
// for its whole period, the start bit must be 0 and the stop bit 1.
pe::Result<std::uint8_t, std::string> decode_8n1(const Trace& trace, const Timing& timing) {
    const std::uint64_t start = timing.start;
    const std::uint64_t period = timing.period;
    const std::uint64_t end = start + (kFrameBits * period) - 1;
    if (start < 2 || !has_cycle(trace, end)) {
        return std::unexpected(std::format("frame at cycle {} does not fit in the trace", start));
    }
    if (1 != bit_of(trace, start - 1, kSerialPin)) {
        return std::unexpected(std::format("no idle line before cycle {}", start));
    }
    std::uint8_t byte = 0;
    for (std::uint64_t slot = 0; slot < kFrameBits; ++slot) {
        const std::uint64_t first = start + (slot * period);
        const unsigned value = bit_of(trace, first, kSerialPin);
        for (std::uint64_t cycle = first; cycle < first + period; ++cycle) {
            if (bit_of(trace, cycle, kSerialPin) != value) {
                return std::unexpected(std::format("bit {} changes at cycle {}", slot, cycle));
            }
        }
        if (0 == slot && 0 != value) {
            return std::unexpected(std::format("no start bit at cycle {}", first));
        }
        if (kStopSlot == slot && 1 != value) {
            return std::unexpected(std::format("no stop bit at cycle {}", first));
        }
        if (slot >= 1 && slot < kStopSlot && 1 == value) {
            byte = static_cast<std::uint8_t>(byte | (1U << (slot - 1)));
        }
    }
    return byte;
}

// Describes a frame to look for in a trace: its start cycle and the byte it carries.
struct SerialFrame {
    std::uint64_t start = 0;
    std::uint8_t byte = 0;
};

// A frame at `frame.start` carries `frame.byte` at exactly kBitCycles cycles per bit. Periods one
// or two cycles away from that must not decode, so the test fails if a looser timing would also
// accept the frame.
void expect_frame(Report& report, const Trace& trace, const SerialFrame& frame,
                  std::string_view what) {
    const pe::Result<std::uint8_t, std::string> decoded =
        decode_8n1(trace, Timing{.start = frame.start, .period = kBitCycles});
    if (!decoded) {
        report.fail(std::format("{}: {}", what, decoded.error()));
        return;
    }
    expect_equal(report, *decoded, frame.byte, what);
    constexpr auto kPeriods = std::to_array<std::uint64_t>({
        kBitCycles - kOffByOne,
        kBitCycles + kOffByOne,
        kBitCycles - kOffByTwo,
        kBitCycles + kOffByTwo,
    });
    for (const std::uint64_t period : kPeriods) {
        expect_true(report, !decode_8n1(trace, Timing{.start = frame.start, .period = period}),
                    std::format("{}: frames with {}-cycle bits also decode", what, period));
    }
}

std::optional<pe::Program> load(Report& report, const Context& ctx, std::string_view file) {
    pe::Result<pe::Program, pe::Error> program =
        pe::read_program(ctx.examples + "/" + std::string{file});
    if (!program) {
        report.fail(std::string{program.error().message()});
        return std::nullopt;
    }
    return *program;
}

// Runs `program` for `cycles` cycles on `unit` and returns the trace. The clock is built before the
// node, so the node is destroyed first and never outlives the clock it is bound to.
Trace simulate(const pe::Program& program, std::uint64_t cycles, const pe::Unit& unit,
               std::uint8_t pins_in) {
    Trace trace;
    const pe::Sink sink = [&trace](const pe::Transaction& transaction) {
        trace.push_back(transaction);
    };
    const sc_core::sc_clock sys_clock{"clk", sc_core::sc_time{pe::kPeriodPs, sc_core::SC_PS}};
    pe::Node node{"node", unit, program, sink};
    node.clk()(sys_clock);
    node.pins_in().write(pins_in);
    pe::run_cycles(cycles);
    return trace;
}

// Runs `tx` and `rx` on one serial line, where the output pins of `tx` drive the input pins of
// `rx`, so each trace shows one side of the exchange.
Traces simulate_loopback(const pe::Program& tx_program, const pe::Program& rx_program,
                         std::uint64_t cycles, const pe::Unit& unit) {
    Traces traces;
    const pe::Sink tx_sink = [&traces](const pe::Transaction& transaction) {
        traces.tx.push_back(transaction);
    };
    const pe::Sink rx_sink = [&traces](const pe::Transaction& transaction) {
        traces.rx.push_back(transaction);
    };
    const sc_core::sc_clock sys_clock{"clk", sc_core::sc_time{pe::kPeriodPs, sc_core::SC_PS}};
    pe::Node tx{"tx", unit, tx_program, tx_sink};
    pe::Node rx{"rx", unit, rx_program, rx_sink};
    pe::Wire wire{"wire"};
    tx.clk()(sys_clock);
    rx.clk()(sys_clock);
    wire.from()(tx.pins_out());
    wire.to()(rx.pins_in());
    // The line idles high. The wire copies only changes, so without this the receiver would
    // read the transmitter's initial 0 as a start edge.
    rx.pins_in().write(kSerialMask);
    pe::run_cycles(cycles);
    return traces;
}

void check_toggle(Report& report, const Context& ctx) {
    constexpr std::uint64_t kCycles = 40;
    const std::optional<pe::Program> program = load(report, ctx, "toggle.hex");
    if (!program) {
        return;
    }
    const Trace trace = simulate(*program, kCycles, ctx.unit, 0);
    expect_ran(report, trace, kCycles);
    expect_equal(report, trace.size(), std::size_t{kCycles}, "trace length");
    expect_pins_within(report, trace, kSerialMask);
    expect_equal(report, join_cycles(rising_edges(trace, kSerialPin)), std::string{"5 20 35"},
                 "rising edges of pin 0");
}

void check_carry(Report& report, const Context& ctx) {
    constexpr std::uint64_t kCycles = 14;
    constexpr std::uint8_t kLowByte = 0x00;
    constexpr std::uint8_t kHighByte = 0x02;
    // The low byte is driven up to cycle 10, and the high byte from cycle 11.
    constexpr std::uint64_t kLowByteLast = 10;
    constexpr std::uint64_t kHighByteFirst = 11;
    const std::optional<pe::Program> program = load(report, ctx, "carry.hex");
    if (!program) {
        return;
    }
    const Trace trace = simulate(*program, kCycles, ctx.unit, 0);
    expect_ran(report, trace, kCycles);
    // The low byte 0x00 is driven first, then the high byte 0x02 after the carry.
    expect_pins(report, trace, PinsRun{.first = 1, .last = kLowByteLast, .value = kLowByte});
    expect_pins(report, trace,
                PinsRun{.first = kHighByteFirst, .last = kCycles, .value = kHighByte});
}

void check_pin_branch_high(Report& report, const Context& ctx) {
    constexpr std::uint64_t kCycles = 20;
    constexpr std::uint8_t kPinOneHigh = 0x02;
    // Pin 0 of the output follows pin 1 of the input from cycle 8 on.
    constexpr std::uint64_t kLowLast = 7;
    constexpr std::uint64_t kHighFirst = 8;
    const std::optional<pe::Program> program = load(report, ctx, "pin_branch.hex");
    if (!program) {
        return;
    }
    const Trace trace = simulate(*program, kCycles, ctx.unit, kPinOneHigh);
    expect_ran(report, trace, kCycles);
    expect_pins(report, trace, PinsRun{.first = 1, .last = kLowLast, .value = 0x00});
    expect_pins(report, trace, PinsRun{.first = kHighFirst, .last = kCycles, .value = 0x01});
}

void check_pin_branch_low(Report& report, const Context& ctx) {
    constexpr std::uint64_t kCycles = 20;
    const std::optional<pe::Program> program = load(report, ctx, "pin_branch.hex");
    if (!program) {
        return;
    }
    const Trace trace = simulate(*program, kCycles, ctx.unit, 0x00);
    expect_ran(report, trace, kCycles);
    expect_pins(report, trace, PinsRun{.first = 1, .last = kCycles, .value = 0x00});
}

void check_trap(Report& report, const Context& ctx) {
    constexpr std::size_t kRunning = 6;
    constexpr std::uint64_t kTrapCycle = 7;
    constexpr std::uint64_t kCycles = 10;
    constexpr std::uint8_t kTrapPc = 4;
    constexpr std::uint8_t kTrapOutput = 0x05;
    constexpr std::uint64_t kTrapOutputCycle = 5;
    const std::optional<pe::Program> program = load(report, ctx, "trap.hex");
    if (!program) {
        return;
    }
    const Trace trace = simulate(*program, kCycles, ctx.unit, 0);
    expect_equal(report, trace.size(), kRunning + 1, "trace length");
    if (kRunning + 1 != trace.size()) {
        return;
    }
    expect_ran(report, trace, kRunning);
    expect_pins(report, trace, PinsRun{.first = 1, .last = 4, .value = 0x00});
    expect_pins(report, trace,
                PinsRun{.first = kTrapOutputCycle, .last = kRunning, .value = kTrapOutput});
    const pe::Transaction& last = trace.at(kRunning);
    expect_true(report, pe::Outcome::Trapped == last.outcome, "the last entry is the trap");
    expect_equal(report, last.cycle, kTrapCycle, "the trap is on cycle 7");
    expect_true(report, last.trap == pe::Trap{.pc = kTrapPc, .word = pe::test::kIllegalWord},
                "trap at pc 4 with word 8E00");
}

void check_wait_echo(Report& report, const Context& ctx) {
    constexpr std::uint64_t kCycles = 12;
    constexpr std::uint64_t kFirstEcho = 6;
    constexpr std::uint8_t kPinValue = 0xA5;
    const std::optional<pe::Program> program = load(report, ctx, "wait_echo.hex");
    if (!program) {
        return;
    }
    // The input is masked to the register width, so fewer slices echo fewer bits. The pins are
    // eight bits wide, so the brick's 32-bit register echoes all of them.
    constexpr unsigned kPinBits = std::numeric_limits<std::uint8_t>::digits;
    const unsigned bits =
        std::min(pe::kSliceBits * std::to_underlying(slices_of(ctx.unit)), kPinBits);
    const auto width_mask = static_cast<std::uint8_t>((1U << bits) - 1U);
    const Trace trace = simulate(*program, kCycles, ctx.unit, kPinValue);
    expect_ran(report, trace, kCycles);
    expect_pins(report, trace, PinsRun{.first = 1, .last = kFirstEcho - 1, .value = 0x00});
    expect_pins(report, trace,
                PinsRun{
                    .first = kFirstEcho,
                    .last = kCycles,
                    .value = static_cast<std::uint8_t>(kPinValue & width_mask),
                });
}

void check_nop_program(Report& report, const Context& ctx) {
    constexpr std::uint64_t kCycles = 130;
    const pe::Result<pe::Program, pe::ProgramTooLong> program =
        pe::Program::from(std::span<const std::uint16_t>{});
    if (!program) {
        report.fail(std::format("an empty program has {} words", program.error().words));
        return;
    }
    const Trace trace = simulate(*program, kCycles, ctx.unit, 0);
    expect_ran(report, trace, kCycles);
    // Every cycle fetches one word, so after cycle c the next fetch is c modulo the memory.
    for (const pe::Transaction& transaction : trace) {
        const auto next = static_cast<std::uint8_t>(transaction.cycle % pe::kImemWords);
        if (transaction.pc != next) {
            report.fail(std::format("cycle {}: pc {:02X}, expected {:02X}", transaction.cycle,
                                    transaction.pc, next));
            return;
        }
    }
    expect_pins_within(report, trace, 0x00);
}

void check_uart_loopback(Report& report, const Context& ctx) {
    const std::optional<pe::Program> tx_program = load(report, ctx, "uart_tx.hex");
    const std::optional<pe::Program> rx_program = load(report, ctx, "rs232_echo.hex");
    if (!tx_program || !rx_program) {
        return;
    }
    const Traces traces = simulate_loopback(*tx_program, *rx_program, kUartCycles, ctx.unit);
    expect_ran(report, traces.tx, kUartCycles);
    expect_ran(report, traces.rx, kUartCycles);
    expect_pins_within(report, traces.tx, kSerialMask);
    expect_pins_within(report, traces.rx, kSerialMask);
    expect_frame(report, traces.tx, SerialFrame{.start = kFirstStart, .byte = kFrameByte},
                 "UART 'H'");
    expect_frame(report, traces.rx,
                 SerialFrame{.start = kFirstStart + kWireLatency + kEchoDelay, .byte = kFrameByte},
                 "echo of 'H'");
}

// Runs examples/mem_rw.asm on the brick. Address 3 maps to shared SRAM; address 0x45 is out of
// range for CPU accesses, so its write is discarded and its read returns zero.
void check_mem_rw(Report& report, const Context& ctx) {
    constexpr std::uint64_t kCycles = 100;
    constexpr std::string_view kEvents = "st 03 0000005A\n"
                                         "st 45 000000C3\n"
                                         "ld 03 0000005A\n"
                                         "out 5A\n"
                                         "ld 45 00000000\n"
                                         "out 00\n";
    const std::optional<pe::Program> program = load(report, ctx, "mem_rw.hex");
    if (!program) {
        return;
    }
    const Trace trace = simulate(*program, kCycles, ctx.unit, 0);
    expect_ran(report, trace, kCycles);
    expect_equal(report, events_text(trace), std::string{kEvents}, "events of mem_rw");
}

constexpr std::array kScenarios = std::to_array<Scenario>({
    {.name = "toggle", .check = check_toggle, .widths = kAllWidths},
    {.name = "carry", .check = check_carry, .widths = kDefaultWidth},
    {.name = "pin_branch_high", .check = check_pin_branch_high, .widths = kAllWidths},
    {.name = "pin_branch_low", .check = check_pin_branch_low, .widths = kAllWidths},
    {.name = "trap", .check = check_trap, .widths = kAllWidths},
    {.name = "wait_echo_a5", .check = check_wait_echo, .widths = kAllWidths},
    {.name = "nop_program", .check = check_nop_program, .widths = kAllWidths},
    {.name = "uart_loopback", .check = check_uart_loopback, .widths = kDefaultWidth},
    {.name = "mem_rw", .check = check_mem_rw, .widths = kBrickOnly},
});

const Scenario* find_scenario(std::string_view name) {
    const auto* const found = std::ranges::find(kScenarios, name, &Scenario::name);
    return found == kScenarios.end() ? nullptr : &*found;
}

// Prints one line per scenario and width so the Rust test runner can launch each in a new process.
int list_scenarios() {
    for (const Scenario& scenario : kScenarios) {
        std::string line{scenario.name};
        for (const pe::Unit& unit : scenario.widths) {
            line += std::format(" {}", unit_word(unit));
        }
        std::println("{}", line);
    }
    return EXIT_SUCCESS;
}

// Parses the model argument: `brick`, or a bare slice count from 1 to 4.
pe::Result<pe::Unit, pe::Error> parse_unit(std::string_view text) {
    if ("brick" == text) {
        return pe::Unit{pe::BrickUnit{}};
    }
    const pe::Result<pe::Slices, pe::Error> slices = pe::parse_slice_count(text);
    if (!slices) {
        return std::unexpected(slices.error());
    }
    return pe::Unit{*slices};
}

constexpr std::string_view kUsage =
    "usage: pe_tests --list | pe_tests <examples-dir> <scenario> [slices|brick]";

int run_scenarios(std::span<const std::string_view> args) {
    if (1 == args.size() && "--list" == args.front()) {
        return list_scenarios();
    }
    if (2 != args.size() && 3 != args.size()) {
        std::println(stderr, "{}", kUsage);
        return EXIT_FAILURE;
    }
    pe::Unit unit = pe::kDefaultSlices;
    if (3 == args.size()) {
        const pe::Result<pe::Unit, pe::Error> parsed = parse_unit(args.back());
        if (!parsed) {
            std::println(stderr, "pe_tests: {}", parsed.error().message());
            return EXIT_FAILURE;
        }
        unit = *parsed;
    }
    const std::string_view scenario_name = args.subspan(1).front();
    const Scenario* scenario = find_scenario(scenario_name);
    if (nullptr == scenario) {
        std::println(stderr, "pe_tests: unknown scenario {}", scenario_name);
        return EXIT_FAILURE;
    }

    Report report;
    scenario->check(report, Context{.examples = std::string{args.front()}, .unit = unit});
    const std::string label = std::format("{} ({})", scenario->name, describe_unit(unit));
    const pe::Result<void, std::string> result = report.result();
    if (result) {
        std::println("PASS {}", label);
        return EXIT_SUCCESS;
    }
    std::println("FAIL {}: {}", label, result.error());
    return EXIT_FAILURE;
}

}  // namespace

int sc_main(int argc, char* argv[]) {
    const std::span<char*> raw{argv, static_cast<std::size_t>(argc)};
    std::vector<std::string_view> args;
    for (const char* arg : raw.subspan(1)) {
        args.emplace_back(arg);
    }
    try {
        return run_scenarios(args);
    } catch (const std::exception& error) {
        return pe::panic({.program = "pe_tests", .what = error.what()});
    }
}
