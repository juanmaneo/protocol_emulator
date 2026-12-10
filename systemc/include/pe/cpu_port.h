// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The CPU's data memory in a brick. A 32-bit access is two 16-bit SRAM accesses on client 0 of the
// bridge that holds the word, low half first. The access completes when the high half responds, so
// EX stalls until then. This is the counterpart of src/brick/port.rs.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <utility>

#include "bridge.h"
#include "machine.h"

namespace pe {

// Holds one request and the bridge it goes to.
struct BridgeRequest {
    std::size_t bridge = 0;
    Request request{};
    friend constexpr bool operator==(const BridgeRequest&, const BridgeRequest&) = default;
};

// Holds the CPU's data memory. It presents at most one request per clock, and the brick grants it
// through the bridge arbiters. `Machine` takes it as its memory, so it names kHasMemory.
class CpuPort {
public:
    static constexpr bool kHasMemory = true;

    // Starts a clock with the response that each bridge gives client 0 in this clock. It also
    // drops the request of the last clock.
    constexpr void
    begin_cycle(const std::array<std::optional<std::uint16_t>, kBridges>& responses) {
        responses_ = responses;
        request_ = std::nullopt;
    }

    // Returns the request that the CPU presents in this clock, if any.
    [[nodiscard]] constexpr std::optional<BridgeRequest> request() const { return request_; }

    // Records whether the arbiter granted the request presented in this clock. A granted request
    // moves the access on to its response.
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
        case Phase::Idle: {
            const Location at = locate(request.addr);
            bridge_ = at.bridge;
            word_ = at.word;
            write_ = request.write;
            wdata_ = request.wdata;
            request_ = half(0);
            return std::nullopt;
        }
        case Phase::WaitLow: {
            const std::optional<std::uint16_t> low = responses_.at(bridge_);
            if (!low) {
                return std::nullopt;
            }
            low_ = *low;
            phase_ = Phase::IssueHigh;
            request_ = half(1);
            return std::nullopt;
        }
        case Phase::IssueHigh:
            request_ = half(1);
            return std::nullopt;
        case Phase::WaitHigh: {
            const std::optional<std::uint16_t> high = responses_.at(bridge_);
            if (!high) {
                return std::nullopt;
            }
            phase_ = Phase::Idle;
            return (static_cast<std::uint32_t>(*high) << kHalfBits) |
                   static_cast<std::uint32_t>(low_);
        }
        }
        std::unreachable();
    }

private:
    // Holds where one 32-bit access is in its two SRAM accesses.
    enum class Phase : std::uint8_t {
        // No access is in flight, so the next clock requests the low half.
        Idle,
        // The low half is granted, and its response is due.
        WaitLow,
        // The low half has its response, and the high half is to be requested.
        IssueHigh,
        // The high half is granted, and its response is due.
        WaitHigh,
    };

    // Returns the bridge and request for one half of the current access: 0 for the low half and 1
    // for the high.
    [[nodiscard]] constexpr BridgeRequest half(std::size_t index) const {
        return BridgeRequest{
            .bridge = bridge_,
            .request =
                Request{
                    .write = write_,
                    .addr = static_cast<std::uint8_t>(word_ + index),
                    .wdata = static_cast<std::uint16_t>(wdata_ >> (index * kHalfBits)),
                },
        };
    }

    Phase phase_ = Phase::Idle;
    std::size_t bridge_ = 0;
    std::uint8_t word_ = 0;
    bool write_ = false;
    std::uint32_t wdata_ = 0;
    std::uint16_t low_ = 0;
    std::array<std::optional<std::uint16_t>, kBridges> responses_{};
    std::optional<BridgeRequest> request_;
};

}  // namespace pe
