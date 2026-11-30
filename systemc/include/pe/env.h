// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// POSIX does not make getenv and setenv thread safe, and a later call may overwrite the string
// getenv returned. Every access therefore runs under one mutex and copies the value out before
// the lock is released. The mutex cannot stop code outside this project from calling getenv or
// setenv, so that code must not run in another thread at the same time.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <expected>
#include <mutex>
#include <span>
#include <string_view>

#include "described_error.h"
#include "result.h"

namespace pe {

// The ways get_or_set_env can fail, in the order the function checks them.
enum class EnvError : std::uint8_t { Undefined, SetFailed, BufferTooSmall };

template <>
struct ErrorMessages<EnvError> {
    static constexpr auto kTable = std::to_array<Message<EnvError>>({
        {.kind = EnvError::Undefined, .text = "environment variable is not defined"},
        {.kind = EnvError::SetFailed, .text = "cannot set environment variable"},
        {
            .kind = EnvError::BufferTooSmall,
            .text = "environment variable value does not fit in the buffer",
        },
    });
};

// The mutex that every getenv and setenv runs under. It is a static member and not a static inside
// get_or_set_env: that template is instantiated once per Set value, and each instance would have
// its own mutex, so a getenv under one value could run during a setenv under the other.
struct EnvGuard {
    static inline std::mutex mutex;
};

// Returns the value of `name` copied into `out`. With Set true, `name` is first set to `value` if
// it is not defined, so a value chosen by the user is kept. The copy is needed because POSIX lets
// a later getenv or setenv overwrite the string that getenv returned. concurrency-mt-unsafe
// matches getenv and setenv by name and cannot see EnvGuard::mutex, so the suppression below is
// needed even though both calls run under that mutex.
// NOLINTBEGIN(concurrency-mt-unsafe)
template <bool Set>
[[nodiscard]] inline Result<std::string_view, DescribedError<EnvError>>
get_or_set_env(const char* name, const char* value, std::span<char> out) noexcept {
    const std::scoped_lock lock{EnvGuard::mutex};
    if constexpr (Set) {
        if (nullptr == getenv(name) && 0 != setenv(name, value, 1)) {
            return std::unexpected{DescribedError{EnvError::SetFailed}};
        }
    }
    const char* found = getenv(name);
    if (nullptr == found) {
        return std::unexpected{DescribedError{EnvError::Undefined}};
    }
    const std::size_t length = std::strlen(found);
    if (out.size() <= length) {
        return std::unexpected{DescribedError{EnvError::BufferTooSmall}};
    }
    std::memcpy(out.data(), found, length + 1);
    return std::string_view{out.data(), length};
}
// NOLINTEND(concurrency-mt-unsafe)

}  // namespace pe
