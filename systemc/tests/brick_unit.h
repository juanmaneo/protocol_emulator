// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Unit tests of one brick: the address map, the memory words of the decoder, the bridge arbiter and
// SRAM, the CPU on its bridges, the eTPU job, the serial client and the fabric configuration. The
// tests step pe::Brick directly, so they need no SystemC kernel, as the rest of the unit binary.
#pragma once

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <format>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>

#include "brick.h"
#include "bridge.h"
#include "efpga.h"
#include "etpu.h"
#include "isa.h"
#include "machine.h"
#include "report.h"
#include "result.h"
#include "words.h"

namespace pe::test {

// Holds the 32-bit word of the address-map test. CPU address 0x23 names SRAM words 6 and 7 of
// bridge 1, and the low half is in word 6.
inline constexpr std::uint8_t kWideAddr = 0x23;
inline constexpr std::size_t kWideBridge = 1;
inline constexpr std::uint8_t kWideWord = 6;
inline constexpr std::uint8_t kWideHighWord = 7;
inline constexpr std::uint32_t kWideValue = 0xDEADBEEF;
inline constexpr std::uint16_t kBeef = 0xBEEF;
inline constexpr std::uint16_t kDeadHalf = 0xDEAD;

// Holds the SRAM word and the values of the bridge tests. The clients are the arbiter's clients of
// one bridge: 0 is the CPU, 1 and 2 are eTPU ports and 3 is the serial client.
inline constexpr std::uint8_t kWordAddr = 3;
inline constexpr std::uint16_t kReadValue = 0x1234;
inline constexpr std::uint16_t kWriteValue = 0x5678;
inline constexpr std::size_t kPortClient = 1;
inline constexpr std::size_t kSecondPortClient = 2;
inline constexpr unsigned kGrantClocks = 5;
inline constexpr unsigned kPairClocks = 3;

// Holds the toggle loop of examples/toggle.hex, which the CPU runs with no memory, and the register
// and cycle count that the comparison checks.
inline constexpr std::uint8_t kToggleReg = 1;
inline constexpr unsigned kCompareCycles = 60;
inline constexpr auto kToggleLoop = std::to_array<std::uint16_t>({
    kLdiR1One,
    kOutR1,
    kDlyThree,
    kLdiR1Zero,
    kOutR1,
    kDlyThree,
    kJmpZero,
});
// Holds the words of the memory tests, named by what they encode (docs/isa.md section 3.3).
inline constexpr std::uint16_t kStoreR1Five = 0xF905;     // ST R1, 5
inline constexpr std::uint16_t kLoadR0Addr69 = 0xF045;    // LD R0, 0x45
inline constexpr std::uint16_t kStoreR7Addr127 = 0xFF7F;  // ST R7, 0x7F
// Bit 7 of a memory word is 0, so this word is illegal.
inline constexpr std::uint16_t kMemoryBit7 = 0xF080;
inline constexpr std::uint16_t kLdiR1Stored = 0xC25A;    // LDI R1, 0x5A
inline constexpr std::uint16_t kStoreR1Word0 = 0xF900;   // ST R1, 0x00: bridge 0
inline constexpr std::uint16_t kStoreR1Word20 = 0xF920;  // ST R1, 0x20: bridge 1
inline constexpr std::uint16_t kStoreR1Word40 = 0xF940;  // ST R1, 0x40: bridge 2
inline constexpr std::uint16_t kStoreR1Word60 = 0xF960;  // ST R1, 0x60: bridge 3
inline constexpr std::uint16_t kLoadR2Word60 = 0xF260;   // LD R2, 0x60
inline constexpr std::uint16_t kLoadR3Word0 = 0xF300;    // LD R3, 0x00
inline constexpr std::uint16_t kOutR2 = 0x9400;          // OUT R2
inline constexpr std::uint16_t kDlyLong = 0xD12C;        // DLY 300
inline constexpr auto kLdStProgram = std::to_array<std::uint16_t>({
    kLdiR1Stored,
    kStoreR1Word0,
    kStoreR1Word20,
    kStoreR1Word40,
    kStoreR1Word60,
    kLoadR2Word60,
    kLoadR3Word0,
    kOutR2,
});
inline constexpr auto kTrapAfterDelay = std::to_array<std::uint16_t>({kDlyLong, kIllegalWord});
// The byte that the memory test stores in every bridge and loads back into R2 and R3.
inline constexpr std::uint8_t kStoredByte = 0x5A;
inline constexpr unsigned kMemoryCycles = 120;
inline constexpr std::uint8_t kIllegalPc = 1;
inline constexpr unsigned kTrapLimit = 1000;

// Holds the matmul job of the eTPU tests. The default job reads its operands from SRAM words 0 to 3
// and writes the four result halves to words 4 to 7 (docs/brick_model.md section 5.3).
inline constexpr auto kMatmulOperands =
    std::to_array<std::uint16_t>({0xFE03, 0x0401, 0xFF05, 0x02FD});
inline constexpr auto kMatmulResults = std::to_array<std::uint16_t>({4, 0, 6, 0});
inline constexpr auto kUnwritten = std::array<std::uint16_t, pe::kResultHalves>{};
// The busy time is 26 clocks and 4 per stream word, so two stream words take 34 (section 5.4).
inline constexpr unsigned kMatmulBusyClocks = 34;
// Holds the clocks that count_job watches an eTPU for. It is longer than one matmul job, so the
// counts show every busy clock and done pulse of the job.
inline constexpr unsigned kEtpuRunClocks = 80;
inline constexpr std::uint16_t kAllOnes = 0xFFFF;
// Holds the two ports of eTPU 0: port a runs the matmul, and port b is the other port.
inline constexpr pe::PortSite kEtpu0PortA = pe::kEtpuSites.at(0).at(0);
inline constexpr pe::PortSite kEtpu0PortB = pe::kEtpuSites.at(0).at(1);

// Holds the serial client of bridge 1. Its fabric routes ext_in bit 0 to bit_in, bit 1 to shift and
// bit 2 to go, and drives ext_out bit 0 from rsp_bit and bit 1 from busy (docs/brick_model.md 4.2).
inline constexpr std::size_t kSerialBridge = 1;
inline constexpr unsigned kBitPin = 0;
inline constexpr unsigned kShiftPin = 1;
inline constexpr unsigned kGoPin = 2;
inline constexpr unsigned kRspOut = 0;
inline constexpr unsigned kBusyOut = 1;
inline constexpr std::uint8_t kSerialWord = 5;
// A command is busy for three clocks: the grant clock, the wait and the response clock.
inline constexpr unsigned kSerialBusyClocks = 3;
inline constexpr unsigned kSerialBusyLimit = 16;

// Holds the LUT and the external output of the fabric tests.
inline constexpr std::size_t kLutIndex = 1;
inline constexpr std::uint16_t kLutTruth = 0x8888;
inline constexpr std::size_t kRoutedOutput = 3;
// A load shifts the 176 configuration bits in and then updates, one clock each.
inline constexpr std::uint64_t kLoadClocks = pe::kCfgBits + 1;

// Holds the rows of the address map: a CPU address and the bridge and SRAM word of its low half.
struct AddressRow {
    std::uint8_t addr = 0;
    std::size_t bridge = 0;
    std::uint8_t word = 0;
};

inline constexpr auto kAddressRows = std::to_array<AddressRow>({
    {.addr = 0x00, .bridge = 0, .word = 0},
    {.addr = 0x03, .bridge = 0, .word = 6},
    {.addr = 0x23, .bridge = 1, .word = 6},
    {.addr = 0x45, .bridge = 2, .word = 10},
    {.addr = 0x7F, .bridge = 3, .word = 62},
});

// Holds one memory word, with the kind, register and address that the decoder must give it.
struct MemoryRow {
    std::uint16_t word = 0;
    pe::Kind kind = pe::Kind::Illegal;
    std::uint8_t reg = 0;
    std::uint16_t addr = 0;
};

inline constexpr auto kMemoryRows = std::to_array<MemoryRow>({
    {.word = kLoadR1Five, .kind = pe::Kind::Load, .reg = 1, .addr = 5},
    {.word = kStoreR1Five, .kind = pe::Kind::Store, .reg = 1, .addr = 5},
    {.word = kLoadR0Addr69, .kind = pe::Kind::Load, .reg = 0, .addr = 0x45},
    {.word = kStoreR7Addr127, .kind = pe::Kind::Store, .reg = 7, .addr = 0x7F},
});

// Returns `words` as a program with NOPs after them. The test programs all fit, so a program that
// does not is a bug in the test, and it throws.
inline pe::Program program_of(std::span<const std::uint16_t> words) {
    const pe::Result<pe::Program, pe::ProgramTooLong> program = pe::Program::from(words);
    if (!program) {
        throw std::length_error{"a test program does not fit in the instruction memory"};
    }
    return *program;
}

// Returns a program of NOPs, so the CPU does nothing.
inline pe::Program idle_program() { return program_of({}); }

// Returns `line` as the bus line that the fabric's route fields hold.
inline std::uint8_t line_of(std::size_t line) { return static_cast<std::uint8_t>(line); }

// Clocks `brick` once. Every test that expects no trap runs its CPU through here.
inline void clock_once(Report& report, pe::Brick& brick) {
    expect_true(report, brick.step().has_value(), "the CPU traps, which this test does not expect");
}

// Writes the matmul operands to SRAM words 0 to 3 of `bridge`.
inline void set_operands(pe::Brick& brick, std::size_t bridge) {
    for (std::size_t index = 0; index < kMatmulOperands.size(); ++index) {
        brick.set_sram(bridge, static_cast<std::uint8_t>(index), kMatmulOperands.at(index));
    }
}

// Checks the SRAM words of `bridge` from `first` on against `expected`.
inline void expect_sram(Report& report, const pe::Brick& brick, std::size_t bridge,
                        std::uint8_t first, std::span<const std::uint16_t> expected) {
    std::uint8_t word = first;
    for (const std::uint16_t value : expected) {
        expect_equal(report, brick.sram(bridge, word), value,
                     std::format("bridge {} word {}", bridge, word));
        ++word;
    }
}

// Loads `config` into the fabric of `bridge`. The idle CPU of these tests cannot trap during a
// load.
inline void load_fabric(Report& report, pe::Brick& brick, std::size_t bridge,
                        const pe::FabricConfig& config) {
    expect_true(report, brick.load_config(bridge, config).has_value(), "the configuration loads");
}

// Returns the fabric of eTPU 0's bridge, which drives its start from a constant one in LUT 0. With
// `port_b`, the same one drives the port select, so the job runs on port b.
inline pe::FabricConfig etpu0_config(bool port_b) {
    pe::FabricConfig config;
    config.lut(0, {}, kAllOnes, false);
    config.route_ext(pe::kEtpuStart.at(0).bit, line_of(pe::kLineLut));
    if (port_b) {
        config.route_ext(pe::kEtpuSel.at(0).bit, line_of(pe::kLineLut));
    }
    return config;
}

// Holds what one eTPU showed over a run: the clocks that began busy, and the done pulses.
struct JobCount {
    unsigned busy = 0;
    unsigned done = 0;
};

// Clocks `brick` for kEtpuRunClocks clocks and counts, for eTPU `etpu`, the clocks that begin busy
// and the done pulses. The CPU's trap is not checked here, because some tests run a job after a
// trap.
inline JobCount count_job(pe::Brick& brick, std::size_t etpu) {
    JobCount count;
    for (unsigned cycle = 0; cycle < kEtpuRunClocks; ++cycle) {
        count.busy += brick.etpu_busy(etpu) ? 1U : 0U;
        count.done += brick.etpu_done(etpu) ? 1U : 0U;
        static_cast<void>(brick.step());
    }
    return count;
}

// Returns the grants of `bridge` over `clocks` clocks while `requests` stay up: one digit per grant
// and "-" for a clock with no grant.
inline std::string grants_over(pe::Bridge& bridge, const pe::ClientRequests& requests,
                               unsigned clocks) {
    std::string grants;
    for (unsigned cycle = 0; cycle < clocks; ++cycle) {
        const std::optional<pe::Grant> grant = bridge.arbitrate(requests);
        grants += grant ? std::format("{}", grant->client) : std::string{"-"};
        bridge.clock(grant);
    }
    return grants;
}

// Holds a run of configuration bits: `count` bits from bit `first`.
struct BitRange {
    std::size_t first = 0;
    std::size_t count = 0;
};

// Returns the bits of `range` as text, lowest bit first.
inline std::string bit_text(const pe::ConfigBits& bits, BitRange range) {
    std::string text;
    for (std::size_t offset = 0; offset < range.count; ++offset) {
        text += bits.at(range.first + offset) ? '1' : '0';
    }
    return text;
}

// Holds the pins of the serial bridge for one clock: the bit to shift in, shift and go.
struct SerialPins {
    bool data = false;
    bool shift = false;
    bool go = false;
};

// Returns the external inputs of the serial bridge for `pins`.
inline std::uint8_t serial_input(SerialPins pins) {
    const unsigned value = (pins.data ? 1U << kBitPin : 0U) | (pins.shift ? 1U << kShiftPin : 0U) |
                           (pins.go ? 1U << kGoPin : 0U);
    return static_cast<std::uint8_t>(value);
}

// Returns the fabric of the serial bridge, which connects the serial client to its pins.
inline pe::FabricConfig serial_config() {
    pe::FabricConfig config;
    config.route_int(pe::kBitIn, line_of(pe::kLineExt + kBitPin));
    config.route_int(pe::kShift, line_of(pe::kLineExt + kShiftPin));
    config.route_int(pe::kGo, line_of(pe::kLineExt + kGoPin));
    config.route_ext(kRspOut, line_of(pe::kLineRsp));
    config.route_ext(kBusyOut, line_of(pe::kLineBusy));
    return config;
}

// Returns the 23-bit command that writes `request.wdata` to SRAM word `request.addr`, or reads that
// word when `request.write` is false (docs/brick_model.md section 4.2 and rtl/br_efpga_client.sv).
inline std::uint32_t make_command(const pe::Request& request) {
    const std::uint32_t write_bit = request.write ? (1U << pe::SerialClient::kWriteBit) : 0U;
    const auto addr_bits = static_cast<std::uint32_t>(request.addr) << pe::SerialClient::kAddrShift;
    return write_bit | addr_bits | static_cast<std::uint32_t>(request.wdata);
}

// Holds the reply to one command: the first 16 response bits that were shown while the command
// shifted in, which answer the command before it, and the clocks that the client was busy.
struct SerialReply {
    std::uint16_t response = 0;
    unsigned busy_clocks = 0;
};

// Shifts `command` into the serial client MSB first, pulses go and waits until the client is idle.
inline SerialReply send_command(Report& report, pe::Brick& brick, std::uint32_t command) {
    SerialReply reply;
    for (unsigned index = 0; index < pe::SerialClient::kCmdBits; ++index) {
        if (index < pe::kHalfBits) {
            const unsigned sampled = pe::bit_of(brick.ext_out(kSerialBridge), kRspOut) ? 1U : 0U;
            reply.response = static_cast<std::uint16_t>(
                (static_cast<std::uint32_t>(reply.response) << 1U) | sampled);
        }
        const bool data = pe::bit_of(command, pe::SerialClient::kCmdBits - 1U - index);
        brick.set_ext_in(kSerialBridge, serial_input({.data = data, .shift = true}));
        clock_once(report, brick);
    }
    brick.set_ext_in(kSerialBridge, serial_input({.go = true}));
    clock_once(report, brick);
    brick.set_ext_in(kSerialBridge, serial_input({}));
    while (pe::bit_of(brick.ext_out(kSerialBridge), kBusyOut) &&
           reply.busy_clocks < kSerialBusyLimit) {
        ++reply.busy_clocks;
        clock_once(report, brick);
    }
    return reply;
}

// Each test below runs one part of the brick. The names say what is checked, and the comments give
// the timing or the bit layout that the check depends on.

inline void address_map_follows_the_spec(Report& report) {
    for (const AddressRow& row : kAddressRows) {
        const pe::Location at = pe::locate(row.addr);
        expect_equal(report, at.bridge, row.bridge, std::format("bridge of {:#04x}", row.addr));
        expect_equal(report, at.word, row.word, std::format("word of {:#04x}", row.addr));
    }
    pe::Brick brick{idle_program()};
    brick.set_sram(kWideBridge, kWideWord, kBeef);
    brick.set_sram(kWideBridge, kWideHighWord, kDeadHalf);
    expect_equal(report, brick.word(kWideAddr), kWideValue,
                 "the low half is the lower SRAM word and the high half the next one");
}

inline void load_and_store_decode_with_memory(Report& report) {
    for (const MemoryRow& row : kMemoryRows) {
        const pe::Instr instr = pe::decode_memory(row.word);
        expect_equal(report, instr.kind, row.kind, std::format("kind of {:04X}", row.word));
        expect_equal(report, instr.reg, row.reg, std::format("register of {:04X}", row.word));
        expect_equal(report, instr.value, row.addr, std::format("address of {:04X}", row.word));
    }
    expect_equal(report, pe::decode_memory(kMemoryBit7).kind, pe::Kind::Illegal,
                 "bit 7 of a memory word is illegal");
    expect_equal(report, pe::decode(kLoadR1Five).kind, pe::Kind::Illegal,
                 "decode leaves LD and ST to decode_memory");
}

inline void bridge_grants_round_robin(Report& report) {
    pe::ClientRequests every{};
    std::ranges::fill(every, pe::Request{});
    pe::Bridge all_bridge;
    expect_equal(report, grants_over(all_bridge, every, kGrantClocks), std::string{"01230"},
                 "all four clients take turns");
    pe::ClientRequests pair{};
    pair.at(kPortClient) = pe::Request{};
    pair.at(pe::kEfpgaClient) = pe::Request{};
    pe::Bridge pair_bridge;
    expect_equal(report, grants_over(pair_bridge, pair, kPairClocks), std::string{"131"},
                 "the round robin skips idle clients");
}

inline void bridge_responds_two_clocks_after_a_grant(Report& report) {
    pe::Bridge bridge;
    bridge.set_word(kWordAddr, kReadValue);
    const pe::Request read_request{.write = false, .addr = kWordAddr, .wdata = 0};
    const pe::Request write_request{.write = true, .addr = kWordAddr, .wdata = kWriteValue};
    bridge.clock(pe::Grant{.client = kSecondPortClient, .request = read_request});
    expect_true(report, !bridge.response(kSecondPortClient),
                "no response in the clock after the grant");
    bridge.clock(pe::Grant{.client = pe::kCpuClient, .request = write_request});
    expect_equal(report, bridge.response(kSecondPortClient).value_or(0), kReadValue,
                 "the read responds two clocks after its grant, with the word of that grant");
    expect_true(report, !bridge.response(pe::kCpuClient), "the write is not answered yet");
    bridge.clock(std::nullopt);
    expect_equal(report, bridge.response(pe::kCpuClient).value_or(0), kWriteValue,
                 "the write responds with the word it wrote");
}

inline void brick_cpu_matches_the_machine_without_memory(Report& report) {
    const pe::Program program = program_of(kToggleLoop);
    pe::Machine<pe::kBrickSlices> machine{program};
    pe::Brick brick{program};
    for (unsigned cycle = 1; cycle <= kCompareCycles; ++cycle) {
        const pe::Result<void, pe::Trap> ran = machine.step();
        const pe::Result<void, pe::Trap> brick_ran = brick.step();
        expect_equal(report, brick_ran.has_value(), ran.has_value(),
                     std::format("ran in cycle {}", cycle));
        expect_equal(report, brick.pc(), machine.pc(), std::format("pc in cycle {}", cycle));
        expect_equal(report, brick.pins_out(), machine.pins_out(),
                     std::format("pins_out in cycle {}", cycle));
        expect_equal(report, brick.cpu().reg(kToggleReg), machine.reg(kToggleReg),
                     std::format("R1 in cycle {}", cycle));
    }
}

inline void ld_and_st_reach_every_bridge(Report& report) {
    pe::Brick brick{program_of(kLdStProgram)};
    for (unsigned cycle = 0; cycle < kMemoryCycles; ++cycle) {
        clock_once(report, brick);
    }
    for (std::size_t bridge = 0; bridge < pe::kBridges; ++bridge) {
        expect_equal(report, brick.sram(bridge, 0), kStoredByte,
                     std::format("bridge {} holds the stored byte", bridge));
    }
    expect_equal(report, brick.cpu().reg(2), kStoredByte, "LD R2 reads the byte back");
    expect_equal(report, brick.cpu().reg(3), kStoredByte, "LD R3 reads the byte back");
    expect_equal(report, brick.pins_out(), kStoredByte, "OUT R2 drives the byte");
}

inline void etpu_matmul_runs_on_port_a(Report& report) {
    const std::size_t bridge = kEtpu0PortA.bridge;
    pe::Brick brick{idle_program()};
    load_fabric(report, brick, pe::kEtpuStart.at(0).bridge, etpu0_config(false));
    set_operands(brick, bridge);
    const JobCount job = count_job(brick, 0);
    expect_equal(report, job.busy, kMatmulBusyClocks, "busy clocks of the matmul");
    expect_equal(report, job.done, 1U, "one done pulse");
    expect_sram(report, brick, bridge, pe::kDefaultResultAddr, kMatmulResults);
    expect_true(report, !brick.cpu().trapped(), "the idle CPU does not trap");
}

inline void etpu_port_b_reads_bridge_one(Report& report) {
    pe::Brick brick{idle_program()};
    load_fabric(report, brick, pe::kEtpuStart.at(0).bridge, etpu0_config(true));
    set_operands(brick, kEtpu0PortB.bridge);
    const JobCount job = count_job(brick, 0);
    expect_equal(report, job.busy, kMatmulBusyClocks, "busy clocks of the matmul on port b");
    expect_equal(report, job.done, 1U, "one done pulse");
    expect_sram(report, brick, kEtpu0PortB.bridge, pe::kDefaultResultAddr, kMatmulResults);
    expect_sram(report, brick, kEtpu0PortA.bridge, pe::kDefaultResultAddr, kUnwritten);
}

inline void serial_client_writes_and_reads_through_bridge_one(Report& report) {
    pe::Brick brick{idle_program()};
    load_fabric(report, brick, kSerialBridge, serial_config());
    const SerialReply wrote = send_command(
        report, brick, make_command({.write = true, .addr = kSerialWord, .wdata = kBeef}));
    expect_equal(report, brick.sram(kSerialBridge, kSerialWord), kBeef,
                 "the write reaches the SRAM");
    expect_equal(report, wrote.busy_clocks, kSerialBusyClocks, "a write is busy for three clocks");
    const SerialReply read = send_command(
        report, brick, make_command({.write = false, .addr = kSerialWord, .wdata = 0}));
    expect_equal(report, read.response, kBeef, "the response to the write is the word written");
    expect_equal(report, read.busy_clocks, kSerialBusyClocks, "a read is busy for three clocks");
    const SerialReply reread = send_command(
        report, brick, make_command({.write = false, .addr = kSerialWord, .wdata = 0}));
    expect_equal(report, reread.response, kBeef, "the response to the read is the word read");
}

inline void fabric_config_follows_the_bit_layout(Report& report) {
    // LUT 1 starts at bit kLutBits: its truth table, four input selects and its register bit.
    constexpr BitRange kLutOne{.first = pe::kLutBits, .count = pe::kLutBits};
    // External output 0 has its route at kRouteBase. Internal output go is the tenth route.
    constexpr BitRange kRouteExt0{.first = pe::kRouteBase, .count = pe::kSelectBits};
    constexpr BitRange kRouteGo{
        .first = pe::kRouteBase + ((pe::kExtOutputs + pe::kGo) * pe::kSelectBits),
        .count = pe::kSelectBits,
    };
    pe::FabricConfig config;
    config.lut(kLutIndex, {1, 2, 3, 4}, kLutTruth, true);
    config.route_ext(0, line_of(pe::kLineLut));
    config.route_int(pe::kGo, line_of(pe::kLineRsp));
    const pe::ConfigBits& bits = config.bits();
    expect_equal(report, bits.size(), pe::kCfgBits, "the chain holds 176 bits");
    expect_equal(report, bit_text(bits, {.first = 0, .count = pe::kLutBits}),
                 std::string(pe::kLutBits, '0'), "LUT 0 is clear");
    // The truth table 0x8888 sets bits 3, 7, 11 and 15. Input k selects line k + 1, so the
    // selects are 1, 2, 3 and 4, and the register bit is set.
    expect_equal(report, bit_text(bits, kLutOne),
                 std::string{"0001000100010001"
                             "1000"
                             "0100"
                             "1100"
                             "0010"
                             "1"},
                 "LUT 1 holds its truth table, selects and register bit");
    expect_equal(report, bit_text(bits, kRouteExt0), std::string{"1001"},
                 "external output 0 routes line 9, which is LUT 0");
    expect_equal(report, bit_text(bits, kRouteGo), std::string{"0111"},
                 "go routes line 14, which is rsp_bit");
}

inline void load_config_takes_177_clocks(Report& report) {
    pe::Brick brick{idle_program()};
    expect_equal(report, brick.ext_out(0), std::uint8_t{0},
                 "no output before the configuration loads");
    pe::FabricConfig config;
    config.lut(0, {}, kAllOnes, false);
    config.route_ext(kRoutedOutput, line_of(pe::kLineLut));
    const std::uint64_t before = brick.cycles();
    load_fabric(report, brick, 0, config);
    expect_equal(report, brick.cycles() - before, kLoadClocks, "176 shifts and one update");
    expect_equal(report, brick.ext_out(0), static_cast<std::uint8_t>(1U << kRoutedOutput),
                 "LUT 0 drives external output 3 after the load");
}

inline void etpu_finishes_its_job_after_a_trap(Report& report) {
    pe::Brick brick{program_of(kTrapAfterDelay)};
    pe::FabricConfig config;
    config.route_ext(pe::kEtpuStart.at(0).bit, line_of(pe::kLineExt));
    load_fabric(report, brick, pe::kEtpuStart.at(0).bridge, config);
    set_operands(brick, kEtpu0PortA.bridge);
    unsigned cycle = 0;
    while (!brick.cpu().trapped() && cycle < kTrapLimit) {
        static_cast<void>(brick.step());
        ++cycle;
    }
    expect_true(report, brick.cpu().trapped(), "the illegal word traps");
    const pe::Trap trap = brick.cpu().trap().value_or(pe::Trap{});
    expect_equal(report, trap.pc, kIllegalPc, "the trap names pc 1");
    expect_equal(report, trap.word, kIllegalWord, "the trap names the illegal word");
    brick.set_ext_in(pe::kEtpuStart.at(0).bridge, 1);
    const JobCount job = count_job(brick, 0);
    expect_equal(report, job.busy, kMatmulBusyClocks,
                 "the job runs its busy clocks after the trap");
    expect_equal(report, job.done, 1U, "one done pulse after the trap");
    expect_sram(report, brick, kEtpu0PortA.bridge, pe::kDefaultResultAddr, kMatmulResults);
    expect_true(report, brick.cpu().trapped(), "the CPU stays trapped while the eTPU runs");
}

}  // namespace pe::test
