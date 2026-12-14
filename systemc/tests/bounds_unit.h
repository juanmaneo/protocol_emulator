// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Public address APIs must panic for programmer errors, not throw a library exception.
#pragma once

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <optional>
#include <string_view>

#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#include "brick.h"
#include "bridge.h"
#include "datapath.h"
#include "machine.h"
#include "panic.h"
#include "report.h"

namespace pe::test {

// A child isolates the intentionally fatal public call. An exception or a signal is not a panic.
inline void expect_bounds_panic(Report& report, void (*operation)(), std::string_view what) {
    if (0 != std::fflush(nullptr)) {
        report.fail("could not flush output before panic test");
        return;
    }
    const pid_t child = fork();
    if (child < 0) {
        report.fail("could not fork panic test");
        return;
    }
    if (0 == child) {
        try {
            operation();
        } catch (...) {
            // The parent distinguishes a leaked exception from the required panic exit status.
            std::_Exit(EXIT_FAILURE);
        }
        std::_Exit(EXIT_SUCCESS);
    }
    int status = 0;
    pid_t waited = waitpid(child, &status, 0);
    while (waited < 0 && EINTR == errno) {
        waited = waitpid(child, &status, 0);
    }
    if (waited != child) {
        report.fail("could not wait for panic test");
        return;
    }
    expect_true(report, WIFEXITED(status) && pe::kPanicStatus == WEXITSTATUS(status), what);
}

inline void sram_bounds_panic_instead_of_throwing(Report& report) {
    constexpr auto kInvalidAddress = static_cast<std::uint8_t>(pe::kSramWords);
    constexpr auto kMaxAddress = std::numeric_limits<std::uint8_t>::max();
    expect_bounds_panic(
        report, [] { static_cast<void>(pe::Bridge{}.word(kInvalidAddress)); },
        "first invalid SRAM read panics");
    expect_bounds_panic(
        report, [] { pe::Bridge{}.set_word(kMaxAddress, 0); }, "maximum invalid SRAM write panics");
    expect_bounds_panic(
        report,
        [] { pe::Bridge{}.clock(pe::Grant{.client = 0, .request = {.addr = kInvalidAddress}}); },
        "invalid SRAM read grant panics");
    expect_bounds_panic(
        report,
        [] {
            pe::Bridge{}.clock(
                pe::Grant{.client = 0, .request = {.write = true, .addr = kMaxAddress}});
        },
        "invalid SRAM write grant panics");
    expect_bounds_panic(
        report,
        [] {
            const auto program = pe::Program::from({});
            if (!program) {
                std::_Exit(EXIT_FAILURE);
            }
            static_cast<void>(pe::Brick{*program}.sram(kMaxAddress));
        },
        "brick SRAM read preserves bounds panic");
    expect_bounds_panic(
        report,
        [] {
            const auto program = pe::Program::from({});
            if (!program) {
                std::_Exit(EXIT_FAILURE);
            }
            pe::Brick{*program}.set_sram(kInvalidAddress, 0);
        },
        "brick SRAM write preserves bounds panic");
}

inline void register_bounds_panic_instead_of_throwing(Report& report) {
    constexpr auto kInvalidRegister = static_cast<std::uint8_t>(pe::kNumRegs);
    constexpr auto kMaxRegister = std::numeric_limits<std::uint8_t>::max();
    expect_bounds_panic(
        report,
        [] { static_cast<void>(pe::Datapath<pe::Slices::Eight>{}.read_reg(kInvalidRegister)); },
        "first invalid register read panics");
    expect_bounds_panic(
        report, [] { pe::Datapath<pe::Slices::One>{}.write_reg(kMaxRegister, 0); },
        "maximum invalid register write panics");
    expect_bounds_panic(
        report,
        [] {
            const auto program = pe::Program::from({});
            if (!program) {
                std::_Exit(EXIT_FAILURE);
            }
            static_cast<void>(pe::Machine<pe::Slices::Eight>{*program}.reg(kMaxRegister));
        },
        "machine register access preserves bounds panic");
}

inline void valid_addresses_retain_their_values(Report& report) {
    pe::Bridge sram;
    for (std::size_t index = 0; index < pe::kSramWords; ++index) {
        const auto address = static_cast<std::uint8_t>(index);
        const auto data = static_cast<std::uint16_t>(index + 1);
        sram.set_word(address, data);
        expect_equal(report, sram.word(address), data, "every valid SRAM address is accessible");
        sram.clock(pe::Grant{.client = 0, .request = {.addr = address}});
        sram.clock(std::nullopt);
        const auto response = sram.response(0);
        expect_true(report, response && data == *response,
                    "every valid SRAM grant returns its word");
    }
    pe::Datapath<pe::Slices::Eight> datapath;
    constexpr std::uint32_t kRegisterPattern = 0xFEDCBA98;
    for (std::size_t index = 0; index < pe::kNumRegs; ++index) {
        const auto reg = static_cast<std::uint8_t>(index);
        datapath.write_reg(reg, kRegisterPattern);
        expect_equal(report, datapath.read_reg(reg), kRegisterPattern,
                     "every valid register retains all slices");
    }
}

}  // namespace pe::test
