// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The brick's eFPGA, the counterpart of src/brick/efpga.rs. The fabric is four LUT4 cells, each
// with an optional output register, and a switch matrix over a 16-line bus. Its configuration is a
// 176-bit scan chain, laid out as docs/brick_model.md section 4 describes. The serial client turns
// two fabric outputs into requests on shared-SRAM arbiter client 2. This header has no SystemC
// dependency.
#pragma once

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <utility>
#include <vector>

#include "bridge.h"
#include "described_error.h"
#include "error.h"
#include "result.h"

namespace pe {

// Holds the LUT4 cells of the fabric.
inline constexpr std::size_t kLuts = 4;
// Holds the inputs of one LUT4 cell.
inline constexpr std::size_t kLutInputs = 4;
// Holds the truth-table bits of one LUT, one for each combination of its inputs.
inline constexpr std::size_t kTruthBits = 16;
// Holds the width of one bus select, which names one of the 16 bus lines.
inline constexpr std::size_t kSelectBits = 4;
// Holds the configuration bits of one LUT: the truth table, four input selects and the register
// bit.
inline constexpr std::size_t kLutBits = kTruthBits + (kLutInputs * kSelectBits) + 1;
// Holds the bit where the first input select of a LUT starts, which follows its truth table.
inline constexpr std::size_t kSelectAt = kTruthBits;
// Holds the bit of a LUT that chooses its registered output.
inline constexpr std::size_t kRegisteredAt = kSelectAt + (kLutInputs * kSelectBits);
// Holds the lines of the bus that the switch matrix selects from.
inline constexpr std::size_t kBusLines = std::size_t{1} << kSelectBits;
// Holds the external inputs and outputs of a fabric, one bit each.
inline constexpr std::size_t kExtInputs = 8;
inline constexpr std::size_t kExtOutputs = 8;
// Holds the internal inputs, which are the serial client's busy and rsp_bit.
inline constexpr std::size_t kInternalInputs = 2;
// Holds the internal outputs, which are the serial client's bit_in, shift and go.
inline constexpr std::size_t kInternalOutputs = 3;
// Holds the first route field, which comes after the LUT bits.
inline constexpr std::size_t kRouteBase = kLuts * kLutBits;
// Holds the length of the configuration chain: the LUT bits and one route per output.
inline constexpr std::size_t kCfgBits =
    kRouteBase + ((kExtOutputs + kInternalOutputs) * kSelectBits);

// Name the bus lines. Line 0 is zero, lines 1 to 8 are the external inputs, lines 9 to 12 are the
// LUT values, lines 13 and 14 are the internal inputs and line 15 is zero.
inline constexpr std::size_t kLineExt = 1;
inline constexpr std::size_t kLineLut = 9;
inline constexpr std::size_t kLineBusy = 13;
inline constexpr std::size_t kLineRsp = 14;

// Index the internal inputs and outputs. The internal inputs are busy and rsp_bit. The internal
// outputs are bit_in, shift and go.
inline constexpr std::size_t kInBusy = 0;
inline constexpr std::size_t kInRsp = 1;
inline constexpr std::size_t kBitIn = 0;
inline constexpr std::size_t kShift = 1;
inline constexpr std::size_t kGo = 2;

// Holds the bus that the switch matrix selects from.
using Bus = std::uint16_t;
// Holds the value of each LUT cell.
using LutValues = std::uint8_t;
// Holds the internal inputs of the fabric: busy, then rsp_bit.
using InternalIn = std::array<bool, kInternalInputs>;
// Holds the configuration bits in scan order, where bit 0 is the first bit shifted in.
using ConfigBits = std::vector<std::uint8_t>;

// Returns bit `index` of `value`.
constexpr bool bit_of(std::uint32_t value, std::size_t index) noexcept {
    return 0U != ((value >> index) & 1U);
}

namespace detail {

// Allocate once so neither scan shifts nor configuration updates allocate.
[[nodiscard]] constexpr ConfigBits zero_config() {
    ConfigBits bits;
    bits.reserve(kCfgBits);
    for (std::size_t bit = 0; bit < kCfgBits; ++bit) {
        bits.push_back(0);
    }
    return bits;
}

// Packs the external inputs, LUT values and internal pins on the switch matrix bus.
constexpr Bus make_bus(std::uint8_t ext_in, const InternalIn& int_in, LutValues luts) noexcept {
    return static_cast<Bus>((static_cast<unsigned>(ext_in) << kLineExt) |
                            (static_cast<unsigned>(luts) << kLineLut) |
                            (static_cast<unsigned>(std::get<kInBusy>(int_in)) << kLineBusy) |
                            (static_cast<unsigned>(std::get<kInRsp>(int_in)) << kLineRsp));
}

// Callers derive offsets from the fabric layout and validate indices from the public API.
constexpr bool config_bit(const ConfigBits& bits, std::size_t offset) noexcept {
    return *(bits.begin() + static_cast<ConfigBits::difference_type>(offset)) != 0;
}

constexpr void set_config_bit(ConfigBits& bits, std::size_t offset, bool value) noexcept {
    *(bits.begin() + static_cast<ConfigBits::difference_type>(offset)) =
        static_cast<std::uint8_t>(value);
}

// Returns the kSelectBits-bit field that starts at bit `at` of the configuration, least significant
// bit first.
constexpr std::size_t field(const ConfigBits& bits, std::size_t at) noexcept {
    std::size_t value = 0;
    for (std::size_t bit = 0; bit < kSelectBits; ++bit) {
        if (config_bit(bits, at + bit)) {
            value |= std::size_t{1} << bit;
        }
    }
    return value;
}

// Returns the bus line that routes to output `output`, where outputs 0 to 7 are external and 8 to
// 10 are internal.
constexpr std::size_t route_at(const ConfigBits& bits, std::size_t output) noexcept {
    return field(bits, kRouteBase + (output * kSelectBits));
}

// Returns the output of LUT `lut` for the bus `bus`: the truth-table bit that its four selected
// inputs address, with input k at weight 2^k.
// NOLINTNEXTLINE(bugprone-easily-swappable-parameters)
constexpr bool lut_comb(const ConfigBits& bits, std::size_t lut, Bus bus) noexcept {
    const std::size_t base = lut * kLutBits;
    std::size_t index = 0;
    for (std::size_t input = 0; input < kLutInputs; ++input) {
        const std::size_t line = field(bits, base + kSelectAt + (input * kSelectBits));
        if (bit_of(bus, line)) {
            index |= std::size_t{1} << input;
        }
    }
    return config_bit(bits, base + index);
}

// Returns whether LUT `lut` drives its output through its register.
constexpr bool is_registered(const ConfigBits& bits, std::size_t lut) noexcept {
    return config_bit(bits, (lut * kLutBits) + kRegisteredAt);
}

}  // namespace detail

// Holds what the fabric drives in one clock.
struct FabricOutputs {
    // Holds the external outputs, with bit j on `ext_out[j]`.
    std::uint8_t ext = 0;
    // Holds the internal outputs: bit_in, shift and go of the serial client, in that order.
    std::array<bool, kInternalOutputs> internal{};
};

// Holds the scan-chain pins of one fabric in one clock: cfg_shift, cfg_in and cfg_update of
// br_efpga.
struct ConfigPins {
    // Shifts `bit` into the chain on this edge.
    bool shift = false;
    // Holds the bit that a shift takes in.
    bool bit = false;
    // Copies the chain into the configuration on this edge.
    bool update = false;
};

// Holds the brick's fabric: the scan chain, the active configuration and the LUT registers. It
// starts in the all-zero state, which drives zero everywhere. Construction allocates the scan
// chain and active bits; clocking and reading outputs do not allocate. Reassign a moved-from
// fabric before clocking it or reading its outputs.
class Fabric {
public:
    // Returns the outputs in this clock. A LUT input reads only the registered LUT values, so no
    // configuration makes a combinational loop. A routed output takes a LUT's combinational value
    // when the LUT's register bit is clear.
    [[nodiscard]] constexpr FabricOutputs outputs(std::uint8_t ext_in,
                                                  const InternalIn& int_in) const noexcept {
        const Bus inputs = detail::make_bus(ext_in, int_in, lut_reg_);
        LutValues lut_values = 0;
        for (std::size_t lut = 0; lut < kLuts; ++lut) {
            const bool value = detail::is_registered(cfg_, lut)
                                   ? bit_of(lut_reg_, lut)
                                   : detail::lut_comb(cfg_, lut, inputs);
            lut_values = static_cast<LutValues>(lut_values | (static_cast<unsigned>(value) << lut));
        }
        const Bus routed = detail::make_bus(ext_in, int_in, lut_values);
        FabricOutputs result;
        for (std::size_t output = 0; output < kExtOutputs; ++output) {
            if (bit_of(routed, detail::route_at(cfg_, output))) {
                result.ext = static_cast<std::uint8_t>(result.ext | (1U << output));
            }
        }
        const auto internal = [this, routed](std::size_t pin) {
            return bit_of(routed, detail::route_at(cfg_, kExtOutputs + pin));
        };
        std::get<kBitIn>(result.internal) = internal(kBitIn);
        std::get<kShift>(result.internal) = internal(kShift);
        std::get<kGo>(result.internal) = internal(kGo);
        return result;
    }

    // Advances the fabric by one clock. The LUT registers take this clock's LUT values, computed
    // from the configuration before the edge. The scan chain shifts, or the configuration copies
    // it, as `pins` say. An update copies the chain as it was before this edge.
    constexpr void clock(std::uint8_t ext_in, const InternalIn& int_in,
                         const ConfigPins& pins) noexcept {
        const Bus inputs = detail::make_bus(ext_in, int_in, lut_reg_);
        LutValues next = 0;
        for (std::size_t lut = 0; lut < kLuts; ++lut) {
            if (detail::lut_comb(cfg_, lut, inputs)) {
                next = static_cast<LutValues>(next | (1U << lut));
            }
        }
        if (pins.update) {
            std::ranges::copy(chain_, cfg_.begin());
        }
        if (pins.shift) {
            std::move_backward(chain_.begin(), chain_.end() - 1, chain_.end());
            chain_.front() = static_cast<std::uint8_t>(pins.bit);
        }
        lut_reg_ = next;
    }

private:
    ConfigBits chain_ = detail::zero_config();
    ConfigBits cfg_ = detail::zero_config();
    LutValues lut_reg_{};
};

// Lists the reasons a fabric configuration is refused. Each one has its text in ErrorMessages.
enum class FabricError : std::uint8_t {
    LutOutOfRange,
    ExtOutputOutOfRange,
    IntOutputOutOfRange,
    BusLineOutOfRange,
};

template <>
struct ErrorMessages<FabricError> {
    static constexpr auto kTable = std::to_array<Message<FabricError>>({
        {.kind = FabricError::LutOutOfRange, .text = "LUT is not one of the fabric's LUTs"},
        {.kind = FabricError::ExtOutputOutOfRange,
         .text = "external output is not one of the fabric's outputs"},
        {.kind = FabricError::IntOutputOutOfRange,
         .text = "internal output is not one of the serial client's outputs"},
        {.kind = FabricError::BusLineOutOfRange, .text = "bus line does not exist"},
    });
};

using FabricResult = Result<void, DescribedError<FabricError>>;

// Builds a fabric configuration by LUT and route, so a caller does not compute bit positions. The
// bits are in scan order, so bit 0 is the first bit of the configuration. A refused setting leaves
// the configuration as it was. Construction allocates the bit storage. Reassign a moved-from
// configuration before using it.
class FabricConfig {
public:
    // Sets LUT `index` to the truth table `truth`, with input k taking bus line `inputs[k]`. The
    // output is registered when `registered` is set and combinational otherwise. Fails if `index`
    // or a bus line is out of range.
    [[nodiscard]] constexpr FabricResult lut(std::size_t index,
                                             const std::array<std::uint8_t, kLutInputs>& inputs,
                                             std::uint16_t truth, bool registered) noexcept {
        if (index >= kLuts) {
            return std::unexpected(DescribedError{FabricError::LutOutOfRange});
        }
        for (const std::uint8_t line : inputs) {
            if (line >= kBusLines) {
                return std::unexpected(DescribedError{FabricError::BusLineOutOfRange});
            }
        }
        const std::size_t base = index * kLutBits;
        for (std::size_t bit = 0; bit < kTruthBits; ++bit) {
            detail::set_config_bit(bits_, base + bit, bit_of(truth, bit));
        }
        std::size_t select = base + kSelectAt;
        for (const std::uint8_t line : inputs) {
            set_field(select, line);
            select += kSelectBits;
        }
        detail::set_config_bit(bits_, base + kRegisteredAt, registered);
        return {};
    }

    // Routes bus line `line` to external output `output` (0 to 7). Fails if `output` or `line` is
    // out of range.
    [[nodiscard]] constexpr FabricResult route_ext(std::size_t output, std::uint8_t line) noexcept {
        if (output >= kExtOutputs) {
            return std::unexpected(DescribedError{FabricError::ExtOutputOutOfRange});
        }
        if (line >= kBusLines) {
            return std::unexpected(DescribedError{FabricError::BusLineOutOfRange});
        }
        set_field(kRouteBase + (output * kSelectBits), line);
        return {};
    }

    // Routes bus line `line` to internal output `output`: 0 drives bit_in, 1 shift and 2 go. Fails
    // if `output` or `line` is out of range.
    [[nodiscard]] constexpr FabricResult route_int(std::size_t output, std::uint8_t line) noexcept {
        if (output >= kInternalOutputs) {
            return std::unexpected(DescribedError{FabricError::IntOutputOutOfRange});
        }
        if (line >= kBusLines) {
            return std::unexpected(DescribedError{FabricError::BusLineOutOfRange});
        }
        set_field(kRouteBase + ((kExtOutputs + output) * kSelectBits), line);
        return {};
    }

    // Returns the configuration bits, bit 0 first.
    [[nodiscard]] constexpr const ConfigBits& bits() const noexcept { return bits_; }

private:
    // Writes the select `line` at bit `at`, least significant bit first. The caller checks that
    // `line` names a bus line.
    constexpr void set_field(std::size_t at, std::uint8_t line) noexcept {
        for (std::size_t bit = 0; bit < kSelectBits; ++bit) {
            detail::set_config_bit(bits_, at + bit, bit_of(line, bit));
        }
    }

    ConfigBits bits_ = detail::zero_config();
};

// Holds the phase of the serial client.
enum class SerialPhase : std::uint8_t {
    // Shifts the command in and waits for `go` to rise.
    Idle,
    // The command is presented to the arbiter, and the client waits for the grant.
    Issue,
    // The grant is given, and the client waits for the response.
    Wait,
};

// Models the serial link from the fabric to shared-SRAM arbiter client 2. While idle, each
// shift takes one bit into the command and moves the response out by one bit. A rising `go` on an
// idle client sends the command, and the client is busy until it has the response.
class SerialClient {
public:
    // Holds the width of a command, which is a write bit, a 6-bit address and 16 bits of data.
    static constexpr unsigned kCmdBits = 23;
    static constexpr std::uint32_t kCmdMask = (1U << kCmdBits) - 1U;
    static constexpr unsigned kWriteBit = 22;
    static constexpr unsigned kAddrShift = 16;
    static constexpr unsigned kAddrBits = 6;
    static constexpr std::uint32_t kAddrMask = (1U << kAddrBits) - 1U;
    // Holds the top bit of a response, which the fabric reads as rsp_bit.
    static constexpr std::uint16_t kRspTop = static_cast<std::uint16_t>(1U << (kHalfBits - 1U));

    // Returns whether the client is busy, which the fabric reads as `busy`.
    [[nodiscard]] constexpr bool busy() const { return SerialPhase::Idle != phase_; }

    // Returns the top bit of the response, which the fabric reads as `rsp_bit`.
    [[nodiscard]] constexpr bool rsp_bit() const { return 0 != (rsp_ & kRspTop); }

    // Returns the request that the client presents in this clock, if it is issuing one.
    [[nodiscard]] constexpr std::optional<Request> request() const {
        if (SerialPhase::Issue != phase_) {
            return std::nullopt;
        }
        return Request{
            .write = bit_of(cmd_, kWriteBit),
            .addr = static_cast<std::uint8_t>((cmd_ >> kAddrShift) & kAddrMask),
            .wdata = static_cast<std::uint16_t>(cmd_),
        };
    }

    // Advances the client by one clock. `fabric` holds the fabric's internal outputs, which are
    // bit_in, shift and go. `granted` says whether arbiter client 2 was granted in this clock, and
    // `response` is its response, if any.
    constexpr void clock(const std::array<bool, kInternalOutputs>& fabric, bool granted,
                         std::optional<std::uint16_t> response) noexcept {
        const bool go_edge = std::get<kGo>(fabric) && !go_;
        go_ = std::get<kGo>(fabric);
        switch (phase_) {
        case SerialPhase::Idle:
            if (std::get<kShift>(fabric)) {
                cmd_ = ((cmd_ << 1U) | static_cast<std::uint32_t>(std::get<kBitIn>(fabric))) &
                       kCmdMask;
                rsp_ = static_cast<std::uint16_t>(rsp_ << 1U);
            }
            if (go_edge) {
                phase_ = SerialPhase::Issue;
            }
            break;
        case SerialPhase::Issue:
            if (granted) {
                phase_ = SerialPhase::Wait;
            }
            break;
        case SerialPhase::Wait:
            if (response) {
                rsp_ = *response;
                phase_ = SerialPhase::Idle;
            }
            break;
        }
    }

private:
    SerialPhase phase_ = SerialPhase::Idle;
    // Holds `go` as the last clock saw it, so that a rising edge can be found.
    bool go_ = false;
    std::uint32_t cmd_ = 0;
    std::uint16_t rsp_ = 0;
};

}  // namespace pe
