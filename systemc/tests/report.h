// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Helpers shared by the unit and scenario tests: a failure report and printing of values in
// messages. Enumerators print by name, so a failure says "Kind::Alu" rather than a bare number.
#pragma once

#include <cstddef>
#include <expected>
#include <format>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

#include <magic_enum/magic_enum.hpp>

#include "result.h"

namespace pe::test {

// Collects the failures of a test run. Only the first few messages are kept, so a broken table
// does not flood the output. The count still includes every failure.
class Report {
public:
    static constexpr std::size_t kMaxKept = 8;

    // Counts every failure, even when its text is not kept.
    void fail(std::string message) {
        ++count_;
        if (messages_.size() < kMaxKept) {
            messages_.push_back(std::move(message));
        }
    }

    // Returns success when nothing failed. Otherwise returns the kept messages joined with "; ",
    // followed by how many more failed, so the output stays short.
    [[nodiscard]] pe::Result<void, std::string> result() const {
        if (0 == count_) {
            return {};
        }
        std::string joined;
        for (const std::string& message : messages_) {
            if (!joined.empty()) {
                joined += "; ";
            }
            joined += message;
        }
        if (count_ > messages_.size()) {
            joined += std::format("; and {} more", count_ - messages_.size());
        }
        return std::unexpected(std::move(joined));
    }

private:
    std::size_t count_ = 0;
    std::vector<std::string> messages_;
};

// Returns the value as text, for a failure message.
template <typename T>
std::string describe(const T& value) {
    if constexpr (std::is_enum_v<T>) {
        const std::string_view name = magic_enum::enum_name(value);
        if (!name.empty()) {
            return std::string{name};
        }
        return std::format("{}", std::to_underlying(value));
    } else {
        return std::format("{}", value);
    }
}

// Records a failure when `actual` differs from `expected`. `what` names the check.
template <typename T>
void expect_equal(Report& report, const T& actual, const std::type_identity_t<T>& expected,
                  std::string_view what) {
    if (!(actual == expected)) {
        report.fail(
            std::format("{}: expected {}, got {}", what, describe(expected), describe(actual)));
    }
}

// Records a failure when `condition` is false. Used for checks with no pair of values to print,
// such as whether a trap happened.
inline void expect_true(Report& report, bool condition, std::string_view what) {
    if (!condition) {
        report.fail(std::string{what});
    }
}

}  // namespace pe::test
