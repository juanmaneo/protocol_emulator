// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One protocol emulator as a SystemC module. It steps the Machine on each rising clock edge and
// writes its output pins and one Transaction per cycle.
#pragma once

#include <cstdint>

#include <sysc/communication/sc_event_finder.h>
#include <sysc/communication/sc_fifo_ports.h>
#include <sysc/communication/sc_signal_ports.h>
#include <sysc/kernel/sc_module.h>
#include <sysc/kernel/sc_module_name.h>
#include <sysc/utils/sc_report.h>

#include "machine.h"
#include "result.h"

namespace pe {

// Runs one Machine on a clock, with one step per rising edge.
template <Slices S>
class Emulator : public sc_core::sc_module {
public:
    // The method is sensitive to the rising edge only. dont_initialize keeps it from running at
    // time zero, before any edge.
    Emulator(const sc_core::sc_module_name& name, const Program& program)
        : sc_module(name), machine_(program) {
        SC_METHOD(on_clock);
        sensitive << clk_.pos();
        dont_initialize();
    }

    // Returns the clock input. The machine steps on its rising edge.
    [[nodiscard]] sc_core::sc_in<bool>& clk() { return clk_; }
    // Returns the input pins. They are read once per rising edge, when the machine steps.
    [[nodiscard]] sc_core::sc_in<std::uint8_t>& pins_in() { return pins_in_; }
    // Returns the output pins. They are written after each cycle that runs, and a trapping cycle
    // leaves them unchanged.
    [[nodiscard]] sc_core::sc_out<std::uint8_t>& pins_out() { return pins_out_; }
    // Returns the FIFO that carries one Transaction per cycle, and one more for the trap if there
    // is one.
    [[nodiscard]] sc_core::sc_fifo_out<Transaction>& transactions() { return trace_; }

private:
    void on_clock() {
        if (machine_.trapped()) {
            return;
        }
        machine_.set_pins_in(pins_in_.read());
        const Result<void, Trap> stepped = machine_.step();
        if (!stepped) {
            // A trap does not count as a cycle, so the trapping cycle is the next one.
            emit(Transaction{
                .outcome = Outcome::Trapped,
                .cycle = machine_.cycles() + 1,
                .pc = machine_.pc(),
                .pins_out = machine_.pins_out(),
                .trap = stepped.error(),
            });
            return;
        }
        pins_out_.write(machine_.pins_out());
        emit(Transaction{
            .outcome = Outcome::Ran,
            .cycle = machine_.cycles(),
            .pc = machine_.pc(),
            .pins_out = machine_.pins_out(),
            .trap = {},
        });
    }

    void emit(const Transaction& transaction) {
        if (!trace_.nb_write(transaction)) {
            SC_REPORT_FATAL("pe::Emulator", "trace FIFO is full: the monitor did not drain it");
        }
    }

    sc_core::sc_in<bool> clk_;
    sc_core::sc_in<std::uint8_t> pins_in_;
    sc_core::sc_out<std::uint8_t> pins_out_;
    sc_core::sc_fifo_out<Transaction> trace_;
    Machine<S> machine_;
};

}  // namespace pe
