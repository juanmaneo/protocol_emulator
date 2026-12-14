// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The datapath must match src/slice.rs, its Rust counterpart. The slice count is a template
// parameter so each width is a compile-time constant. bench.h picks one at run time.
#pragma once

#include <array>
#include <cstdint>
#include <optional>
#include <string_view>
#include <utility>

#include "isa.h"
#include "panic.h"

namespace pe {

inline constexpr unsigned kSliceBits = 4;

// The values are the slice counts, so a count chosen at run time converts to the template argument
// without a table. Eight is the 32-bit CPU of the brick. The bare CPU option stops at kMaxSlices.
enum class Slices : std::uint8_t { One = 1, Two = 2, Three = 3, Four = 4, Eight = 8 };

inline constexpr unsigned kMaxSlices = std::to_underlying(Slices::Four);
inline constexpr std::uint32_t kNibbleMask = 0xFU;

struct Operands {
    std::uint32_t r = 0;
    std::uint32_t s = 0;
};

// Logic operations leave C unchanged, so their carry is empty rather than false.
struct AluOut {
    std::uint32_t f = 0;
    std::optional<bool> carry;
};

// Logic operations must leave C alone, so the datapath needs to know which operations set it.
constexpr bool is_arithmetic(AluOp op) {
    return AluOp::Add == op || AluOp::Adc == op || AluOp::Sub == op || AluOp::Sbc == op;
}

namespace detail {

struct NibbleOut {
    std::uint32_t nibble = 0;
    bool carry = false;
};

constexpr NibbleOut slice_alu(AluOp op, Operands operands, bool carry_in) {
    switch (op) {
    case AluOp::Add:
    case AluOp::Adc:
    case AluOp::Sub:
    case AluOp::Sbc: {
        const std::uint32_t sum = operands.r + operands.s + (carry_in ? 1U : 0U);
        return {.nibble = sum & kNibbleMask, .carry = sum > kNibbleMask};
    }
    case AluOp::And:
        return {.nibble = operands.r & operands.s, .carry = carry_in};
    case AluOp::Or:
        return {.nibble = operands.r | operands.s, .carry = carry_in};
    case AluOp::Xor:
        return {.nibble = operands.r ^ operands.s, .carry = carry_in};
    case AluOp::Andn:
        return {.nibble = operands.r & ~operands.s & kNibbleMask, .carry = carry_in};
    }
    std::unreachable();
}

constexpr std::uint32_t nibble(std::uint32_t value, unsigned slice) {
    return (value >> (kSliceBits * slice)) & kNibbleMask;
}

}  // namespace detail

// Models the registers, Q and the ALU of `S` slices. Each slice stores its own nibble of every
// value, as the hardware does. The ALU carries from slice to slice, and the shifts act on the full
// width.
template <Slices S>
class Datapath {
public:
    static constexpr unsigned kSlices = std::to_underlying(S);
    static constexpr std::uint32_t kWidth = kSliceBits * kSlices;
    static constexpr std::uint32_t kMask =
        static_cast<std::uint32_t>((std::uint64_t{1} << kWidth) - 1U);

    // Returns register `index` as one word. The slices hold the nibbles, so no slice has the whole
    // value. An index outside the register file is a bug and panics.
    [[nodiscard]] constexpr std::uint32_t read_reg(std::uint8_t index) const {
        check_register(index);
        std::uint32_t value = 0;
        for (unsigned k = 0; k < kSlices; ++k) {
            value |= static_cast<std::uint32_t>(slices_.at(k).ram.at(index)) << (kSliceBits * k);
        }
        return value;
    }

    // Stores each nibble of `value` in its slice. Bits above the width are dropped, because no
    // slice takes them. An index outside the register file is a bug and panics.
    constexpr void write_reg(std::uint8_t index, std::uint32_t value) {
        check_register(index);
        for (unsigned k = 0; k < kSlices; ++k) {
            slices_.at(k).ram.at(index) = static_cast<std::uint8_t>(detail::nibble(value, k));
        }
    }

    // Returns Q as one word. The ALU operands and the shifts need the full width, but no slice
    // holds more than its nibble.
    [[nodiscard]] constexpr std::uint32_t q() const {
        std::uint32_t value = 0;
        for (unsigned k = 0; k < kSlices; ++k) {
            value |= static_cast<std::uint32_t>(slices_.at(k).q) << (kSliceBits * k);
        }
        return value;
    }

    // Stores `value` as Q. The ALU and the shifts produce Q at full width, so the caller should not
    // have to split it across the slices.
    constexpr void set_q(std::uint32_t value) {
        for (unsigned k = 0; k < kSlices; ++k) {
            slices_.at(k).q = static_cast<std::uint8_t>(detail::nibble(value, k));
        }
    }

    // Shifts the whole word one bit left and drops the top bit. Bits cross slice boundaries
    // (docs/isa.md section 2), so the shift acts on the full width and not on each slice.
    [[nodiscard]] static constexpr std::uint32_t shift_left(std::uint32_t value) {
        return (value << 1U) & kMask;
    }

    // Shifts the whole word one bit right, with a 0 entering at the top. Bits cross slice
    // boundaries (docs/isa.md section 2), so this shift also acts on the full width.
    [[nodiscard]] static constexpr std::uint32_t shift_right(std::uint32_t value) {
        return value >> 1U;
    }

    // Runs `op` on every slice, with the carry rippling up from slice 0. Sub and Sbc invert s,
    // so the adder computes r + ~s + carry_in, and the caller passes a carry of 1 for Sub.
    [[nodiscard]] constexpr AluOut alu(AluOp op, Operands operands, bool carry_in) const {
        const bool invert = AluOp::Sub == op || AluOp::Sbc == op;
        const std::uint32_t s_eff = invert ? (~operands.s & kMask) : operands.s;
        bool carry = carry_in;
        std::uint32_t f = 0;
        for (unsigned k = 0; k < kSlices; ++k) {
            const Operands slice_operands{
                .r = detail::nibble(operands.r, k),
                .s = detail::nibble(s_eff, k),
            };
            const detail::NibbleOut out = detail::slice_alu(op, slice_operands, carry);
            f |= out.nibble << (kSliceBits * k);
            carry = out.carry;
        }
        AluOut result{.f = f, .carry = std::nullopt};
        if (is_arithmetic(op)) {
            result.carry = carry;
        }
        return result;
    }

private:
    static constexpr std::string_view kRegisterPanic = "register index is out of range";

    static constexpr void check_register(std::uint8_t index) {
        if (index >= kNumRegs) {
            panic_exit({.program = "pe::Datapath", .what = kRegisterPanic});
        }
    }

    struct Slice {
        std::array<std::uint8_t, kNumRegs> ram{};
        std::uint8_t q = 0;
    };

    std::array<Slice, kSlices> slices_{};
};

}  // namespace pe
