// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Holds trim, the blank-text rule that the parser and the error tables share, so that both
// agree on what counts as blank.
#pragma once

#include <cstddef>
#include <string_view>

namespace pe {

// Lists the characters that count as blank. One constant means every trim removes the same set.
inline constexpr std::string_view kWhitespace = " \t\n\v\f\r";

// Returns the part of `text` from its first to its last non-whitespace character, or an empty
// view if it is all blank. Callers compare the result with empty() to test for text.
[[nodiscard]] constexpr std::string_view trim(std::string_view text) {
    const std::size_t first = text.find_first_not_of(kWhitespace);
    if (std::string_view::npos == first) {
        return {};
    }
    const std::size_t last = text.find_last_not_of(kWhitespace);
    return text.substr(first, last - first + 1);
}

}  // namespace pe
