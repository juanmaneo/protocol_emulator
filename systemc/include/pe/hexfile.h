// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Integer parsing and hex listings. The parser follows Rust's `from_str_radix` and uses its
// error wording, so the C++ and Rust command lines fail with the same messages.
#pragma once

#include <array>
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <expected>
#include <filesystem>
#include <fstream>
#include <istream>
#include <limits>
#include <optional>
#include <string>
#include <string_view>
#include <system_error>
#include <utility>
#include <vector>

#include "described_error.h"
#include "error.h"
#include "isa.h"
#include "machine.h"
#include "result.h"
#include "trim.h"

namespace pe {

using Words = std::vector<std::uint16_t>;

// Names the base a number is parsed in. Each enumerator's value is its base, so parsing can use
// the value directly.
enum class Radix : std::uint8_t { Decimal = 10, Hex = 16 };

// Lists the reasons a number fails to parse. Each one has its text in ErrorMessages.
enum class ParseError : std::uint8_t { Empty, InvalidDigit, Overflow };

// The texts are the ones Rust's from_str_radix prints, so both binaries report a bad number
// the same way.
template <>
struct ErrorMessages<ParseError> {
    static constexpr auto kTable = std::to_array<Message<ParseError>>({
        {.kind = ParseError::Empty, .text = "cannot parse integer from empty string"},
        {.kind = ParseError::InvalidDigit, .text = "invalid digit found in string"},
        {.kind = ParseError::Overflow, .text = "number too large to fit in target type"},
    });
};

using ParseResult = Result<std::uint64_t, DescribedError<ParseError>>;

// Listing words and pins-in values may carry a lowercase "0x" prefix.
inline constexpr std::string_view kHexPrefix = "0x";

// Returns the value of `c` as a digit of `radix`, or nothing if it is not one. Letters are digits
// from ten up, in either case, as Rust's from_str_radix accepts them.
constexpr std::optional<unsigned> digit_value(char c, Radix radix) {
    constexpr unsigned kFirstLetterDigit = 10;
    unsigned value = 0;
    if (c >= '0' && c <= '9') {
        value = static_cast<unsigned>(c - '0');
    } else if (c >= 'a' && c <= 'z') {
        value = static_cast<unsigned>(c - 'a') + kFirstLetterDigit;
    } else if (c >= 'A' && c <= 'Z') {
        value = static_cast<unsigned>(c - 'A') + kFirstLetterDigit;
    } else {
        return std::nullopt;
    }
    if (value >= std::to_underlying(radix)) {
        return std::nullopt;
    }
    return value;
}

// Parses an optional '+' and then digits in `radix`, and fails above `limit`. The overflow
// check runs before each multiply, so a long number is reported rather than wrapped around.
constexpr ParseResult parse_unsigned(std::string_view text, Radix radix, std::uint64_t limit) {
    if (text.empty()) {
        return std::unexpected(DescribedError{ParseError::Empty});
    }
    if (text.starts_with('+')) {
        text.remove_prefix(1);
    }
    if (text.empty()) {
        return std::unexpected(DescribedError{ParseError::InvalidDigit});
    }
    const std::uint64_t base = std::to_underlying(radix);
    std::uint64_t value = 0;
    for (const char c : text) {
        const std::optional<unsigned> digit = digit_value(c, radix);
        if (!digit) {
            return std::unexpected(DescribedError{ParseError::InvalidDigit});
        }
        // Checks the next value against the limit without computing it, because that could
        // overflow.
        if (*digit > limit || value > (limit - *digit) / base) {
            return std::unexpected(DescribedError{ParseError::Overflow});
        }
        value = (value * base) + *digit;
    }
    return value;
}

// Returns the instruction text of a listing line: everything before a '#' comment, trimmed.
constexpr std::string_view code_of(std::string_view line) {
    return trim(line.substr(0, line.find('#')));
}

// Returns the lowercase hex digit for `digit`, which must be below 16. Lowercase matches the
// \u{..} escapes that Rust writes.
constexpr char hex_digit(unsigned digit) {
    constexpr unsigned kFirstLetterDigit = 10;
    const unsigned code =
        digit < kFirstLetterDigit ? '0' + digit : 'a' + (digit - kFirstLetterDigit);
    return static_cast<char>(code);
}

// Quotes `text` as Rust's `{:?}` quotes a `&str`, so both binaries print bad input the same way.
// Bad input is echoed into a message, so control characters are escaped and cannot break it
// across lines. Text that does not fit is cut, as StaticString cuts it.
constexpr StaticString<kMessageCapacity> quoted(std::string_view text) {
    // Control characters and DEL are written as \u{..}, as Rust does.
    constexpr unsigned kFirstPrintable = 0x20;
    constexpr unsigned kDel = 0x7F;
    constexpr unsigned kDigitsBase = std::to_underlying(Radix::Hex);
    StaticString<kMessageCapacity> out{"\""};
    for (const char c : text) {
        const unsigned value = static_cast<unsigned char>(c);
        switch (c) {
        case '"':
            out.append("\\\"");
            break;
        case '\\':
            out.append("\\\\");
            break;
        case '\n':
            out.append("\\n");
            break;
        case '\r':
            out.append("\\r");
            break;
        case '\t':
            out.append("\\t");
            break;
        case '\0':
            out.append("\\0");
            break;
        default:
            if (value < kFirstPrintable || kDel == value) {
                out.append("\\u{");
                if (value >= kDigitsBase) {
                    out.append(hex_digit(value / kDigitsBase));
                }
                out.append(hex_digit(value % kDigitsBase));
                out.append('}');
            } else {
                out.append(c);
            }
        }
    }
    out.append('"');
    return out;
}

// Parses the words of a listing: one hex word per line, `#` comments, an optional lowercase `0x`.
// `name` labels the error messages. Errors read "NAME:LINE: bad word "CODE": CAUSE".
inline Result<Words, Error> parse_listing(std::istream& in, std::string_view name) {
    Words words;
    std::string line;
    std::size_t number = 0;
    while (std::getline(in, line)) {
        ++number;
        const std::string_view code = code_of(line);
        if (code.empty()) {
            continue;
        }
        const std::string_view digits =
            code.starts_with(kHexPrefix) ? code.substr(kHexPrefix.size()) : code;
        const ParseResult word =
            parse_unsigned(digits, Radix::Hex, std::numeric_limits<std::uint16_t>::max());
        if (!word) {
            const auto context = format_static<kMessageCapacity>("{}:{}: bad word {}", name, number,
                                                                 std::string_view{quoted(code)});
            return std::unexpected(word.error().to_error().with_context(std::string_view{context}));
        }
        words.push_back(static_cast<std::uint16_t>(*word));
    }
    return words;
}

// Reads and parses the listing at `path`. A file that cannot be read fails with the
// message and OS error of Rust's `fs::read_to_string`.
inline Result<Words, Error> read_hex_file(const std::string& path) {
    const StaticString<kMessageCapacity> context =
        format_static<kMessageCapacity>("cannot read {}", path);
    // Some standard libraries, libstdc++ among them, open a directory without error and fail
    // only on the first read, so the directory is checked first, as Rust's read_to_string does.
    std::error_code ignored;
    if (std::filesystem::is_directory(path, ignored)) {
        return std::unexpected(Error::from_os(EISDIR).with_context(std::string_view{context}));
    }
    std::ifstream in{path};
    if (!in) {
        return std::unexpected(Error::from_os(errno).with_context(std::string_view{context}));
    }
    return parse_listing(in, path);
}

// Reads the listing at `path` as a program. A listing longer than the instruction memory
// fails with the size, as the Rust model reports it.
inline Result<Program, Error> read_program(const std::string& path) {
    Result<Words, Error> words = read_hex_file(path);
    if (!words) {
        return std::unexpected(std::move(words).error());
    }
    Result<Program, ProgramTooLong> program = Program::from(*words);
    if (!program) {
        const auto context = format_static<kMessageCapacity>(
            "{} words, instruction memory holds {}", program.error().words, kImemWords);
        return std::unexpected(Error{std::string_view{context}}.with_context(path));
    }
    return *program;
}

}  // namespace pe
