// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Unit tests that need no SystemC simulation: decoding, the ALU, number and listing parsing, the
// pipeline evaluated at compile time, and one brick stepped directly (brick_unit.h). The library is
// header-only and this binary does not include SystemC, so it runs without the SystemC library.

#include <algorithm>
#include <array>
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <exception>
#include <expected>
#include <filesystem>
#include <format>
#include <fstream>
#include <limits>
#include <optional>
#include <print>
#include <span>
#include <sstream>
#include <string>
#include <string_view>
#include <system_error>
#include <type_traits>
#include <utility>
#include <vector>

#include <magic_enum/magic_enum.hpp>

#include "bounds_unit.h"
#include "brick_unit.h"
#include "datapath.h"
#include "described_error.h"
#include "env.h"
#include "error.h"
#include "hexfile.h"
#include "isa.h"
#include "machine.h"
#include "panic.h"
#include "report.h"
#include "result.h"
#include "slices.h"
#include "trim.h"
#include "words.h"

using pe::test::expect_equal;
using pe::test::expect_true;
using pe::test::Report;

namespace {

using TestFn = void (*)(Report&);

struct TestCase {
    std::string_view name;
    TestFn run;
};

constexpr std::uint32_t kByteMask = 0xFFU;
constexpr std::uint32_t kWideLow = 0x00FFU;
constexpr std::uint32_t kWideHigh = 0x0100U;
// Bits 7 and 0 are set, so a shift left must drop bit 7 and move bit 0 up to bit 1.
constexpr std::uint32_t kTopBitByte = 0x81U;
constexpr std::uint64_t kUnlimited = std::numeric_limits<std::uint64_t>::max();
constexpr std::uint8_t kPinOne = 1;

constexpr std::uint8_t kPinZero = 0;
// The test's StaticString holds this many characters, small enough that a longer text is cut.
constexpr std::size_t kStaticCapacity = 8;
// The environment wrapper writes into these buffers. The small one cannot hold "on" and its
// NUL, so it exercises the too-small error.
constexpr std::size_t kEnvCapacity = 16;
constexpr std::size_t kSmallEnvCapacity = 2;

// The output of examples/toggle.hex rises on cycle 5, so after four cycles it is still low.
constexpr unsigned kToggleRiseCycle = 5;
// The output of examples/trap.hex is visible after six cycles, and the trap fires on the seventh.
constexpr unsigned kRunningCycles = 6;
constexpr unsigned kTrapCycle = 7;
constexpr std::uint8_t kTrapPc = 4;
constexpr std::uint8_t kTrapOutput = 5;
// The sticky-trap test runs this many cycles before the trapping one.
constexpr unsigned kCyclesBeforeTrap = kRunningCycles;

// The compile-time tests run the programs of examples/toggle.hex and examples/trap.hex.
constexpr auto kToggleWords = std::to_array<std::uint16_t>({
    pe::test::kLdiR1One,
    pe::test::kOutR1,
    pe::test::kDlyThree,
    pe::test::kLdiR1Zero,
    pe::test::kOutR1,
    pe::test::kDlyThree,
    pe::test::kJmpZero,
});
constexpr auto kTrapWords = std::to_array<std::uint16_t>(
    {pe::test::kLdiR3Five, pe::test::kOutR3, pe::kNopWord, pe::kNopWord, pe::test::kIllegalWord});
constexpr auto kToggle = pe::Program::from(kToggleWords);
constexpr auto kTrap = pe::Program::from(kTrapWords);

// The fields a test can observe after some cycles. A constexpr test compares them, because it
// cannot print the machine.
struct Snapshot {
    std::uint8_t pins_out = 0;
    std::uint8_t pc = 0;
    std::optional<pe::Trap> trap;
};

template <pe::Slices S>
constexpr Snapshot run_machine(unsigned cycles, const pe::Program& program, std::uint8_t pins_in) {
    pe::Machine<S> machine{program};
    machine.set_pins_in(pins_in);
    for (unsigned i = 0; i < cycles; ++i) {
        if (!machine.step()) {
            break;
        }
    }
    return Snapshot{.pins_out = machine.pins_out(), .pc = machine.pc(), .trap = machine.trap()};
}

// Holds one more than the largest slice count, so parse_slice_count must reject it.
constexpr std::uint64_t kTooManySlices = 5;

// These checks run at compile time, so a failure stops the build before any test runs.
static_assert(pe::Kind::Alu == pe::decode(pe::test::kAddAbRam).kind);
static_assert(pe::Kind::Illegal == pe::decode(pe::test::kIllegalWord).kind);
static_assert(3 == *pe::parse_unsigned("+3", pe::Radix::Decimal, kUnlimited));
static_assert(kByteMask == *pe::parse_unsigned("FF", pe::Radix::Hex, kByteMask));
static_assert(R"("a\"b")" == std::string_view{pe::quoted("a\"b")});
static_assert("a b" == pe::trim(" a b \t"));
static_assert(pe::Slices::Four == pe::slices_from(4));
static_assert(!pe::slices_from(0));
static_assert(!pe::slices_from(kTooManySlices));
static_assert(0 == run_machine<pe::Slices::Two>(kToggleRiseCycle - 1, *kToggle, 0).pins_out);
static_assert(kPinOne == run_machine<pe::Slices::Two>(kToggleRiseCycle, *kToggle, 0).pins_out);
static_assert(kTrapOutput == run_machine<pe::Slices::Two>(kRunningCycles, *kTrap, 0).pins_out);
static_assert(std::nullopt == run_machine<pe::Slices::Two>(kRunningCycles, *kTrap, 0).trap);
static_assert(run_machine<pe::Slices::Two>(kTrapCycle, *kTrap, 0).trap ==
              pe::Trap{.pc = kTrapPc, .word = pe::test::kIllegalWord});

// Formats words as four-digit hex, so a listing test compares one readable string.
std::string hex_words(std::span<const std::uint16_t> words) {
    std::string out;
    for (const std::uint16_t word : words) {
        if (!out.empty()) {
            out += ' ';
        }
        out += std::format("{:04X}", word);
    }
    return out;
}

// Returns the value, or the name of the error kind, so a test checks the kind and not its wording.
std::string show_number(const pe::ParseResult& value) {
    return value ? std::to_string(*value) : pe::test::describe(value.error().kind());
}

// Returns the message of `kind` from its table, so tests that quote it do not repeat the text.
template <typename E>
std::string_view wording(E kind) {
    return pe::DescribedError{kind}.message();
}

std::string show_slices(std::string_view text) {
    const pe::Result<pe::Slices, pe::Error> slices = pe::parse_slice_count(text);
    return slices ? pe::test::describe(*slices) : std::string{slices.error().message()};
}

std::string parse_listing_text(std::string_view text) {
    std::istringstream in{std::string{text}};
    const pe::Result<pe::Words, pe::Error> words = pe::parse_listing(in, "t");
    return words ? hex_words(*words) : std::string{words.error().message()};
}

template <typename T>
std::string error_or_empty(const pe::Result<T, pe::Error>& result) {
    return result ? std::string{} : std::string{result.error().message()};
}

// Names a temporary file and gives its contents, so a test writes the file it then reads.
struct TempFileSpec {
    std::string_view stem;
    std::string_view contents;
};

// Returns the path of a test file in the temporary directory, so tests never write into the
// source tree.
std::filesystem::path temp_path(std::string_view stem) {
    return std::filesystem::temp_directory_path() / std::format("pe_unit_{}.hex", stem);
}

// Owns a file in the temporary directory and removes it on destruction, so a failed test leaves
// nothing behind.
class TempFile {
public:
    explicit TempFile(TempFileSpec spec) : path_{temp_path(spec.stem)} {
        std::ofstream out{path_};
        out << spec.contents;
    }
    ~TempFile() {
        std::error_code ignored;
        std::filesystem::remove(path_, ignored);
    }
    TempFile(const TempFile&) = delete;
    TempFile& operator=(const TempFile&) = delete;
    TempFile(TempFile&&) = delete;
    TempFile& operator=(TempFile&&) = delete;

    [[nodiscard]] std::string path() const { return path_.string(); }

private:
    std::filesystem::path path_;
};

void decode_alu_word(Report& report) {
    // Encodes `add ab, ram, r1, r2`, which computes R2 <- R1 + R2.
    const pe::Instr alu_instr = pe::decode(pe::test::kAddAbRam);
    expect_equal(report, alu_instr.kind, pe::Kind::Alu, "0x028A kind");
    expect_equal(report, alu_instr.op, pe::AluOp::Add, "0x028A op");
    expect_equal(report, alu_instr.src, pe::Src::Ab, "0x028A src");
    expect_equal(report, alu_instr.dst, pe::Dst::Ram, "0x028A dst");
    expect_equal(report, alu_instr.reg, std::uint8_t{1}, "0x028A A port");
    expect_equal(report, alu_instr.rb, std::uint8_t{2}, "0x028A B port");
}

void decode_control_words(Report& report) {
    // Encodes `jph 1, 4`, which jumps to 4 when pins_in bit 1 is high.
    const pe::Instr jump_instr = pe::decode(pe::test::kJphPin1To4);
    expect_equal(report, jump_instr.kind, pe::Kind::Jmp, "0x8A44 kind");
    expect_equal(report, jump_instr.cond, pe::Cond::PinHigh, "0x8A44 cond");
    expect_equal(report, jump_instr.pin, kPinOne, "0x8A44 pin");
    expect_equal(report, jump_instr.value, std::uint16_t{4}, "0x8A44 target");

    const pe::Instr wait_instr = pe::decode(pe::test::kWaitHigh0);
    expect_equal(report, wait_instr.kind, pe::Kind::Wait, "0xB800 kind");
    expect_equal(report, wait_instr.level, pe::Level::High, "0xB800 level");
    expect_equal(report, wait_instr.pin, kPinZero, "0xB800 pin");

    const pe::Instr in_instr = pe::decode(pe::test::kInR2);
    expect_equal(report, in_instr.kind, pe::Kind::In, "0xA400 kind");
    expect_equal(report, in_instr.reg, std::uint8_t{2}, "0xA400 register");

    const pe::Instr ldi_instr = pe::decode(pe::test::kLdiR1One);
    expect_equal(report, ldi_instr.kind, pe::Kind::Ldi, "0xC201 kind");
    expect_equal(report, ldi_instr.reg, std::uint8_t{1}, "0xC201 register");
    expect_equal(report, ldi_instr.value, std::uint16_t{1}, "0xC201 immediate");

    const pe::Instr out_instr = pe::decode(pe::test::kOutR1);
    expect_equal(report, out_instr.kind, pe::Kind::Out, "0x9200 kind");
    expect_equal(report, out_instr.reg, std::uint8_t{1}, "0x9200 register");

    const pe::Instr dly_instr = pe::decode(pe::test::kDlyThree);
    expect_equal(report, dly_instr.kind, pe::Kind::Dly, "0xD003 kind");
    expect_equal(report, dly_instr.value, std::uint16_t{3}, "0xD003 count");

    // The unused bits of a NOP are ignored.
    expect_equal(report, pe::decode(pe::kNopWord).kind, pe::Kind::Nop, "0xE000 kind");
    expect_equal(report, pe::decode(pe::test::kNopWithJunk).kind, pe::Kind::Nop, "0xEFFF kind");
}

void decode_illegal_words(Report& report) {
    // Each word is illegal for its own reason: load or store (sub-opcode 7, not modelled), source
    // 5, destination 5 and jump condition 7.
    constexpr auto kIllegal = std::to_array<std::uint16_t>({
        pe::test::kLoadR1Five,
        pe::test::kIllegalSrc,
        pe::test::kIllegalDst,
        pe::test::kIllegalCond,
    });
    for (const std::uint16_t word : kIllegal) {
        const pe::Instr instr = pe::decode(word);
        const std::string label = std::format("0x{:04X}", word);
        expect_equal(report, instr.kind, pe::Kind::Illegal, label + " kind");
        expect_equal(report, instr.word, word, label + " word kept for the trap");
    }
}

void number_parsing(Report& report) {
    expect_equal(report, show_number(pe::parse_unsigned("7", pe::Radix::Decimal, kUnlimited)),
                 std::string{"7"}, "decimal");
    expect_equal(report, show_number(pe::parse_unsigned("+3", pe::Radix::Decimal, kUnlimited)),
                 std::string{"3"}, "decimal with plus sign");
    expect_equal(report, show_number(pe::parse_unsigned("FF", pe::Radix::Hex, kByteMask)),
                 std::string{"255"}, "upper-case hex");
    expect_equal(report, show_number(pe::parse_unsigned("ff", pe::Radix::Hex, kByteMask)),
                 std::string{"255"}, "lower-case hex");
    expect_equal(report, show_number(pe::parse_unsigned("1FF", pe::Radix::Hex, kByteMask)),
                 pe::test::describe(pe::ParseError::Overflow), "hex above the limit");
    expect_equal(report, show_number(pe::parse_unsigned("", pe::Radix::Decimal, kUnlimited)),
                 pe::test::describe(pe::ParseError::Empty), "empty");
    expect_equal(report, show_number(pe::parse_unsigned("+", pe::Radix::Decimal, kUnlimited)),
                 pe::test::describe(pe::ParseError::InvalidDigit), "plus sign alone");
    expect_equal(report, show_number(pe::parse_unsigned("x", pe::Radix::Decimal, kUnlimited)),
                 pe::test::describe(pe::ParseError::InvalidDigit), "letter in decimal");
    expect_equal(
        report,
        show_number(pe::parse_unsigned("99999999999999999999999", pe::Radix::Decimal, kUnlimited)),
        pe::test::describe(pe::ParseError::Overflow), "decimal overflow");
    expect_equal(
        report,
        show_number(pe::parse_unsigned("18446744073709551615", pe::Radix::Decimal, kUnlimited)),
        std::string{"18446744073709551615"}, "largest 64-bit value");
}

// The one place in the tests where the wording of each message is written. Every other test
// compares kinds or reads the text through wording(), so a change of wording fails only here.
void error_wording_is_pinned(Report& report) {
    expect_equal(report, wording(pe::ParseError::Empty),
                 std::string_view{"cannot parse integer from empty string"}, "parse: empty");
    expect_equal(report, wording(pe::ParseError::InvalidDigit),
                 std::string_view{"invalid digit found in string"}, "parse: invalid digit");
    expect_equal(report, wording(pe::ParseError::Overflow),
                 std::string_view{"number too large to fit in target type"}, "parse: overflow");
    expect_equal(report, wording(pe::EnvError::Undefined),
                 std::string_view{"environment variable is not defined"}, "env: undefined");
    expect_equal(report, wording(pe::EnvError::SetFailed),
                 std::string_view{"cannot set environment variable"}, "env: set failed");
    expect_equal(report, wording(pe::EnvError::BufferTooSmall),
                 std::string_view{"environment variable value does not fit in the buffer"},
                 "env: buffer too small");
}

void text_helpers(Report& report) {
    expect_equal(report, std::string{pe::trim("  a b \t\n")}, std::string{"a b"}, "trim");
    expect_equal(report, std::string{pe::code_of("  9200  # out r1 ")}, std::string{"9200"},
                 "code before the comment");
    expect_equal(report, std::string_view{pe::quoted("a\"b\\c\n\t\r")}, R"("a\"b\\c\n\t\r")",
                 "quoted escapes");
    expect_equal(report, std::string_view{pe::quoted(std::string_view{"\x01\x7f", 2})},
                 R"("\u{1}\u{7f}")", "quoted control characters");
    expect_equal(report, std::string_view{pe::quoted(std::string_view{"a\0b", 3})}, R"("a\0b")",
                 "quoted NUL");
}

void listing_words(Report& report) {
    expect_equal(report, parse_listing_text("0xC201  # ldi\n\n  # only a comment\n9200\n"),
                 std::string{"C201 9200"}, "prefixes, comments and blank lines");
    expect_equal(report, parse_listing_text(""), std::string{}, "empty listing");
}

void listing_errors(Report& report) {
    expect_equal(report, parse_listing_text("C201\nzz\n"),
                 std::format(R"(t:2: bad word "zz": {})", wording(pe::ParseError::InvalidDigit)),
                 "bad digit names its line");
    expect_equal(report, parse_listing_text("10000\n"),
                 std::format(R"(t:1: bad word "10000": {})", wording(pe::ParseError::Overflow)),
                 "word above 16 bits");
}

void slice_count_parsing(Report& report) {
    expect_equal(report, show_slices("+3"), std::string{"Three"}, "plus sign");
    expect_equal(report, show_slices("0"), std::string{R"(bad --slices value "0": must be 1 to 4)"},
                 "zero is out of range");
    expect_equal(
        report, show_slices("x"),
        std::format(R"(bad --slices value "x": {})", wording(pe::ParseError::InvalidDigit)),
        "letter");
    expect_equal(report, show_slices(""),
                 std::format(R"(bad --slices value "": {})", wording(pe::ParseError::Empty)),
                 "empty");
}

void static_string_holds_text_inline(Report& report) {
    constexpr pe::StaticString<kStaticCapacity> kFits{"abc"};
    constexpr pe::StaticString<kStaticCapacity> kCut{"abcdefghijk"};
    static_assert("abc" == static_cast<std::string_view>(kFits));
    static_assert("abcde..." == static_cast<std::string_view>(kCut));
    expect_equal(report, static_cast<std::string_view>(kCut), std::string_view{"abcde..."},
                 "cut text");
}

void transaction_prints_like_the_trace(Report& report) {
    // The trace line prints a cycle and a pc, so fixed values check its format.
    constexpr unsigned kTraceCycle = 5;
    constexpr std::uint8_t kTracePc = 0x0AU;
    constexpr pe::Trap kNoTrap{};
    std::ostringstream text;
    text << pe::Transaction{
        .outcome = pe::Outcome::Ran,
        .cycle = kTraceCycle,
        .pc = kTracePc,
        .pins_out = 0x03,
        .trap = kNoTrap,
        .out = std::nullopt,
        .access = std::nullopt,
    };
    expect_equal(report, text.str(), std::string{"ran cycle 5 pc 0A pins_out 03"}, "trace line");
}

void read_program_loads_words_and_pads_with_nops(Report& report) {
    const TempFile file{TempFileSpec{.stem = "three", .contents = "C201\n9200\nD003\n"}};
    const pe::Result<pe::Program, pe::Error> program = pe::read_program(file.path());
    if (!program) {
        report.fail(std::string{program.error().message()});
        return;
    }
    expect_equal(report, program->image.at(0), pe::test::kLdiR1One, "word 0");
    expect_equal(report, program->image.at(2), pe::test::kDlyThree, "word 2");
    expect_equal(report, program->image.at(3), pe::kNopWord, "word 3 is padded with NOP");
    expect_equal(report, program->image.at(pe::kImemWords - 1), pe::kNopWord,
                 "last word is padded with NOP");
}

void read_program_rejects_a_listing_that_is_too_long(Report& report) {
    std::string text;
    for (std::size_t i = 0; i <= pe::kImemWords; ++i) {
        text += "9200\n";
    }
    const TempFile file{TempFileSpec{.stem = "too_long", .contents = text}};
    const std::string path = file.path();
    expect_equal(report, error_or_empty(pe::read_program(path)),
                 std::format("{}: {} words, instruction memory holds {}", path, pe::kImemWords + 1,
                             pe::kImemWords),
                 "65 words");
}

void read_program_reports_a_missing_file(Report& report) {
    const std::string path = "/nonexistent/pe_unit_missing.hex";
    expect_equal(report, error_or_empty(pe::read_program(path)),
                 std::format("cannot read {}: No such file or directory (os error 2)", path),
                 "missing file");
}

void read_program_reports_a_directory(Report& report) {
    const std::string path = std::filesystem::temp_directory_path().string();
    expect_equal(report, error_or_empty(pe::read_program(path)),
                 std::format("cannot read {}: Is a directory (os error 21)", path), "directory");
}

// The POSIX strerror_r signature reports success with 0 and the text in the buffer; the GNU
// signature returns the text. Both must reach the same message.
void os_message_reads_both_strerror_r_signatures(Report& report) {
    const std::string text{"Bad file descriptor"};
    expect_equal(report, std::string{pe::detail::os_message(0, text.c_str())}, text,
                 "POSIX success reads the buffer");
    expect_equal(report, std::string{pe::detail::os_message(EBADF, text.c_str())},
                 std::string{pe::kUnknownOsError}, "POSIX failure");
    expect_equal(report, std::string{pe::detail::os_message(text.c_str(), nullptr)}, text,
                 "GNU signature returns the text");
}

// Casting 99 gives a ParseError that names no enumerator, so the unlisted path can be tested.
constexpr auto kUnlisted = static_cast<pe::ParseError>(99);

void described_error_has_a_message_for_every_enumerator(Report& report) {
    for (const pe::ParseError kind : magic_enum::enum_values<pe::ParseError>()) {
        const pe::DescribedError described{kind};
        expect_true(report,
                    !pe::trim(described.message()).empty() &&
                        pe::kUnlistedMessage != described.message(),
                    std::format("{} has no message", magic_enum::enum_name(kind)));
    }
}

void described_error_reports_unlisted_values(Report& report) {
    const pe::DescribedError described{kUnlisted};
    expect_equal(report, described.kind(), kUnlisted, "kind keeps the value");
    expect_equal(report, described.message(), pe::kUnlistedMessage, "message");
    expect_equal(report, described.to_error().message(), pe::kUnlistedMessage, "to_error");
}

// Returns the ParseError rows with the middle row replaced. Each case changes one row and no
// other, so a failure can only come from that row.
constexpr auto parse_error_rows(pe::ParseError kind, std::string_view text) {
    return std::to_array<pe::Message<pe::ParseError>>({
        {.kind = pe::ParseError::Empty, .text = "first"},
        {.kind = kind, .text = text},
        {.kind = pe::ParseError::Overflow, .text = "third"},
    });
}

void error_messages_are_blank_free_and_distinct(Report& report) {
    expect_true(report,
                pe::has_valid_messages<pe::ParseError>(
                    parse_error_rows(pe::ParseError::InvalidDigit, "second")),
                "distinct messages pass");
    expect_true(
        report,
        !pe::has_valid_messages<pe::ParseError>(parse_error_rows(pe::ParseError::InvalidDigit, "")),
        "an empty message fails");
    expect_true(report,
                !pe::has_valid_messages<pe::ParseError>(
                    parse_error_rows(pe::ParseError::InvalidDigit, " \t\n")),
                "a whitespace-only message fails");
    expect_true(report,
                !pe::has_valid_messages<pe::ParseError>(
                    parse_error_rows(pe::ParseError::InvalidDigit, "first")),
                "a message shared by two enumerators fails");
    expect_true(
        report,
        !pe::has_valid_messages<pe::ParseError>(parse_error_rows(pe::ParseError::Empty, "second")),
        "an enumerator listed twice fails");
    expect_true(report,
                pe::has_valid_messages<pe::ParseError>(pe::ErrorMessages<pe::ParseError>::kTable),
                "ParseError messages");
    expect_true(report,
                pe::has_valid_messages<pe::EnvError>(pe::ErrorMessages<pe::EnvError>::kTable),
                "EnvError messages");
}

void error_messages_are_distinct_across_enums(Report& report) {
    std::vector<std::string_view> all;
    all.reserve(pe::ErrorMessages<pe::EnvError>::kTable.size() +
                pe::ErrorMessages<pe::ParseError>::kTable.size());
    for (const pe::Message<pe::EnvError>& row : pe::ErrorMessages<pe::EnvError>::kTable) {
        all.push_back(row.text);
    }
    for (const pe::Message<pe::ParseError>& row : pe::ErrorMessages<pe::ParseError>::kTable) {
        all.push_back(row.text);
    }
    std::ranges::sort(all);
    const auto shared = std::ranges::adjacent_find(all);
    if (shared != all.end()) {
        report.fail(std::format("a message is used by two errors: {}", *shared));
    }
}

void env_wrapper_copies_and_sets(Report& report) {
    // No other code in the process uses these names, so the test controls their values.
    constexpr const char* kUnset = "PE_UNIT_TEST_UNSET";
    constexpr const char* kSet = "PE_UNIT_TEST_SET";
    std::array<char, kEnvCapacity> buffer{};

    const auto missing = pe::get_or_set_env<false>(kUnset, "", buffer);
    expect_true(report, !missing && pe::EnvError::Undefined == missing.error().kind(),
                "a read of an undefined name fails");

    const auto set = pe::get_or_set_env<true>(kSet, "on", buffer);
    expect_equal(report, set ? *set : std::string_view{"failed"}, std::string_view{"on"},
                 "set sets an undefined name and returns its value");

    const auto kept = pe::get_or_set_env<true>(kSet, "other", buffer);
    expect_equal(report, kept ? *kept : std::string_view{"failed"}, std::string_view{"on"},
                 "set keeps a value the environment already defines");

    const auto read = pe::get_or_set_env<false>(kSet, "", buffer);
    expect_equal(report, read ? *read : std::string_view{"failed"}, std::string_view{"on"},
                 "read returns the value");

    std::array<char, kSmallEnvCapacity> small{};
    const auto too_small = pe::get_or_set_env<false>(kSet, "", small);
    expect_true(report, !too_small && pe::EnvError::BufferTooSmall == too_small.error().kind(),
                "a value that does not fit with its NUL fails");
}

void machine_trap_is_sticky(Report& report) {
    const pe::Trap expected_trap{.pc = kTrapPc, .word = pe::test::kIllegalWord};
    pe::Machine<pe::Slices::Two> machine{*kTrap};
    for (unsigned i = 0; i < kCyclesBeforeTrap; ++i) {
        expect_true(report, machine.step().has_value(), "no trap before the illegal word");
    }
    const pe::Result<void, pe::Trap> trapped = machine.step();
    expect_true(report, !trapped && trapped.error() == expected_trap,
                std::format("trap on cycle {}", kTrapCycle));
    expect_equal(report, machine.cycles(), std::uint64_t{kCyclesBeforeTrap},
                 "a trapping cycle is not counted");
    const pe::Result<void, pe::Trap> again = machine.step();
    expect_true(report, !again && again.error() == expected_trap,
                "every further step returns the same trap");
    expect_equal(report, machine.cycles(), std::uint64_t{kCyclesBeforeTrap},
                 "steps after a trap are not counted");
}

void wide_alu_carries_across_slices(Report& report) {
    const pe::Datapath<pe::Slices::Four> wide{};
    const pe::AluOut sum =
        wide.alu(pe::AluOp::Add, pe::Operands{.r = kWideLow, .s = 1}, /*carry_in=*/false);
    expect_equal(report, sum.f, kWideHigh, "0x00FF + 1");
    expect_true(report, false == sum.carry, "0x00FF + 1 has no carry out of 16 bits");

    const pe::AluOut difference =
        wide.alu(pe::AluOp::Sub, pe::Operands{.r = kWideHigh, .s = 1}, /*carry_in=*/true);
    expect_equal(report, difference.f, kWideLow, "0x0100 - 1");
    expect_true(report, true == difference.carry, "0x0100 - 1 has no borrow");
}

void shifts_drop_the_bit_at_the_end(Report& report) {
    expect_equal(report, pe::Datapath<pe::Slices::Two>::shift_left(kTopBitByte),
                 std::uint32_t{0x02}, "shift left drops bit 7");
    expect_equal(report, pe::Datapath<pe::Slices::Two>::shift_right(0x03), std::uint32_t{0x01},
                 "shift right drops bit 0");
}

// Holds the result of one ALU operation as docs/isa.md defines it. It is written out again here,
// so the datapath is checked against the specification and not against its own code.
struct Reference {
    std::uint32_t f = 0;
    std::optional<bool> carry;
};

constexpr Reference reference_alu(pe::AluOp op, std::uint32_t r, std::uint32_t s, bool carry_in) {
    switch (op) {
    case pe::AluOp::Add:
    case pe::AluOp::Adc:
    case pe::AluOp::Sub:
    case pe::AluOp::Sbc: {
        const bool inverts = pe::AluOp::Sub == op || pe::AluOp::Sbc == op;
        const std::uint32_t s_eff = inverts ? (kByteMask ^ s) : s;
        const std::uint32_t total = r + s_eff + (carry_in ? 1U : 0U);
        return {.f = total & kByteMask, .carry = total > kByteMask};
    }
    case pe::AluOp::And:
        return {.f = r & s, .carry = std::nullopt};
    case pe::AluOp::Or:
        return {.f = r | s, .carry = std::nullopt};
    case pe::AluOp::Xor:
        return {.f = r ^ s, .carry = std::nullopt};
    case pe::AluOp::Andn:
        return {.f = r & (kByteMask ^ s), .carry = std::nullopt};
    }
    std::unreachable();
}

void alu_matches_the_reference_for_every_byte(Report& report) {
    const pe::Datapath<pe::Slices::Two> byte{};
    for (const pe::AluOp op : magic_enum::enum_values<pe::AluOp>()) {
        for (std::uint32_t r = 0; r <= kByteMask; ++r) {
            for (std::uint32_t s = 0; s <= kByteMask; ++s) {
                for (const bool carry_in : {false, true}) {
                    const pe::AluOut got = byte.alu(op, pe::Operands{.r = r, .s = s}, carry_in);
                    const Reference want = reference_alu(op, r, s, carry_in);
                    if (got.f != want.f || got.carry != want.carry) {
                        report.fail(std::format(
                            "{} r={:02X} s={:02X} carry_in={}: F expected {:02X}, got {:02X}",
                            pe::test::describe(op), r, s, carry_in, want.f, got.f));
                        return;
                    }
                }
            }
        }
    }
}

constexpr auto kTests = std::to_array<TestCase>({
    {.name = "decode: ALU word", .run = decode_alu_word},
    {.name = "decode: control words", .run = decode_control_words},
    {.name = "decode: illegal words keep the word", .run = decode_illegal_words},
    {.name = "parse: unsigned numbers", .run = number_parsing},
    {.name = "error: wording of every message", .run = error_wording_is_pinned},
    {.name = "parse: trim, code_of and quoted", .run = text_helpers},
    {.name = "parse: listing words", .run = listing_words},
    {.name = "parse: listing errors name the line", .run = listing_errors},
    {.name = "parse: --slices values", .run = slice_count_parsing},
    {.name = "static string: inline text and truncation", .run = static_string_holds_text_inline},
    {.name = "transaction: trace line", .run = transaction_prints_like_the_trace},
    {.name = "program: words and NOP padding", .run = read_program_loads_words_and_pads_with_nops},
    {
        .name = "program: listing longer than memory",
        .run = read_program_rejects_a_listing_that_is_too_long,
    },
    {.name = "program: missing file", .run = read_program_reports_a_missing_file},
    {.name = "program: directory", .run = read_program_reports_a_directory},
    {
        .name = "error: both strerror_r signatures",
        .run = os_message_reads_both_strerror_r_signatures,
    },
    {
        .name = "error: every enumerator has a message",
        .run = described_error_has_a_message_for_every_enumerator,
    },
    {
        .name = "error: a value that is not an enumerator",
        .run = described_error_reports_unlisted_values,
    },
    {
        .name = "error: messages are not blank or shared",
        .run = error_messages_are_blank_free_and_distinct,
    },
    {
        .name = "error: messages are distinct across enums",
        .run = error_messages_are_distinct_across_enums,
    },
    {.name = "environment: get and set", .run = env_wrapper_copies_and_sets},
    {.name = "machine: trap is sticky", .run = machine_trap_is_sticky},
    {.name = "datapath: carry across slices", .run = wide_alu_carries_across_slices},
    {.name = "datapath: shifts", .run = shifts_drop_the_bit_at_the_end},
    {
        .name = "datapath: every byte matches the reference",
        .run = alu_matches_the_reference_for_every_byte,
    },
    {
        .name = "bounds: invalid SRAM addresses panic",
        .run = pe::test::sram_bounds_panic_instead_of_throwing,
    },
    {
        .name = "bounds: invalid register indices panic",
        .run = pe::test::register_bounds_panic_instead_of_throwing,
    },
    {
        .name = "bounds: valid SRAM and register addresses",
        .run = pe::test::valid_addresses_retain_their_values,
    },
    {.name = "brick: address map", .run = pe::test::address_map_follows_the_spec},
    {
        .name = "brick: LD and ST decode with memory",
        .run = pe::test::load_and_store_decode_with_memory,
    },
    {
        .name = "brick: three-client SRAM round robin",
        .run = pe::test::shared_sram_grants_round_robin,
    },
    {
        .name = "brick: SRAM response latency",
        .run = pe::test::shared_sram_responds_two_clocks_after_a_grant,
    },
    {
        .name = "brick: CPU matches the machine without memory",
        .run = pe::test::brick_cpu_matches_the_machine_without_memory,
    },
    {
        .name = "brick: CPU accesses one SRAM without aliasing",
        .run = pe::test::ld_and_st_use_shared_sram,
    },
    {.name = "brick: single-client eTPU matrix job", .run = pe::test::single_etpu_matmul_runs},
    {
        .name = "brick: eFPGA serial client shares SRAM",
        .run = pe::test::serial_client_writes_and_reads_shared_sram,
    },
    {
        .name = "brick: fabric configuration bits",
        .run = pe::test::fabric_config_follows_the_bit_layout,
    },
    {
        .name = "brick: invalid fabric settings retain typed errors and configuration",
        .run = pe::test::fabric_rejects_invalid_settings_without_mutation,
    },
    {
        .name = "brick: configuration load takes 177 clocks",
        .run = pe::test::load_config_takes_177_clocks,
    },
    {
        .name = "brick: eTPU and configuration finish despite a CPU trap",
        .run = pe::test::etpu_finishes_its_job_after_a_trap,
    },
    {
        .name = "brick: CPU observes eTPU writeback through shared SRAM",
        .run = pe::test::cpu_observes_etpu_writeback_through_shared_sram,
    },
});

}  // namespace

// Result must cost nothing over std::expected. An equal size means no member was added, and a
// noexcept move means moving a result cannot throw where moving the std::expected could not.
static_assert(sizeof(pe::Result<void, pe::Trap>) == sizeof(std::expected<void, pe::Trap>));
static_assert(sizeof(pe::Result<pe::Program, pe::Error>) ==
              sizeof(std::expected<pe::Program, pe::Error>));
static_assert(std::is_nothrow_move_constructible_v<pe::Result<pe::Program, pe::Error>>);
static_assert(std::is_nothrow_move_constructible_v<pe::Result<void, pe::Trap>>);

int main() {
    try {
        int failed = 0;
        for (const TestCase& test : kTests) {
            Report report;
            test.run(report);
            const pe::Result<void, std::string> result = report.result();
            if (result) {
                std::println("PASS {}", test.name);
            } else {
                std::println("FAIL {}: {}", test.name, result.error());
                ++failed;
            }
        }
        return 0 == failed ? EXIT_SUCCESS : EXIT_FAILURE;
    } catch (const std::exception& error) {
        return pe::panic({.program = "pe_unit", .what = error.what()});
    } catch (...) {
        return pe::panic({.program = "pe_unit", .what = "unknown exception"});
    }
}
