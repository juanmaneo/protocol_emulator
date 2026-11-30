// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Failures are returned as Result<T, Error>, never thrown. The message is held inline
// in a StaticString, so reporting a failure cannot fail for lack of memory. The stderr text must
// match the Rust binary, so context is added as the error travels up, outermost first, as
// anyhow's `{:#}` prints it. A library failure is an enum with an exhaustive switch for its
// message (see ParseError in hexfile.h), so a new enumerator without a message does not compile.
#pragma once

#include <algorithm>
#include <array>
#include <charconv>
#include <cstddef>
#include <format>
#include <limits>
#include <span>
#include <string_view>
#include <utility>
// The POSIX strerror_r is not guaranteed by <cstring>, so the global C header is included directly.
#include <string.h>

namespace pe {

inline constexpr std::string_view kTruncationMark = "...";

// Holds text of at most N characters, stored inline in a std::array. Text that does not fit is
// cut: the result keeps its first N - 3 characters and ends with kTruncationMark, so a reader
// can see that something is missing.
template <std::size_t N>
class StaticString {
    static_assert(N > kTruncationMark.size(), "no room for text before the truncation mark");

public:
    // The default constructor gives empty text, so a StaticString can be declared before it is
    // filled.
    constexpr StaticString() = default;

    // Holds `text`, cut as append cuts it. Copying into the array is what lets a message be
    // built at compile time without allocating.
    constexpr explicit StaticString(std::string_view text) { append(text); }

    // Appends one character, cut the same way as append(std::string_view) cuts text.
    constexpr void append(char c) { append(std::string_view{&c, 1}); }

    // Appends `text`, cut the same way as the constructor. Once cut, the text ends with the
    // mark, and a further append leaves it unchanged.
    constexpr void append(std::string_view text) {
        if (size_ + text.size() <= N) {
            std::ranges::copy(text, tail().begin());
            size_ += text.size();
            return;
        }
        constexpr std::size_t kKept = N - kTruncationMark.size();
        if (size_ < kKept) {
            std::ranges::copy(text.substr(0, kKept - size_), tail().begin());
        }
        std::ranges::copy(kTruncationMark, std::span{data_}.subspan(kKept).begin());
        size_ = N;
    }

    // Returns a view of the text. The view is valid only while this StaticString lives, so the
    // conversion is explicit: an implicit one would let the view outlive the text unnoticed.
    constexpr explicit operator std::string_view() const noexcept { return {data_.data(), size_}; }

private:
    [[nodiscard]] constexpr std::span<char> tail() { return std::span{data_}.subspan(size_); }

    std::array<char, N> data_{};
    std::size_t size_ = 0;
};

// Each Error message holds at most this many characters. A longer message is cut, as StaticString
// cuts it.
inline constexpr std::size_t kMessageCapacity = 512;

// Formats into a StaticString of N characters. Text that does not fit is cut as append cuts
// it, so formatting never allocates.
template <std::size_t N, typename... Args>
[[nodiscard]] StaticString<N> format_static(std::format_string<Args...> fmt, Args&&... args) {
    std::array<char, N> buffer{};
    const auto size =
        static_cast<std::size_t>(std::format_to_n(buffer.data(), static_cast<std::ptrdiff_t>(N),
                                                  fmt, std::forward<Args>(args)...)
                                     .size);
    if (size <= N) {
        return StaticString<N>{std::string_view{buffer.data(), size}};
    }
    StaticString<N> text{std::string_view{buffer.data(), N - kTruncationMark.size()}};
    text.append(kTruncationMark);
    return text;
}

// An int needs this many characters in decimal, sign included. from_os writes the error number
// into a buffer this size, so no allocation is needed.
inline constexpr std::size_t kIntChars =
    static_cast<std::size_t>(std::numeric_limits<int>::digits10) + 2U;

// The C library may not name an OS error, so from_os falls back to this text and still returns a
// message.
inline constexpr std::string_view kUnknownOsError = "unknown error";

namespace detail {

// Two strerror_r signatures exist, and the C library picks one, so there is an overload for each.
// The GNU one (glibc, selected by g++) returns the message, which may not be in the buffer. The
// POSIX one (musl) returns 0 and fills the buffer, or returns an error number.
[[nodiscard]] inline std::string_view os_message(const char* message, const char* /*buffer*/) {
    return message;
}

[[nodiscard]] inline std::string_view os_message(int status, const char* buffer) {
    return 0 == status ? std::string_view{buffer} : kUnknownOsError;
}

}  // namespace detail

// An Error is a failure that leaves the library. Its message is stored inline, as the file comment
// explains.
class Error {
public:
    // Holds `text` as the message, cut as StaticString cuts it.
    constexpr explicit Error(std::string_view text) : message_(text) {}

    // Returns the error with `context` in front of its message: "context: message".
    [[nodiscard]] constexpr Error with_context(std::string_view context) const {
        Error out{context};
        out.message_.append(": ");
        out.message_.append(message());
        return out;
    }

    // Returns the message. The view points into this Error, so it is valid only while the Error
    // lives.
    [[nodiscard]] constexpr std::string_view message() const noexcept {
        return static_cast<std::string_view>(message_);
    }

    // Returns the failure of an OS call, worded as Rust's io::Error displays it: the error text,
    // then its number. The text goes into a stack buffer, so the failure is reported without the
    // heap.
    [[nodiscard]] static Error from_os(int error) {
        std::array<char, kMessageCapacity> text{};
        Error out{detail::os_message(strerror_r(error, text.data(), text.size()), text.data())};
        std::array<char, kIntChars> digits{};
        const auto number = std::to_chars(digits.begin(), digits.end(), error);
        if (std::errc{} != number.ec) {
            return out;
        }
        const auto digit_count = std::char_traits<char>::length(digits.data());
        out.message_.append(" (os error ");
        out.message_.append(std::string_view{digits.data(), digit_count});
        out.message_.append(")");
        return out;
    }

private:
    StaticString<kMessageCapacity> message_;
};

}  // namespace pe
