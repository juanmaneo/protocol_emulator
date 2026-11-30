// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Each enumerator's message is a string literal in a constexpr table, so reporting an error
// never allocates. The table is checked when DescribedError is instantiated, so an enumerator
// added without a message does not compile.
#pragma once

#include <algorithm>
#include <array>
#include <cstddef>
#include <string_view>
#include <type_traits>

#include <magic_enum/magic_enum.hpp>

#include "error.h"
#include "trim.h"

namespace pe {

// Holds the text for a kind that is not an enumerator. Only a cast can produce such a kind, so no
// real error shows this text.
inline constexpr std::string_view kUnlistedMessage = "unlisted error";

// The error kinds are enums. Naming the constraint once keeps the templates below from disagreeing
// about which types an error may be built from.
template <typename E>
concept ErrorEnum = std::is_enum_v<E>;

// Keeps each text beside its enumerator, so a text cannot land on the wrong enumerator through
// a misplaced position in the list.
template <ErrorEnum E>
struct Message {
    E kind;
    std::string_view text;
};

// Each enum gets a specialisation of ErrorMessages, because an enum cannot hold a table of its own.
template <typename E>
struct ErrorMessages;

// A message must say something, and no two rows may share an enumerator or a text. A repeated
// text is usually a line copied into the table and not changed, so two different failures would
// read the same. Requiring one row per enumerator also catches a missing row, because a repeated
// enumerator would leave another one without a row.
template <ErrorEnum E, std::size_t N>
[[nodiscard]] constexpr bool has_valid_messages(const std::array<Message<E>, N>& messages) {
    if (N != magic_enum::enum_count<E>()) {
        return false;
    }
    return std::ranges::all_of(messages, [&messages](const Message<E>& row) {
        return magic_enum::enum_contains(row.kind) && !trim(row.text).empty() &&
               1 == std::ranges::count(messages, row.kind, &Message<E>::kind) &&
               1 == std::ranges::count(messages, row.text, &Message<E>::text);
    });
}

// A DescribedError is an error kind with a constexpr message. Library code returns it through
// std::unexpected, so a failure never builds a string. to_error() turns it into an Error where
// the text leaves the library.
template <ErrorEnum E>
class DescribedError {
    static_assert(has_valid_messages<E>(ErrorMessages<E>::kTable),
                  "the table needs one row per enumerator, each with a message that is not blank "
                  "or shared");

public:
    // The constructor is explicit, so an enumerator does not become an error by accident where one
    // is expected.
    constexpr explicit DescribedError(E kind) noexcept : kind_(kind) {}

    // Returns the enumerator, so a caller can branch on which failure happened.
    [[nodiscard]] constexpr E kind() const noexcept { return kind_; }

    // Returns the text of the row for the kind. Only a cast can make a kind that no row lists, and
    // that gets kUnlistedMessage instead of a row that does not exist.
    [[nodiscard]] constexpr std::string_view message() const noexcept {
        const auto& table = ErrorMessages<E>::kTable;
        const auto row = std::ranges::find(table, kind_, &Message<E>::kind);
        return row != table.end() ? row->text : kUnlistedMessage;
    }

    // Returns the failure as an Error, the type the CLI prints. This is the point where the text
    // leaves the library.
    [[nodiscard]] constexpr Error to_error() const { return Error{message()}; }

private:
    E kind_;
};

}  // namespace pe
