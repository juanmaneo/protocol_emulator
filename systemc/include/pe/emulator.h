// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One model as a SystemC module: a bare CPU or a whole brick. It steps the model on each rising
// clock edge and writes its output pins and one Transaction per cycle.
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

// Runs one model on a clock, with one step per rising edge. `Model` has the stepping interface of
// Machine: set_pins_in, step, pins_out, pc, last_out and last_access.
template <typename Model>
class Emulator : public sc_core::sc_module {
public:
    // The method is sensitive to the rising edge only. dont_initialize keeps it from running at
    // time zero, before any edge.
    Emulator(const sc_core::sc_module_name& name, const Program& program)
        : sc_module(name), model_(program) {
        SC_METHOD(on_clock);
        sensitive << clk_.pos();
        dont_initialize();
    }

    // Returns the clock input. The model steps on its rising edge.
    [[nodiscard]] sc_core::sc_in<bool>& clk() { return clk_; }
    // Returns the input pins. They are read once per rising edge, when the model steps.
    [[nodiscard]] sc_core::sc_in<std::uint8_t>& pins_in() { return pins_in_; }
    // Returns the output pins. They are written after each cycle that runs, and a trapping cycle
    // leaves them unchanged.
    [[nodiscard]] sc_core::sc_out<std::uint8_t>& pins_out() { return pins_out_; }
    // Returns the FIFO that carries one Transaction per cycle, and one more for the trap if there
    // is one.
    [[nodiscard]] sc_core::sc_fifo_out<Transaction>& transactions() { return trace_; }

private:
    // A model keeps clocking after a trap, as a brick's other blocks do, but only the trap is
    // reported, once.
    void on_clock() {
        ++clock_;
        model_.set_pins_in(pins_in_.read());
        const Result<void, Trap> stepped = model_.step();
        if (reported_) {
            return;
        }
        if (!stepped) {
            reported_ = true;
            emit(Transaction{
                .outcome = Outcome::Trapped,
                .cycle = clock_,
                .pc = model_.pc(),
                .pins_out = model_.pins_out(),
                .trap = stepped.error(),
                .out = model_.last_out(),
                .access = model_.last_access(),
            });
            return;
        }
        pins_out_.write(model_.pins_out());
        emit(Transaction{
            .outcome = Outcome::Ran,
            .cycle = clock_,
            .pc = model_.pc(),
            .pins_out = model_.pins_out(),
            .trap = {},
            .out = model_.last_out(),
            .access = model_.last_access(),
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
    Model model_;
    // Counts the rising edges, which are the cycles. A trap is reported in the cycle it happened.
    std::uint64_t clock_ = 0;
    bool reported_ = false;
};

}  // namespace pe
