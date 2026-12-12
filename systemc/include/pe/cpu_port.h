// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The CPU's data memory in a brick. A valid 32-bit access is two 16-bit SRAM accesses on client 0,
// low half first. Out-of-range accesses complete with zero and never alias the SRAM.
#pragma once

#include <cstdint>
#include <optional>

#include "bridge.h"
#include "machine.h"

namespace pe {

// Holds the CPU's data memory. The brick grants its request through the shared SRAM arbiter.
class CpuPort {
public:
    static constexpr bool kHasMemory = true;

    // Starts a clock with the response that the shared SRAM gives client 0, and drops the prior
    // request.
    constexpr void begin_cycle(std::optional<std::uint16_t> response) {
        response_ = response;
        request_.reset();
    }

    // Returns the request that the CPU presents in this clock, if any.
    [[nodiscard]] constexpr std::optional<Request> request() const { return request_; }

    // A granted request moves the access on to its response.
    constexpr void grant(bool granted) {
        if (!granted) {
            return;
        }
        if (Phase::Idle == phase_) {
            phase_ = Phase::WaitLow;
        } else if (Phase::IssueHigh == phase_) {
            phase_ = Phase::WaitHigh;
        }
    }

    // Returns the word that the access completes with, or nothing while it is pending. The caller
    // makes the same call on every clock until the access completes.
    [[nodiscard]] constexpr std::optional<std::uint32_t> access(const MemRequest& request) {
        switch (phase_) {
        case Phase::Idle:
            if (request.addr >= kCpuWords) {
                return 0;
            }
            word_ = static_cast<std::uint8_t>(request.addr << 1U);
            write_ = request.write;
            wdata_ = request.wdata;
            request_ = half(0);
            return std::nullopt;
        case Phase::WaitLow:
            if (!response_) {
                return std::nullopt;
            }
            low_ = *response_;
            phase_ = Phase::IssueHigh;
            request_ = half(1);
            return std::nullopt;
        case Phase::IssueHigh:
            request_ = half(1);
            return std::nullopt;
        case Phase::WaitHigh:
            if (!response_) {
                return std::nullopt;
            }
            phase_ = Phase::Idle;
            return (static_cast<std::uint32_t>(*response_) << kHalfBits) |
                   static_cast<std::uint32_t>(low_);
        }
        std::unreachable();
    }

private:
    static constexpr std::uint8_t kCpuWords = kSramWords / 2;

    enum class Phase : std::uint8_t { Idle, WaitLow, IssueHigh, WaitHigh };

    [[nodiscard]] constexpr Request half(std::uint8_t index) const {
        return Request{
            .write = write_,
            .addr = static_cast<std::uint8_t>(word_ + index),
            .wdata = static_cast<std::uint16_t>(wdata_ >> (index * kHalfBits)),
        };
    }

    Phase phase_ = Phase::Idle;
    std::uint8_t word_ = 0;
    bool write_ = false;
    std::uint32_t wdata_ = 0;
    std::uint16_t low_ = 0;
    std::optional<std::uint16_t> response_;
    std::optional<Request> request_;
};

}  // namespace pe
