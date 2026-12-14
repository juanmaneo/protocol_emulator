// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// panic reports a failure that ends the program, and it is the only place the model prints a
// stack. It follows Rust's panic: a message, then the stack, then exit status 101, which is the
// status a Rust program exits with after a panic. A script therefore sees one code for either
// model.
#pragma once

#include <cstdio>
#include <cstdlib>
#include <print>
#include <stacktrace>
#include <string_view>

namespace pe {

inline constexpr int kPanicStatus = 101;

// Writes `text` to stderr without allocating or throwing. A failed write is not reported, because
// the exit status already says the run failed.
inline void write_stderr(std::string_view text) noexcept {
    static_cast<void>(std::fwrite(text.data(), 1, text.size(), stderr));
}

// What a panic prints: the name of the program, and the message of the failure that ended it. A
// struct, because two string_view parameters side by side are easy to swap.
struct PanicReport {
    std::string_view program;
    std::string_view what;
};

// Reports the failure, then the stack, and returns kPanicStatus for the caller to return from
// main. It never throws, because it runs in a catch handler. The message is written before the
// stack, because capturing the stack allocates and can fail under memory pressure. The stack is
// the one at the handler: the throw has already unwound, so the throw site is not in it.
inline int panic(const PanicReport& report) noexcept {
    write_stderr(report.program);
    write_stderr(": panic: ");
    write_stderr(report.what);
    write_stderr("\n");
    try {
        std::println(stderr, "{}", std::stacktrace::current());
    } catch (...) {
        write_stderr("stack unavailable\n");
    }
    return kPanicStatus;
}

// Ends the process for a violated library invariant, without throwing through the caller.
// Do not run global destructors: other threads may still be using those objects.
[[noreturn]] inline void panic_exit(const PanicReport& report) noexcept {
    std::_Exit(panic(report));
}

}  // namespace pe
