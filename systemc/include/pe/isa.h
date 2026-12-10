// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Instruction set of the protocol emulator, as specified in docs/isa.md. Decoding is
// constexpr, so the unit tests check it at compile time. Each field is an enum whose
// underlying value is its encoding, and each bit range is a named BitField, so no code
// compares or shifts by a bare number that has a meaning.
#pragma once

#include <cstddef>
#include <cstdint>
#include <optional>
#include <utility>

namespace pe {

// The JMP address field is 6 bits wide, so no jump can reach past this many words.
inline constexpr std::size_t kImemWords = 64;
// The register fields are 3 bits wide, so they address R0 to R7.
inline constexpr std::size_t kNumRegs = 8;
// Empty instruction memory holds NOP, so a fetch past the end of a program does nothing.
inline constexpr std::uint16_t kNopWord = 0xE000;

// Bit 15 of a word selects the class (docs/isa.md section 3).
enum class WordClass : std::uint8_t { Alu = 0, Control = 1 };

// Bits 14:12 of a control word select the sub-opcode (docs/isa.md section 3.2). Mem is LD and ST,
// which only a machine with data memory runs (see decode_memory).
enum class CtrlOp : std::uint8_t {
    Jmp = 0,
    Out = 1,
    In = 2,
    Wait = 3,
    Ldi = 4,
    Dly = 5,
    Nop = 6,
    Mem = 7,
};

// Bits 14:12 of an ALU word select the function (docs/isa.md section 3.1).
enum class AluOp : std::uint8_t {
    Add = 0,
    Adc = 1,
    Sub = 2,
    Sbc = 3,
    And = 4,
    Or = 5,
    Xor = 6,
    Andn = 7,
};
// Selects where the R and S operands come from (docs/isa.md section 3.1).
enum class Src : std::uint8_t { Aq = 0, Ab = 1, Zq = 2, Zb = 3, Za = 4 };
// Selects where the result goes (docs/isa.md section 3.1).
enum class Dst : std::uint8_t { Q = 0, Nop = 1, Ram = 2, RamShr = 3, RamShl = 4 };
// Holds the condition that a JMP tests (docs/isa.md section 3.2).
enum class Cond : std::uint8_t {
    Always = 0,
    Zero = 1,
    NotZero = 2,
    Carry = 3,
    NotCarry = 4,
    PinHigh = 5,
    PinLow = 6,
};
// Holds the pin level that a WAIT waits for (docs/isa.md section 3.2).
enum class Level : std::uint8_t { Low = 0, High = 1 };
// Classifies a decoded word. Illegal is the one that traps when it reaches EX. Load and Store are
// decoded only by decode_memory.
enum class Kind : std::uint8_t { Illegal, Alu, Jmp, Out, In, Wait, Ldi, Dly, Nop, Load, Store };

// Holds one decoded word. `word` is kept for every kind so that a trap can report it.
struct Instr {
    Kind kind = Kind::Illegal;
    std::uint16_t word = 0;
    AluOp op = AluOp::Add;
    Src src = Src::Aq;
    Dst dst = Dst::Q;
    Cond cond = Cond::Always;
    // Holds the level that a WAIT waits for. Only WAIT words set it.
    Level level = Level::Low;
    // Holds the register that an ALU word reads as R, or that OUT, IN, LDI, LD and ST use.
    std::uint8_t reg = 0;
    // Holds the register that an ALU word reads as S. It is also the RAM write address.
    std::uint8_t rb = 0;
    std::uint8_t pin = 0;
    // Holds the JMP target, the LDI immediate, the DLY count or the LD and ST word address,
    // whichever the kind uses.
    std::uint16_t value = 0;
};

namespace detail {

// Describes a run of `width` bits in a word, starting at bit `shift`.
struct BitField {
    unsigned shift;
    unsigned width;
};

// Names each bit field of docs/isa.md section 3 once, so the decoder never uses a bare shift.
inline constexpr BitField kClass{.shift = 15, .width = 1};
inline constexpr BitField kCtrlOp{.shift = 12, .width = 3};
inline constexpr BitField kAluFn{.shift = 12, .width = 3};
inline constexpr BitField kSrc{.shift = 9, .width = 3};
inline constexpr BitField kDst{.shift = 6, .width = 3};
inline constexpr BitField kRegA{.shift = 3, .width = 3};
inline constexpr BitField kRegB{.shift = 0, .width = 3};
inline constexpr BitField kCtrlReg{.shift = 9, .width = 3};
inline constexpr BitField kJmpCond{.shift = 9, .width = 3};
inline constexpr BitField kJmpPin{.shift = 6, .width = 3};
inline constexpr BitField kJmpAddr{.shift = 0, .width = 6};
inline constexpr BitField kWaitLevel{.shift = 11, .width = 1};
inline constexpr BitField kWaitPin{.shift = 8, .width = 3};
inline constexpr BitField kLdiImm{.shift = 0, .width = 8};
inline constexpr BitField kDlyCount{.shift = 0, .width = 12};
inline constexpr BitField kMemStore{.shift = 11, .width = 1};
inline constexpr BitField kMemReg{.shift = 8, .width = 3};
inline constexpr BitField kMemZero{.shift = 7, .width = 1};
inline constexpr BitField kMemAddr{.shift = 0, .width = 7};

// Returns the bits of `word` that `field` covers, shifted down to bit 0.
constexpr unsigned extract(std::uint16_t word, BitField field) {
    const unsigned mask = (1U << field.width) - 1U;
    return (static_cast<unsigned>(word) >> field.shift) & mask;
}

// Returns the enumerator whose encoding is `field`, or nothing if `field` is past `last`, the
// last encoding the field assigns.
template <typename E>
constexpr std::optional<E> enum_at(unsigned field, E last) {
    if (field > static_cast<unsigned>(std::to_underlying(last))) {
        return std::nullopt;
    }
    return static_cast<E>(field);
}

// Decodes an ALU word. Only src and dst have undefined encodings, so only they can make the word
// illegal.
constexpr Instr decode_alu(std::uint16_t word) {
    Instr instr;
    instr.word = word;
    const std::optional<Src> src = enum_at(extract(word, kSrc), Src::Za);
    const std::optional<Dst> dst = enum_at(extract(word, kDst), Dst::RamShl);
    if (!src || !dst) {
        return instr;
    }
    instr.kind = Kind::Alu;
    instr.op = static_cast<AluOp>(extract(word, kAluFn));
    instr.src = *src;
    instr.dst = *dst;
    instr.reg = static_cast<std::uint8_t>(extract(word, kRegA));
    instr.rb = static_cast<std::uint8_t>(extract(word, kRegB));
    return instr;
}

// Decodes a control word. Each sub-opcode reads its own fields, and an undefined sub-opcode or JMP
// condition leaves the word Kind::Illegal.
constexpr Instr decode_ctrl(std::uint16_t word) {
    Instr instr;
    instr.word = word;
    const std::optional<CtrlOp> op = enum_at(extract(word, kCtrlOp), CtrlOp::Mem);
    if (!op) {
        return instr;
    }
    switch (*op) {
    case CtrlOp::Jmp: {
        const std::optional<Cond> cond = enum_at(extract(word, kJmpCond), Cond::PinLow);
        if (!cond) {
            return instr;
        }
        instr.kind = Kind::Jmp;
        instr.cond = *cond;
        instr.pin = static_cast<std::uint8_t>(extract(word, kJmpPin));
        instr.value = static_cast<std::uint16_t>(extract(word, kJmpAddr));
        return instr;
    }
    case CtrlOp::Out:
        instr.kind = Kind::Out;
        instr.reg = static_cast<std::uint8_t>(extract(word, kCtrlReg));
        return instr;
    case CtrlOp::In:
        instr.kind = Kind::In;
        instr.reg = static_cast<std::uint8_t>(extract(word, kCtrlReg));
        return instr;
    case CtrlOp::Wait:
        instr.kind = Kind::Wait;
        instr.level = static_cast<Level>(extract(word, kWaitLevel));
        instr.pin = static_cast<std::uint8_t>(extract(word, kWaitPin));
        return instr;
    case CtrlOp::Ldi:
        instr.kind = Kind::Ldi;
        instr.reg = static_cast<std::uint8_t>(extract(word, kCtrlReg));
        instr.value = static_cast<std::uint16_t>(extract(word, kLdiImm));
        return instr;
    case CtrlOp::Dly:
        instr.kind = Kind::Dly;
        instr.value = static_cast<std::uint16_t>(extract(word, kDlyCount));
        return instr;
    case CtrlOp::Nop:
        instr.kind = Kind::Nop;
        return instr;
    case CtrlOp::Mem:
        // Only decode_memory reads LD and ST, so a machine without memory keeps the word illegal.
        return instr;
    }
    std::unreachable();
}

// Decodes a load or store, which sub-opcode 7 of a control word holds. Bit 7 must be zero.
constexpr Instr decode_mem(std::uint16_t word) {
    Instr instr;
    instr.word = word;
    if (0 != extract(word, kMemZero)) {
        return instr;
    }
    instr.kind = 0 != extract(word, kMemStore) ? Kind::Store : Kind::Load;
    instr.reg = static_cast<std::uint8_t>(extract(word, kMemReg));
    instr.value = static_cast<std::uint16_t>(extract(word, kMemAddr));
    return instr;
}

}  // namespace detail

// Decodes one word. Unused bits are ignored. A word that is not a defined instruction
// decodes to `Kind::Illegal`, and the machine traps when it reaches EX. Sub-opcode 7 is illegal
// here, because a machine without data memory cannot run LD or ST.
constexpr Instr decode(std::uint16_t word) {
    const auto word_class = static_cast<WordClass>(detail::extract(word, detail::kClass));
    return WordClass::Alu == word_class ? detail::decode_alu(word) : detail::decode_ctrl(word);
}

// Returns whether `word` is a load or a store, which sub-opcode 7 holds. Such a word is illegal to
// a machine without data memory.
constexpr bool is_memory_word(std::uint16_t word) {
    const auto word_class = static_cast<WordClass>(detail::extract(word, detail::kClass));
    return WordClass::Control == word_class &&
           static_cast<unsigned>(std::to_underlying(CtrlOp::Mem)) ==
               detail::extract(word, detail::kCtrlOp);
}

// Decodes one word for a machine with data memory. It is `decode`, except that sub-opcode 7 is LD
// or ST, as docs/isa.md section 3.3 defines them.
constexpr Instr decode_memory(std::uint16_t word) {
    return is_memory_word(word) ? detail::decode_mem(word) : decode(word);
}

}  // namespace pe
