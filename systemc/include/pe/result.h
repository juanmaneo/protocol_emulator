// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Result is the return type of every SystemC model function that can fail. It wraps
// std::expected, so a change of failure type touches this file only. The wrapper holds nothing
// else, and its accessors return references into that value, so no accessor copies it.
#pragma once

#include <concepts>
#include <expected>
#include <memory>
#include <type_traits>
#include <utility>

namespace pe {

template <typename T, typename E>
class [[nodiscard]] Result {
public:
    // A default Result is a success. Result<void, E> has no value, so this is its only success.
    constexpr Result() : inner_{} {}

    // Implicit, so a function returns a value or a std::unexpected with a plain `return`, as a
    // Rust function returns Ok(...) or Err(...). The forwarding reference moves an rvalue in
    // without a copy.
    template <typename U>
        requires(!std::same_as<std::remove_cvref_t<U>, Result>) &&
                std::convertible_to<U, std::expected<T, E>>
    constexpr explicit(false)
        Result(U&& value) noexcept(std::is_nothrow_constructible_v<std::expected<T, E>, U>)
        : inner_(std::forward<U>(value)) {}

    // Tells a success from a failure. A caller makes this test before it reads either side, so a
    // failure is never read as a value.
    [[nodiscard]] constexpr bool has_value() const noexcept { return inner_.has_value(); }
    [[nodiscard]] constexpr explicit operator bool() const noexcept { return has_value(); }

    // Returns the value. It requires a success, as std::expected::operator* does. The reference
    // points into this Result, so an rvalue Result is moved from by its caller.
    template <typename Self>
        requires(!std::is_void_v<T>)
    [[nodiscard]] constexpr decltype(auto) operator*(this Self&& self) noexcept {
        return *std::forward<Self>(self).inner_;
    }

    // Lets a caller reach the members of the value through a pointer. Like operator*, it requires
    // a success. The pointer refers into this Result, so it lives no longer than this object.
    [[nodiscard]] constexpr T* operator->() noexcept
        requires(!std::is_void_v<T>)
    {
        return std::addressof(**this);
    }
    [[nodiscard]] constexpr const T* operator->() const noexcept
        requires(!std::is_void_v<T>)
    {
        return std::addressof(**this);
    }

    // Returns the error. It requires a failure, as std::expected::error does.
    template <typename Self>
    [[nodiscard]] constexpr decltype(auto) error(this Self&& self) noexcept {
        return std::forward<Self>(self).inner_.error();
    }

private:
    std::expected<T, E> inner_;
};

// The wrapper must cost nothing at run time, so it may add no storage over std::expected. A value
// type and void cover both shapes, because the class has one member and no base.
static_assert(sizeof(Result<int, int>) == sizeof(std::expected<int, int>));
static_assert(sizeof(Result<void, int>) == sizeof(std::expected<void, int>));

}  // namespace pe
