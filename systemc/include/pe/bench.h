// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The monitor thread drains the trace FIFO, which Emulator treats as fatal when full.
#pragma once

#include <array>
#include <cstdint>
#include <functional>
#include <utility>
#include <variant>

#include <sysc/communication/sc_fifo.h>
#include <sysc/communication/sc_signal.h>
#include <sysc/kernel/sc_module.h>
#include <sysc/kernel/sc_module_name.h>
#include <sysc/kernel/sc_simcontext.h>
#include <sysc/kernel/sc_time.h>

#include "brick.h"
#include "datapath.h"
#include "emulator.h"
#include "env.h"
#include "machine.h"

namespace pe {

// The sink receives each transaction on the monitor thread, in cycle order. The CLI prints from
// it, and the scenario tests collect from it.
using Sink = std::function<void(const Transaction&)>;

// Holds the emulator of a bare CPU with `S` slices.
template <Slices S>
using CpuEmulator = Emulator<Machine<S>>;

// Holds the emulator of one brick.
using BrickEmulator = Emulator<Brick>;

// The slice count is known only at run time, so the variant holds one emulator type per width, and
// one for the brick.
using AnyEmulator =
    std::variant<CpuEmulator<Slices::One>, CpuEmulator<Slices::Two>, CpuEmulator<Slices::Three>,
                 CpuEmulator<Slices::Four>, CpuEmulator<Slices::Eight>, BrickEmulator>;

// Names the brick as the model a run uses, where a bare CPU is named by its slice count.
struct BrickUnit {};

// Names the model that a run uses: a bare CPU with its slice count, or one brick.
using Unit = std::variant<Slices, BrickUnit>;

// Any period gives the same trace, because the trace counts cycles and not time.
inline constexpr double kPeriodPs = 10000.0;
inline constexpr double kHalfPeriodPs = kPeriodPs / 2.0;
// The trace FIFO is deeper than one, so the monitor can fall a few edges behind without the
// emulator failing.
inline constexpr int kTraceDepth = 16;

// Builds the emulator for `unit`. sc_module is neither copyable nor movable, so the chosen
// alternative is built in place, and the prvalue return is elided into the caller's storage.
inline AnyEmulator make_emulator(const Unit& unit, const char* name, const Program& program) {
    if (std::holds_alternative<BrickUnit>(unit)) {
        return AnyEmulator{std::in_place_type<BrickEmulator>, name, program};
    }
    switch (std::get<Slices>(unit)) {
    case Slices::One:
        return AnyEmulator{std::in_place_type<CpuEmulator<Slices::One>>, name, program};
    case Slices::Two:
        return AnyEmulator{std::in_place_type<CpuEmulator<Slices::Two>>, name, program};
    case Slices::Three:
        return AnyEmulator{std::in_place_type<CpuEmulator<Slices::Three>>, name, program};
    case Slices::Four:
        return AnyEmulator{std::in_place_type<CpuEmulator<Slices::Four>>, name, program};
    case Slices::Eight:
        return AnyEmulator{std::in_place_type<CpuEmulator<Slices::Eight>>, name, program};
    }
    std::unreachable();
}

// An sc_signal cannot be bound to another sc_signal, so a pin is copied through this module's
// ports.
class Wire : public sc_core::sc_module {
public:
    // Copies `from` to `to` on every change of `from`.
    explicit Wire(const sc_core::sc_module_name& name) : sc_module(name) {
        SC_METHOD(copy);
        sensitive << from_;
        dont_initialize();
    }

    // Returns the input port, bound to the pin being copied.
    [[nodiscard]] sc_core::sc_in<std::uint8_t>& from() { return from_; }
    // Returns the output port, bound to the pin the copy is written to.
    [[nodiscard]] sc_core::sc_out<std::uint8_t>& to() { return to_; }

private:
    void copy() { to_.write(from_.read()); }

    sc_core::sc_in<std::uint8_t> from_;
    sc_core::sc_out<std::uint8_t> to_;
};

// Models one CPU or one brick with its clock and pins, and a monitor that passes each transaction
// to the sink.
class Node : public sc_core::sc_module {
public:
    // Binds the model's ports to this module's signals here, so the model cannot be left unbound.
    Node(const sc_core::sc_module_name& name, const Unit& unit, const Program& program, Sink sink)
        : sc_module(name), cpu_(make_emulator(unit, "cpu", program)), sink_(std::move(sink)) {
        std::visit(
            [this](auto& cpu) {
                cpu.clk()(clk_);
                cpu.pins_in()(pins_in_);
                cpu.pins_out()(pins_out_);
                cpu.transactions()(trace_);
            },
            cpu_);
        SC_THREAD(monitor);
    }

    // Returns the clock input, bound to the CPU's clock.
    [[nodiscard]] sc_core::sc_in<bool>& clk() { return clk_; }
    // Returns the input pins, which the caller writes before the cycles run.
    [[nodiscard]] sc_core::sc_signal<std::uint8_t>& pins_in() { return pins_in_; }
    // Returns the output pins, which the CPU writes on each cycle that runs.
    [[nodiscard]] sc_core::sc_signal<std::uint8_t>& pins_out() { return pins_out_; }

private:
    void monitor() {
        for (;;) {
            sink_(trace_.read());
        }
    }

    sc_core::sc_in<bool> clk_;
    sc_core::sc_signal<std::uint8_t> pins_in_;
    sc_core::sc_signal<std::uint8_t> pins_out_;
    sc_core::sc_fifo<Transaction> trace_{"trace", kTraceDepth};
    AnyEmulator cpu_;
    Sink sink_;
};

// SystemC prints its banner in sc_elab_and_sim, before sc_main runs. Setting the variable
// during static initialisation is the only point early enough to hide it.
inline const bool kBannerSetting = [] noexcept {
    // The buffer is one byte longer than the value, which needs room for the terminating NUL.
    std::array<char, 2> value{};
    return get_or_set_env<true>("SYSTEMC_DISABLE_COPYRIGHT_MESSAGE", "1", value).has_value();
}();

// Runs `cycles` rising edges of the clock. SystemC allows one sc_start per process, so a run
// is not repeated in the same process.
inline void run_cycles(std::uint64_t cycles) {
    if (0 == cycles) {
        return;
    }
    // Stopping half a period after the last edge runs exactly `cycles` edges, which fixes the
    // length of the trace.
    const double last_edge_ps = static_cast<double>(cycles - 1) * kPeriodPs;
    sc_core::sc_start(last_edge_ps + kHalfPeriodPs, sc_core::SC_PS);
}

}  // namespace pe
