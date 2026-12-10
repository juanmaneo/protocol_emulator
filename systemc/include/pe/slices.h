// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The `--slices` option: the datapath width, chosen at run time. Each width is a separate
// template instance (see bench.h); this file only parses the option and checks the range.
#pragma once

#include <array>
#include <cstdint>
#include <expected>
#include <limits>
#include <optional>
#include <string_view>
#include <utility>

#include "datapath.h"
#include "error.h"
#include "hexfile.h"
#include "result.h"

namespace pe {

// The default is two slices, so the registers are 8 bits wide, the width the other models use.
inline constexpr Slices kDefaultSlices = Slices::Two;

// Lists every width the option accepts, in order. slices_from searches it, so a new width only
// has to be added here.
inline constexpr auto kAllSlices =
    std::to_array<Slices>({Slices::One, Slices::Two, Slices::Three, Slices::Four});

// Returns the width with this count, or nothing if no width has it. The option value arrives as a
// number, and this turns it into an enumerator without a cast.
[[nodiscard]] constexpr std::optional<Slices> slices_from(std::uint64_t count) {
    for (const Slices slices : kAllSlices) {
        if (std::to_underlying(slices) == count) {
            return slices;
        }
    }
    return std::nullopt;
}

// Returns the text that names a `--slices` value in an error, so the user sees what was rejected.
[[nodiscard]] inline StaticString<kMessageCapacity> slices_context(std::string_view text) {
    return format_static<kMessageCapacity>("bad --slices value {}", std::string_view{quoted(text)});
}

// Parses the value of the `--slices` option as a decimal number, without a range check, so the
// caller can say which counts it accepts. The error quotes the value.
[[nodiscard]] inline Result<std::uint64_t, Error> parse_slices_number(std::string_view text) {
    const ParseResult value =
        parse_unsigned(text, Radix::Decimal, std::numeric_limits<std::uint64_t>::max());
    if (!value) {
        return std::unexpected(
            value.error().to_error().with_context(std::string_view{slices_context(text)}));
    }
    return *value;
}

// Parses the value of the `--slices` option for the bare CPU, which is decimal and from 1 to
// kMaxSlices. The error quotes the value, so the user sees what was rejected.
[[nodiscard]] inline Result<Slices, Error> parse_slice_count(std::string_view text) {
    const Result<std::uint64_t, Error> count = parse_slices_number(text);
    if (!count) {
        return std::unexpected(count.error());
    }
    const std::optional<Slices> slices = slices_from(*count);
    if (!slices) {
        return std::unexpected(
            Error{std::string_view{format_static<kMessageCapacity>("must be 1 to {}", kMaxSlices)}}
                .with_context(std::string_view{slices_context(text)}));
    }
    return *slices;
}

}  // namespace pe
