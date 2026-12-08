// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Instruction words used by the tests, named by what they encode. They are the words of
// the programs in examples/, so a test reads as the assembly it stands for.
#pragma once

#include <cstdint>

namespace pe::test {

// Holds the words of examples/toggle.hex.
inline constexpr std::uint16_t kLdiR1One = 0xC201;   // LDI R1, 1
inline constexpr std::uint16_t kOutR1 = 0x9200;      // OUT R1
inline constexpr std::uint16_t kDlyThree = 0xD003;   // DLY 3
inline constexpr std::uint16_t kLdiR1Zero = 0xC200;  // LDI R1, 0
inline constexpr std::uint16_t kJmpZero = 0x8000;    // JMP 0

// Holds the words of examples/trap.hex.
inline constexpr std::uint16_t kLdiR3Five = 0xC605;  // LDI R3, 5
inline constexpr std::uint16_t kOutR3 = 0x9600;      // OUT R3
// JMP condition 7 is illegal, so the machine traps when this word reaches EX.
inline constexpr std::uint16_t kIllegalWord = 0x8E00;
// Sub-opcode 7 is load or store in the Rust model. This model has no data memory, so it decodes
// the word as illegal, and the command line refuses any program that contains it.
inline constexpr std::uint16_t kLoadR1Five = 0xF105;  // LD R1, 5

// Holds other words that the decoder tests use. Several are illegal or have unused bits set.
inline constexpr std::uint16_t kAddAbRam = 0x028A;     // add ab, ram, r1, r2
inline constexpr std::uint16_t kJphPin1To4 = 0x8A44;   // jph 1, 4
inline constexpr std::uint16_t kWaitHigh0 = 0xB800;    // wait high, 0
inline constexpr std::uint16_t kInR2 = 0xA400;         // in r2
inline constexpr std::uint16_t kNopWithJunk = 0xEFFF;  // NOP with its unused bits set
inline constexpr std::uint16_t kIllegalSrc = 0x0A00;   // ALU word, source 5
inline constexpr std::uint16_t kIllegalDst = 0x0140;   // ALU word, destination 5
inline constexpr std::uint16_t kIllegalCond = 0x8E00;  // JMP, condition 7

}  // namespace pe::test
