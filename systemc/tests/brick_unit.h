// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Unit tests of the revised brick's single shared SRAM, CPU map, one eTPU and one eFPGA.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <format>
#include <optional>
#include <ranges>
#include <span>
#include <string>
#include <string_view>

#include "brick.h"
#include "bridge.h"
#include "efpga.h"
#include "isa.h"
#include "machine.h"
#include "report.h"
#include "result.h"
#include "words.h"

namespace pe::test {

inline constexpr auto kLastCpuAddress = static_cast<std::uint8_t>((pe::kSramWords / 2) - 1);
inline constexpr auto kInvalidCpuAddress = static_cast<std::uint8_t>(kLastCpuAddress + 1);
inline constexpr auto kLastSramAddress = static_cast<std::uint8_t>(pe::kSramWords - 1);
inline constexpr std::uint32_t kCpuWordPattern = 0xDEADBEEF;
inline constexpr auto kCpuWordLow = static_cast<std::uint16_t>(kCpuWordPattern);
inline constexpr auto kCpuWordHigh = static_cast<std::uint16_t>(kCpuWordPattern >> pe::kHalfBits);
inline constexpr std::uint32_t kOtherWordPattern = 0x12345678;
inline constexpr std::uint8_t kSharedAddress = 5;
inline constexpr std::uint16_t kSharedData = 0xBEEF;
inline constexpr std::uint8_t kReadAddress = 3;
inline constexpr std::uint16_t kReadData = 0x1234;
inline constexpr unsigned kRoundRobinCycles = pe::kClients * 2;
inline constexpr unsigned kCpuComparisonCycles = 60;
inline constexpr unsigned kMemoryProgramCycles = 100;
inline constexpr unsigned kMatrixRunCycles = 80;
inline constexpr unsigned kMatrixBusyCycles = 34;
inline constexpr unsigned kContendedMatrixCycles = 128;
inline constexpr unsigned kWritebackObservationCycles = 32;
inline constexpr std::uint8_t kResultAddress = 4;
inline constexpr std::uint8_t kSecondResultAddress = kResultAddress + 2;
inline constexpr std::uint16_t kFirstMatrixResult = 4;
inline constexpr std::uint16_t kSecondMatrixResult = 6;
inline constexpr std::uint16_t kStoredByte = 0x5A;
inline constexpr std::array<std::uint16_t, 4> kMatrixOperands{0xFE03, 0x0401, 0xFF05, 0x02FD};
inline constexpr std::array<std::uint8_t, pe::kLutInputs> kLutInputLines{1, 2, 3, 4};
inline constexpr std::uint16_t kLutAllInputsHigh = 0x8000;
inline constexpr std::uint16_t kLutFirstTwoHigh = 0x8888;
inline constexpr std::uint16_t kLutAlwaysHigh = 0xFFFF;
inline constexpr std::uint8_t kAllLutInputsHigh = 0x0F;
inline constexpr auto kLastOutputHigh = static_cast<std::uint8_t>(1U << (pe::kExtOutputs - 1));
inline constexpr std::size_t kConfiguredOutput = 3;
inline constexpr auto kConfiguredOutputHigh = static_cast<std::uint8_t>(1U << kConfiguredOutput);

// Builds the program, or records a failure and returns an idle program, so a test never reads a
// program that was not built.
inline pe::Program program_of(Report& report, std::span<const std::uint16_t> words) {
    const pe::Result<pe::Program, pe::ProgramTooLong> program = pe::Program::from(words);
    if (!program) {
        report.fail(std::format("test program has {} words, more than the instruction memory holds",
                                program.error().words));
        return *pe::Program::from({});
    }
    return *program;
}

inline pe::Program idle_program() { return *pe::Program::from({}); }

// Checks a fabric configuration step, and records the refusal in the report.
inline void expect_config_accepted(Report& report, const pe::FabricResult& result,
                                   std::string_view what) {
    if (!result) {
        report.fail(std::format("{}: refused: {}", what, result.error().message()));
    }
}

// Uses the same signed matrix operands for uncontended, contended and trapped CPU jobs.
inline void preload_matrix(pe::Brick& brick) {
    std::uint8_t address = 0;
    for (const std::uint16_t word : kMatrixOperands) {
        brick.set_sram(address, word);
        ++address;
    }
}

inline void address_map_follows_the_spec(Report& report) {
    pe::Brick brick{idle_program()};
    brick.set_word({.address = kLastCpuAddress, .value = kCpuWordPattern});
    brick.set_word({.address = kInvalidCpuAddress, .value = kOtherWordPattern});
    expect_equal(report, brick.word(kLastCpuAddress), kCpuWordPattern,
                 "last CPU word maps to SRAM");
    expect_equal(report, brick.sram(kLastSramAddress - 1), kCpuWordLow, "low half is stored first");
    expect_equal(report, brick.sram(kLastSramAddress), kCpuWordHigh, "high half follows low half");
    expect_equal(report, brick.word(kInvalidCpuAddress), std::uint32_t{0},
                 "out-of-range read returns zero");
    expect_equal(report, brick.sram(0), std::uint16_t{0}, "out-of-range write does not alias");
}

inline void load_and_store_decode_with_memory(Report& report) {
    const pe::Instr instr = pe::decode_memory(kLoadR1Five);
    expect_equal(report, instr.kind, pe::Kind::Load, "LD decodes with memory");
    expect_equal(report, instr.reg, std::uint8_t{1}, "LD register");
    expect_equal(report, instr.value, std::uint16_t{kSharedAddress}, "LD address");
    constexpr std::uint16_t kStoreR1Five = 0xF905;
    const pe::Instr store = pe::decode_memory(kStoreR1Five);
    expect_equal(report, store.kind, pe::Kind::Store, "ST decodes with memory");
}

inline void shared_sram_grants_round_robin(Report& report) {
    pe::ClientRequests requests{};
    requests.fill(pe::Request{});
    pe::Bridge sram;
    std::string grants;
    for (unsigned cycle = 0; cycle < kRoundRobinCycles; ++cycle) {
        const auto grant = sram.arbitrate(requests);
        if (!grant) {
            report.fail("an arbiter with all clients requesting must grant a client");
            return;
        }
        grants += static_cast<char>('0' + grant->client);
        sram.clock(grant);
    }
    expect_equal(report, grants, std::string{"012012"},
                 "three shared-SRAM clients take round-robin turns");
}

inline void shared_sram_responds_two_clocks_after_a_grant(Report& report) {
    pe::Bridge sram;
    sram.set_word(kReadAddress, kReadData);
    const pe::Request request{.write = false, .addr = kReadAddress, .wdata = 0};
    sram.clock(pe::Grant{.client = pe::kEtpuClient, .request = request});
    expect_true(report, !sram.response(pe::kEtpuClient), "response is not visible in grant cycle");
    sram.clock(std::nullopt);
    const auto response = sram.response(pe::kEtpuClient);
    expect_true(report, response && kReadData == *response,
                "read responds after the registered SRAM path");
}

inline void brick_cpu_matches_the_machine_without_memory(Report& report) {
    constexpr std::array kToggleWords{
        kLdiR1One, kOutR1, kDlyThree, kLdiR1Zero, kOutR1, kDlyThree, kJmpZero,
    };
    const pe::Program program = program_of(report, std::span{kToggleWords});
    pe::Machine<pe::kBrickSlices> machine{program};
    pe::Brick brick{program};
    for (unsigned cycle = 0; cycle < kCpuComparisonCycles; ++cycle) {
        const auto expected = machine.step();
        const auto actual = brick.step();
        expect_true(report, expected.has_value(), "reference CPU does not trap");
        expect_true(report, actual.has_value(), "brick CPU does not trap");
        expect_equal(report, brick.pc(), machine.pc(), "CPU program counter");
        expect_equal(report, brick.pins_out(), machine.pins_out(), "CPU output pins");
    }
}

inline void ld_and_st_use_shared_sram(Report& report) {
    constexpr std::array kProgramWords{
        std::uint16_t{0xC25A},  // LDI R1, 0x5A
        std::uint16_t{0xF900},  // ST R1, 0
        std::uint16_t{0xF200},  // LD R2, 0
        std::uint16_t{0xF320},  // LD R3, 32 (out of range)
        std::uint16_t{0xF920},  // ST R1, 32 (ignored)
        std::uint16_t{0x8005},  // JMP 5
    };
    pe::Brick brick{program_of(report, std::span{kProgramWords})};
    for (unsigned cycle = 0; cycle < kMemoryProgramCycles; ++cycle) {
        expect_true(report, brick.step().has_value(), "memory program does not trap");
    }
    expect_equal(report, brick.sram(0), kStoredByte, "valid store writes shared SRAM");
    expect_equal(report, brick.sram(1), std::uint16_t{0}, "invalid store does not touch next word");
    expect_equal(report, brick.cpu().reg(2), std::uint32_t{kStoredByte},
                 "valid load reads stored data");
    expect_equal(report, brick.cpu().reg(3), std::uint32_t{0}, "invalid load returns zero");
}

inline void single_etpu_matmul_runs(Report& report) {
    pe::Brick brick{idle_program()};
    preload_matrix(brick);
    pe::FabricConfig config;
    expect_config_accepted(report, config.route_ext(0, pe::kLineExt), "route external output");
    expect_true(report, brick.load_config(config).has_value(), "eFPGA config loads");
    brick.set_ext_in(1);
    unsigned busy = 0;
    unsigned done = 0;
    for (unsigned cycle = 0; cycle < kMatrixRunCycles; ++cycle) {
        expect_true(report, brick.step().has_value(), "CPU does not trap during matrix job");
        busy += static_cast<unsigned>(brick.etpu_busy());
        done += static_cast<unsigned>(brick.etpu_done());
    }
    expect_equal(report, busy, kMatrixBusyCycles, "default single-client job busy duration");
    expect_equal(report, done, 1U, "single eTPU emits one done pulse");
    expect_equal(report, brick.sram(kResultAddress), kFirstMatrixResult, "first matrix result");
    expect_equal(report, brick.sram(kSecondResultAddress), kSecondMatrixResult,
                 "second matrix result");
}

inline void serial_client_writes_and_reads_shared_sram(Report& report) {
    pe::Bridge sram;
    pe::ClientRequests requests{};
    requests.at(pe::kEfpgaClient) =
        pe::Request{.write = true, .addr = kSharedAddress, .wdata = kSharedData};
    const auto grant = sram.arbitrate(requests);
    if (!grant) {
        report.fail("a requesting serial client must receive a grant");
        return;
    }
    expect_equal(report, grant->client, pe::kEfpgaClient, "eFPGA is one shared-memory client");
    sram.clock(grant);
    expect_equal(report, sram.word(kSharedAddress), kSharedData,
                 "serial-client grant reaches SRAM");
    sram.clock(std::nullopt);
    const auto response = sram.response(pe::kEfpgaClient);
    expect_true(report, response && kSharedData == *response,
                "serial-client write is acknowledged");
    requests.at(pe::kEfpgaClient) = pe::Request{.addr = kSharedAddress};
    const auto read_grant = sram.arbitrate(requests);
    expect_true(report, read_grant.has_value(), "serial-client read receives a grant");
    sram.clock(read_grant);
    sram.clock(std::nullopt);
    const auto read_response = sram.response(pe::kEfpgaClient);
    expect_true(report, read_response && kSharedData == *read_response,
                "serial-client read returns the stored word");
}

static_assert(
    [] {
        pe::FabricConfig config;
        if (!config.lut(pe::kLuts - 1, kLutInputLines, kLutAllInputsHigh, true) ||
            !config.route_ext(pe::kExtOutputs - 1, pe::kLineLut + pe::kLuts - 1) ||
            !config.route_int(pe::kGo, pe::kLineRsp)) {
            return false;
        }
        pe::Fabric fabric;
        const pe::InternalIn internal{false, true};
        for (const std::uint8_t bit : std::views::reverse(config.bits())) {
            fabric.clock(0, internal, {.shift = true, .bit = 0 != bit});
        }
        fabric.clock(kAllLutInputsHigh, internal, {.update = true});
        const auto before_latch = fabric.outputs(kAllLutInputsHigh, internal);
        fabric.clock(kAllLutInputsHigh, internal, {});
        const auto after_latch = fabric.outputs(0, internal);
        return 0 == before_latch.ext && kLastOutputHigh == after_latch.ext &&
               std::get<pe::kGo>(after_latch.internal);
    }(),
    "a scan update takes effect before the next registered LUT output");

inline void fabric_config_follows_the_bit_layout(Report& report) {
    pe::FabricConfig config;
    expect_config_accepted(report, config.lut(0, kLutInputLines, kLutFirstTwoHigh, true), "LUT 0");
    expect_config_accepted(report, config.route_ext(0, pe::kLineLut), "route external output");
    expect_equal(report, config.bits().size(), pe::kCfgBits,
                 "configuration has expected chain length");
}

inline void fabric_rejects_invalid_settings_without_mutation(Report& report) {
    pe::FabricConfig config;
    expect_config_accepted(report, config.lut(0, kLutInputLines, kLutFirstTwoHigh, true), "LUT 0");
    const pe::ConfigBits before = config.bits();
    const auto rejected = [&report, &config, &before](const pe::FabricResult& result,
                                                      pe::FabricError expected) {
        expect_true(report, !result && expected == result.error().kind(),
                    "invalid fabric setting returns its typed error");
        expect_true(report, before == config.bits(), "refused setting leaves configuration intact");
    };
    rejected(config.lut(pe::kLuts, kLutInputLines, 0, false), pe::FabricError::LutOutOfRange);
    auto invalid_inputs = kLutInputLines;
    invalid_inputs.back() = pe::kBusLines;
    rejected(config.lut(0, invalid_inputs, 0, false), pe::FabricError::BusLineOutOfRange);
    rejected(config.route_ext(pe::kExtOutputs, 0), pe::FabricError::ExtOutputOutOfRange);
    rejected(config.route_ext(0, pe::kBusLines), pe::FabricError::BusLineOutOfRange);
    rejected(config.route_int(pe::kInternalOutputs, 0), pe::FabricError::IntOutputOutOfRange);
    rejected(config.route_int(0, pe::kBusLines), pe::FabricError::BusLineOutOfRange);
}

inline void load_config_takes_177_clocks(Report& report) {
    pe::Brick brick{idle_program()};
    pe::FabricConfig config;
    expect_config_accepted(report, config.lut(0, {}, kLutAlwaysHigh, false), "LUT 0");
    expect_config_accepted(report, config.route_ext(kConfiguredOutput, pe::kLineLut),
                           "route external output");
    const auto before = brick.cycles();
    expect_true(report, brick.load_config(config).has_value(), "eFPGA config loads");
    expect_equal(report, brick.cycles() - before, std::uint64_t{pe::kCfgBits + 1},
                 "configuration shifts and update consume expected clocks");
    expect_equal(report, brick.ext_out(), kConfiguredOutputHigh,
                 "configured LUT reaches output pin");
}

inline void etpu_finishes_its_job_after_a_trap(Report& report) {
    constexpr std::array kProgramWords{kIllegalWord};
    constexpr pe::Trap kExpectedTrap{.pc = 0, .word = kIllegalWord};
    pe::Brick brick{program_of(report, std::span{kProgramWords})};
    preload_matrix(brick);
    pe::FabricConfig config;
    expect_config_accepted(report, config.route_ext(0, pe::kLineExt), "route external output");
    const auto loaded = brick.load_config(config);
    expect_true(report, !loaded && kExpectedTrap == loaded.error(),
                "configuration load preserves the first CPU trap");
    expect_equal(report, brick.cycles(), std::uint64_t{pe::kCfgBits + 1},
                 "a CPU trap does not interrupt the scan or update clocks");
    brick.set_ext_in(1);
    expect_equal(report, brick.ext_out(), std::uint8_t{1},
                 "configuration commits despite CPU trap");
    unsigned done = 0;
    for (unsigned cycle = 0; cycle < kMatrixRunCycles; ++cycle) {
        const auto stepped = brick.step();
        expect_true(report, !stepped && kExpectedTrap == stepped.error(),
                    "every later CPU step preserves the same trap");
        done += static_cast<unsigned>(brick.etpu_done());
    }
    expect_equal(report, done, 1U, "eTPU completes once despite the CPU trap");
    expect_equal(report, brick.sram(kResultAddress), kFirstMatrixResult,
                 "eTPU writes its result while the CPU is trapped");
}

inline void cpu_observes_etpu_writeback_through_shared_sram(Report& report) {
    constexpr std::array kProgramWords{std::uint16_t{0xF102}, kJmpZero};
    pe::Brick brick{program_of(report, std::span{kProgramWords})};
    preload_matrix(brick);
    pe::FabricConfig config;
    expect_config_accepted(report, config.route_ext(0, pe::kLineExt), "route external output");
    expect_true(report, brick.load_config(config).has_value(), "eFPGA config loads");
    brick.set_ext_in(1);

    bool completed = false;
    for (unsigned cycle = 0; cycle < kContendedMatrixCycles && !completed; ++cycle) {
        expect_true(report, brick.step().has_value(), "CPU does not trap while eTPU runs");
        completed = brick.etpu_done();
    }
    expect_true(report, completed, "eTPU completes");
    for (unsigned cycle = 0; cycle < kWritebackObservationCycles; ++cycle) {
        expect_true(report, brick.step().has_value(), "CPU keeps running after eTPU completes");
    }
    expect_equal(report, brick.cpu().reg(1), std::uint32_t{kFirstMatrixResult},
                 "CPU reads eTPU result through shared SRAM");
}

}  // namespace pe::test
