// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One bridge of a brick: its 64 x 16 SRAM and the four-client arbiter in front of it, as
// rtl/br_sram_arbiter.sv builds them. The cache is not modelled. A grant performs its access on the
// clock edge that ends the grant clock, and its response is visible two clocks later. This header
// has no SystemC dependency, so the tests can run it without the SystemC library.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>

namespace pe {

// Holds the bridges of a brick, in the order North, East, West and South.
inline constexpr std::size_t kBridges = 4;
// Holds the words of one bridge SRAM.
inline constexpr std::size_t kSramWords = 64;
// Holds the bits of one SRAM word. A 32-bit CPU word is two of them, low half first.
inline constexpr unsigned kHalfBits = 16;
// Holds the arbiter clients of one bridge: the CPU (client 0), the two eTPU ports (clients 1 and 2)
// and the eFPGA serial client (client 3).
inline constexpr std::size_t kClients = 4;

// Holds one client's request for one clock.
struct Request {
    // Writes `wdata` to the word, rather than reading it.
    bool write = false;
    // Holds the SRAM word, 0 to 63.
    std::uint8_t addr = 0;
    // Holds the write data, which a read ignores.
    std::uint16_t wdata = 0;
    friend constexpr bool operator==(const Request&, const Request&) = default;
};

// Holds the requests of the clients of one bridge in one clock. A client that does not ask holds
// nothing.
using ClientRequests = std::array<std::optional<Request>, kClients>;

// Holds the request that the arbiter granted in one clock, with the client that presented it.
struct Grant {
    std::size_t client = 0;
    Request request{};
};

// Holds the bridge and the SRAM word of the low half of a CPU word.
struct Location {
    std::size_t bridge = 0;
    std::uint8_t word = 0;
};

// Returns where the 32-bit word at CPU address `addr` lives (docs/brick_model.md section 3). Bits
// 6:5 of the address pick the bridge, and bits 4:0 pick the word pair. The low half is at SRAM word
// 2 * a[4:0] and the high half at the next word.
constexpr Location locate(std::uint8_t addr) {
    constexpr unsigned kBridgeShift = 5;
    constexpr unsigned kPairMask = 31;
    return Location{
        .bridge = static_cast<std::size_t>(addr >> kBridgeShift),
        .word = static_cast<std::uint8_t>((addr & kPairMask) << 1U),
    };
}

// Returns the SRAM word that eTPU and bridge addresses name. They are 6-bit word addresses that
// wrap modulo the SRAM size.
constexpr std::uint8_t wrap_sram(std::size_t addr) {
    return static_cast<std::uint8_t>(addr % kSramWords);
}

// Models one bridge: its SRAM and the arbiter registers that pick the next grant.
class Bridge {
public:
    // Returns the word at `addr`, without an access.
    [[nodiscard]] constexpr std::uint16_t word(std::uint8_t addr) const { return sram_.at(addr); }
    // Sets the word at `addr` without an access, so a test can preload the SRAM.
    constexpr void set_word(std::uint8_t addr, std::uint16_t value) { sram_.at(addr) = value; }

    // Returns the request that the round robin grants: the first requesting client, counting from
    // the round-robin start and wrapping after the last client.
    [[nodiscard]] constexpr std::optional<Grant> arbitrate(const ClientRequests& requests) const {
        for (std::size_t offset = 0; offset < kClients; ++offset) {
            const std::size_t client = (rr_start_ + offset) % kClients;
            const std::optional<Request>& request = requests.at(client);
            if (request) {
                return Grant{.client = client, .request = *request};
            }
        }
        return std::nullopt;
    }

    // Returns the response for `client` in this clock, or nothing if that client has none.
    [[nodiscard]] constexpr std::optional<std::uint16_t> response(std::size_t client) const {
        if (responding_ && *responding_ == client) {
            return rdata_;
        }
        return std::nullopt;
    }

    // Advances the bridge by one clock. `grant` is the request that the arbiter granted in this
    // clock. A write commits on this edge, and a read returns the word as it is now.
    constexpr void clock(const std::optional<Grant>& grant) {
        rdata_ = sram_out_;
        responding_ = granted_;
        granted_ = grant ? std::optional<std::size_t>{grant->client} : std::nullopt;
        if (grant) {
            const std::uint8_t addr = grant->request.addr;
            if (grant->request.write) {
                sram_.at(addr) = grant->request.wdata;
            }
            sram_out_ = sram_.at(addr);
            rr_start_ = (grant->client + 1) % kClients;
        }
    }

private:
    std::array<std::uint16_t, kSramWords> sram_{};
    // Holds the client that the round robin tries first.
    std::size_t rr_start_ = 0;
    // Holds the client granted in the last clock, whose access is in the SRAM now.
    std::optional<std::size_t> granted_;
    // Holds the client whose response is visible in this clock.
    std::optional<std::size_t> responding_;
    // Holds the word on the SRAM output, which the access of the last grant put there.
    std::uint16_t sram_out_ = 0;
    // Holds the response data, captured one clock after the SRAM output.
    std::uint16_t rdata_ = 0;
};

}  // namespace pe
