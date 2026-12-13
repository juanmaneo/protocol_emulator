# SystemC and C++23 rules

These rules add to `generic_rules.md` and win over it for C++ and SystemC code. The baseline is C++23
with SystemC. The model is header-only: every function a user needs is defined in a header, and only
the executables and tests are translation units. The format and lint settings are project configuration
files, kept with the code and changed only on request.

## 1. Done means verified
1. Minimum: build and run the tests with both g++ and clang++.
2. Full: format check, header-guard check, clang-tidy, and both compilers.
3. Every warning is an error. Build with `-Wall -Wextra -Wpedantic -Wshadow -Wconversion
   -Wsign-conversion -Wold-style-cast -Wnull-dereference -Wformat=2 -Werror`. Never weaken a flag.
4. The code must build with the oldest compilers the project supports. The build refuses older ones.
   Check the project's compiler matrix when you use a new language or library feature.

## 2. Header-only design
1. Put everything a user needs in the header directory. Only the executables and the tests are translation
   units. A new `.cpp` file in the library is a design change, not a routine edit.
2. Every header uses `#pragma once` and nothing else. Never write an include guard.
3. Every non-template function defined in a header is `inline`, `constexpr`, `consteval`, or defined inside
   its class. A plain function in a header breaks the one-definition rule when two translation units
   include it.
4. Never put an anonymous namespace in a header: each includer gets its own copy.
5. A header includes what it uses, and nothing from the tests or the executables.
6. Keep the library namespace. Never write `using namespace` in any file.

## 3. `constexpr` first
1. Make a value `constexpr` when its value is known at compile time. Use `consteval` only when the value
   must never be computed at run time.
2. Define constants as `inline constexpr` at namespace scope in a header, so one definition serves every
   translation unit. Define class constants as `static constexpr`.
3. Name constants with a lowercase `k` followed by UpperCamelCase, for example `kSliceBits`.
   The prefix distinguishes named constants from ordinary `lower_case` variables at a glance.
   Use it for namespace and class constants and local `constexpr` variables, not for ordinary
   `const` locals initialized at runtime. The clang-tidy configuration enforces the spelling.
4. Derive a value from other constants rather than repeating a number.
5. Mark pure functions of constants `constexpr`, and mark their results `[[nodiscard]]`. Check compile-time
   facts with `static_assert`.
6. A value that reads the environment or any other run-time source is not `constexpr`. Keep such values few,
   and never copy that pattern for a value that can be `constexpr`.

## 4. Naming
1. The clang-tidy configuration sets the spelling. Types, enums, enumerators, templates and concepts are
   CamelCase. Functions, methods, parameters, variables and members are lower_case.
2. Private data members end with `_`. Macros are UPPER_CASE. Prefer a `constexpr` value or a function
   to a macro; a macro is the last resort.
3. Namespaces are lower_case.

### Equality comparisons (Yoda style)

When exactly one operand of `==` or `!=` is a literal, an enumerator, or a named compile-time
constant, put it on the left: write `Phase::Idle == phase` or `0 != count`. For `==`, this makes a
mistaken `=` an error because the left operand cannot be assigned to. Use the same order for `!=`
so negating a comparison does not require swapping its operands. When neither operand is such a
constant, keep the natural reading order. This convention does not apply to ordering comparisons
such as `<` or `>=`.

## 5. Errors
1. A function that can fail returns a result type (for example a `Result<T, E>` built on `std::expected`).
   Its errors are values, from one error type per library.
2. Keep error text in tables, not in string literals next to the throw or return. The compiler checks that
   every enumerator has exactly one message.
3. Library code does not throw. A bug or an exhausted resource is the only case for a panic, which reports
   the problem and exits with a fixed status.
4. Never swallow an error. Casting a result to `void` discards it, so that counts as swallowing.

## 6. Containers and access
1. Never use `operator[]` on a container, because it can insert an element. Use `find`, `contains`, `at`,
   `front` or `back`.
2. Replace magic numbers with enumerations. Use `std::to_underlying` to read an enumerator's value.

## 7. Environment and suppressions
1. Read and write environment variables through a single helper. No other code calls `getenv` or `setenv`.
2. A lint suppression needs a comment that says WHY. Keep each suppression to the smallest block that needs it.

## 8. Tests
1. Tests go in their own directory and use the public API, like production code.
2. Never add a test hook to production code: no public twin of a function, and no injected dependency that
   production never changes.
3. SystemC allows one simulation start per process. Run each simulation scenario in its own process. Never
   start the simulation twice in one test binary.
4. Every error path has a test.

## 9. Comments
1. Document every public item: what it does, its errors and its preconditions.
2. Comments explain WHY (see `generic_rules.md`, section 5).
