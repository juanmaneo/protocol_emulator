// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The five-stage pipeline, the C++ counterpart of src/cpu.rs. One `step` is one clock
// cycle. This header has no SystemC dependency, so constant evaluation can run it.
#pragma once

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <expected>
#include <format>
#include <iterator>
#include <optional>
#include <ostream>
#include <span>
#include <string_view>
#include <utility>

#include "datapath.h"
#include "isa.h"
#include "result.h"

namespace pe {

// An illegal instruction reached EX. The machine halts.
struct Trap {
    std::uint8_t pc = 0;
    std::uint16_t word = 0;
    friend constexpr bool operator==(const Trap&, const Trap&) = default;
};

// Describes a listing that is longer than the instruction memory. `words` is its length, for the
// error message.
struct ProgramTooLong {
    std::size_t words = 0;
};

// Holds the instruction memory as loaded: the program followed by NOPs. It is built through
// `from`, so a Machine can be constructed from it without failing.
struct Program {
    std::array<std::uint16_t, kImemWords> image{};

    // Fails instead of cutting the listing, so a program that does not fit is reported. A fetch
    // past the end of the program reads a NOP, so the machine runs no stray code.
    [[nodiscard]] static constexpr Result<Program, ProgramTooLong>
    from(std::span<const std::uint16_t> words) {
        if (words.size() > kImemWords) {
            return std::unexpected(ProgramTooLong{.words = words.size()});
        }
        Program program{};
        program.image.fill(kNopWord);
        std::ranges::copy(words, program.image.begin());
        return program;
    }
};

// Describes one data memory access, as the events of docs/isa.md section 6.1 report it.
struct Access {
    // Is true for ST, which writes the word, and false for LD, which reads it.
    bool write = false;
    std::uint8_t addr = 0;
    // Holds the whole 32-bit word: what LD read, or what ST wrote, zero-extended to 32 bits.
    std::uint32_t value = 0;
    friend constexpr bool operator==(const Access&, const Access&) = default;
};

// A trap is reported as a transaction, so the monitor sees it in order with the cycles before it.
enum class Outcome : std::uint8_t { Ran, Trapped };

// Describes one cycle as seen from outside the model: what the trace prints, or the trap, and the
// events of the cycle.
struct Transaction {
    Outcome outcome = Outcome::Ran;
    // Cycles count from 1. A trap carries the number of the cycle it happened in.
    std::uint64_t cycle = 0;
    std::uint8_t pc = 0;
    std::uint8_t pins_out = 0;
    Trap trap{};
    // Holds the pin value that an OUT drove in MEM during this cycle. A trapping cycle keeps it,
    // because MEM runs before EX.
    std::optional<std::uint8_t> out;
    // Holds the data memory access that EX completed during this cycle.
    std::optional<Access> access;
};

// Returns the name the trace prints for an outcome. The switch covers every outcome, so a new one
// does not compile until it has a name.
constexpr std::string_view outcome_name(Outcome outcome) {
    switch (outcome) {
    case Outcome::Ran:
        return "ran";
    case Outcome::Trapped:
        return "trapped";
    }
    std::unreachable();
}

// Prints a transaction for a person reading a failure. The CLI prints the trace itself, in the
// format docs/isa.md section 6 fixes.
inline std::ostream& operator<<(std::ostream& out, const Transaction& transaction) {
    std::format_to(std::ostreambuf_iterator<char>{out}, "{} cycle {} pc {:02X} pins_out {:02X}",
                   outcome_name(transaction.outcome), transaction.cycle, transaction.pc,
                   transaction.pins_out);
    return out;
}

namespace detail {

struct RegWrite {
    std::uint8_t reg = 0;
    std::uint32_t value = 0;
};

struct Fetched {
    std::uint8_t pc = 0;
    std::uint16_t word = 0;
};

struct Decoded {
    std::uint8_t pc = 0;
    Instr instr;
};

// Holds what an instruction leaves for MEM and WB. A bubble leaves nothing.
struct Pending {
    // The register write is performed in WB.
    std::optional<RegWrite> wb;
    // The output pin value is driven in MEM.
    std::optional<std::uint8_t> pin_out;
};

// Says how EX ended. Stall keeps the instruction in EX, and Taken squashes the younger slots.
enum class ExecKind : std::uint8_t { Done, Stall, Taken };

struct Exec {
    ExecKind kind = ExecKind::Done;
    Pending pending;
    std::uint8_t target = 0;
};

}  // namespace detail

// One data access that EX asks the memory for: a load, or a store of `wdata`. A load ignores
// `wdata`.
struct MemRequest {
    bool write = false;
    std::uint8_t addr = 0;
    std::uint32_t wdata = 0;
};

// The data memory of a machine that has none. Its LD and ST words are illegal, so EX makes no
// access. A machine with memory names a type with the same members, as CpuPort does.
struct NoMemory {
    static constexpr bool kHasMemory = false;

    // Never runs: a machine without memory decodes no LD or ST.
    [[nodiscard]] static constexpr std::optional<std::uint32_t>
    access(const MemRequest& /*request*/) {
        std::unreachable();
    }
};

// Models a protocol emulator with `S` slices and data memory `Memory`. It has no SystemC
// dependency, so the tests can run it at compile time.
template <Slices S, typename Memory = NoMemory>
class Machine {
public:
    // The pipeline starts empty, so the first step fetches address 0.
    explicit constexpr Machine(const Program& program) : imem_(program.image) {}

    // Sets the input pins that IN, WAIT and JMP sample in EX. The caller sets them before each
    // step.
    constexpr void set_pins_in(std::uint8_t pins) { pins_in_ = pins; }
    // Returns the output pins. They change only when an OUT reaches MEM, and hold their value until
    // the next OUT.
    [[nodiscard]] constexpr std::uint8_t pins_out() const { return pins_out_; }
    // Returns the address of the next instruction to be fetched.
    [[nodiscard]] constexpr std::uint8_t pc() const { return pc_; }
    // Returns the number of completed cycles. A trapping cycle is not counted, because the trace
    // stops before it.
    [[nodiscard]] constexpr std::uint64_t cycles() const { return cycles_; }
    // Returns register `index` as one word, so a test can check a register without knowing how the
    // slices split it.
    [[nodiscard]] constexpr std::uint32_t reg(std::uint8_t index) const {
        return dp_.read_reg(index);
    }
    // Returns Q as one word, so a test can check it without knowing the slice layout.
    [[nodiscard]] constexpr std::uint32_t q() const { return dp_.q(); }
    // Returns Z, which is set when the last ALU result was zero.
    [[nodiscard]] constexpr bool zero() const { return z_; }
    // Returns C, the carry of the last arithmetic operation. ADC and SBC read it as their carry in,
    // and logic operations leave it unchanged.
    [[nodiscard]] constexpr bool carry() const { return c_; }
    // Returns whether a trap has halted the machine. The flag stays set, because every later step
    // returns the same trap.
    [[nodiscard]] constexpr bool trapped() const { return trap_.has_value(); }
    // Returns the trap that halted the machine, or nothing while it still runs, so the caller can
    // report the illegal word.
    [[nodiscard]] constexpr std::optional<Trap> trap() const { return trap_; }
    // Returns the pin value that the last step drove in MEM, or nothing if no OUT reached MEM.
    [[nodiscard]] constexpr std::optional<std::uint8_t> last_out() const { return out_; }
    // Returns the memory access that the last step completed in EX, or nothing if it made none.
    [[nodiscard]] constexpr std::optional<Access> last_access() const { return access_; }
    // Returns the data memory, so a test can read its state.
    [[nodiscard]] constexpr const Memory& memory() const { return memory_; }
    // Returns the data memory mutably, so the owner of the machine can serve its accesses.
    [[nodiscard]] constexpr Memory& memory_mut() { return memory_; }

    // Runs one clock cycle. Once trapped, every further call returns the same trap, so a caller
    // cannot step past it.
    [[nodiscard]] constexpr Result<void, Trap> step() {
        out_ = std::nullopt;
        access_ = std::nullopt;
        if (trap_) {
            return std::unexpected(*trap_);
        }
        const std::optional<detail::Fetched> if_id = if_id_;
        const std::optional<detail::Decoded> id_ex = id_ex_;
        const detail::Pending ex_mem = ex_mem_;

        // WB runs first, so EX below reads the register file with this value already in.
        if (mem_wb_) {
            dp_.write_reg(mem_wb_->reg, mem_wb_->value);
        }
        // The MEM stage drives the output pins and passes the register write on to WB.
        if (ex_mem.pin_out) {
            pins_out_ = *ex_mem.pin_out;
            out_ = ex_mem.pin_out;
        }
        mem_wb_ = ex_mem.wb;

        detail::Exec exec;
        if (id_ex) {
            Result<detail::Exec, Trap> executed = execute(*id_ex, ex_mem);
            if (!executed) {
                // A trap is precise: the instruction that was in MEM still retires, because no
                // later cycle will run its WB.
                if (mem_wb_) {
                    dp_.write_reg(mem_wb_->reg, mem_wb_->value);
                    mem_wb_.reset();
                }
                trap_ = executed.error();
                return std::unexpected(executed.error());
            }
            exec = *executed;
        }

        switch (exec.kind) {
        case detail::ExecKind::Done:
            ex_mem_ = exec.pending;
            id_ex_ = std::nullopt;
            if (if_id) {
                id_ex_ = detail::Decoded{.pc = if_id->pc, .instr = decode_word(if_id->word)};
            }
            if_id_ = detail::Fetched{.pc = pc_, .word = imem_.at(pc_)};
            pc_ = static_cast<std::uint8_t>((pc_ + 1U) % kImemWords);
            break;
        case detail::ExecKind::Stall:
            ex_mem_ = detail::Pending{};
            break;
        case detail::ExecKind::Taken:
            ex_mem_ = detail::Pending{};
            id_ex_ = std::nullopt;
            if_id_ = std::nullopt;
            pc_ = exec.target;
            break;
        }
        ++cycles_;
        return {};
    }

private:
    // Keeps only the bits a register holds, so IN, LDI and the memory accesses cannot write past
    // the word.
    static constexpr std::uint32_t kMask = Datapath<S>::kMask;

    // Decodes a fetched word. Only a machine with data memory runs LD and ST, so any other machine
    // leaves them illegal.
    static constexpr Instr decode_word(std::uint16_t word) {
        return Memory::kHasMemory ? decode_memory(word) : decode(word);
    }

    // Builds a result that writes `value` to `reg` in WB, so every instruction that writes a
    // register takes the same path.
    static constexpr detail::Pending register_write(std::uint8_t reg, std::uint32_t value) {
        return detail::Pending{
            .wb = detail::RegWrite{.reg = reg, .value = value},
            .pin_out = std::nullopt,
        };
    }

    // Builds the outcome of an instruction that leaves EX and passes `pending` on to MEM.
    static constexpr detail::Exec done(detail::Pending pending) {
        return detail::Exec{.kind = detail::ExecKind::Done, .pending = pending, .target = 0};
    }

    // Builds the outcome of an EX that keeps the instruction for another cycle. Nothing reaches
    // MEM in that cycle.
    static constexpr detail::Exec stall() {
        constexpr detail::Pending kNothing{};
        return detail::Exec{
            .kind = detail::ExecKind::Stall,
            .pending = kNothing,
            .target = 0,
        };
    }

    // Runs the instruction in EX and returns its effect on the pipeline. An illegal word returns a
    // trap, which step reports, so the machine stops before the word changes anything.
    constexpr Result<detail::Exec, Trap> execute(const detail::Decoded& decoded,
                                                 const detail::Pending& ex_mem) {
        const Instr& instr = decoded.instr;
        switch (instr.kind) {
        case Kind::Illegal:
            return std::unexpected(Trap{.pc = decoded.pc, .word = instr.word});
        case Kind::Alu:
            return done(alu_pending(instr, ex_mem));
        case Kind::Jmp:
            if (condition(instr.cond, instr.pin)) {
                constexpr detail::Pending kNothing{};
                return detail::Exec{
                    .kind = detail::ExecKind::Taken,
                    .pending = kNothing,
                    .target = to_u8(instr.value),
                };
            }
            return done(detail::Pending{});
        case Kind::Out:
            return done(detail::Pending{
                .wb = std::nullopt,
                .pin_out = to_u8(operand(instr.reg, ex_mem)),
            });
        case Kind::In:
            return done(register_write(instr.reg, static_cast<std::uint32_t>(pins_in_) & kMask));
        case Kind::Wait:
            return pin_high(instr.pin) == (Level::High == instr.level) ? done(detail::Pending{})
                                                                       : stall();
        case Kind::Ldi:
            return done(register_write(instr.reg, static_cast<std::uint32_t>(instr.value) & kMask));
        case Kind::Dly: {
            const std::uint16_t left = delay_left_.value_or(instr.value);
            if (0 == left) {
                delay_left_ = std::nullopt;
                return done(detail::Pending{});
            }
            delay_left_ = static_cast<std::uint16_t>(left - 1U);
            return stall();
        }
        case Kind::Nop:
            return done(detail::Pending{});
        case Kind::Load:
            return load(instr);
        case Kind::Store:
            return store(instr, ex_mem);
        }
        std::unreachable();
    }

    // Runs LD. The access may stall EX, and the register changes only when the access completes.
    // The register takes the low bits of the word at once, so an older write to it that still
    // waits in MEM is dropped. Otherwise that write would land in WB after this load.
    constexpr detail::Exec load(const Instr& instr) {
        const auto addr = static_cast<std::uint8_t>(instr.value);
        const std::optional<std::uint32_t> loaded =
            memory_.access(MemRequest{.write = false, .addr = addr, .wdata = 0});
        if (!loaded) {
            return stall();
        }
        access_ = Access{.write = false, .addr = addr, .value = *loaded};
        if (mem_wb_ && mem_wb_->reg == instr.reg) {
            mem_wb_ = std::nullopt;
        }
        dp_.write_reg(instr.reg, *loaded & kMask);
        return done(detail::Pending{});
    }

    // Runs ST. The stored value is the register as EX reads it, forwarded from MEM. Like LD, the
    // store may stall EX until memory responds.
    constexpr detail::Exec store(const Instr& instr, const detail::Pending& ex_mem) {
        const auto addr = static_cast<std::uint8_t>(instr.value);
        const std::uint32_t value = operand(instr.reg, ex_mem);
        if (!memory_.access(MemRequest{.write = true, .addr = addr, .wdata = value})) {
            return stall();
        }
        access_ = Access{.write = true, .addr = addr, .value = value};
        return done(detail::Pending{});
    }

    // Runs an ALU word. Z is set from every result, C only when the operation sets it, and the
    // destination decides whether Q or B changes.
    constexpr detail::Pending alu_pending(const Instr& instr, const detail::Pending& ex_mem) {
        std::uint32_t r = 0;
        std::uint32_t s = 0;
        switch (instr.src) {
        case Src::Aq:
            r = operand(instr.reg, ex_mem);
            s = dp_.q();
            break;
        case Src::Ab:
            r = operand(instr.reg, ex_mem);
            s = operand(instr.rb, ex_mem);
            break;
        case Src::Zq:
            s = dp_.q();
            break;
        case Src::Zb:
            s = operand(instr.rb, ex_mem);
            break;
        case Src::Za:
            s = operand(instr.reg, ex_mem);
            break;
        }
        const bool carry_in =
            (AluOp::Adc == instr.op || AluOp::Sbc == instr.op) ? c_ : AluOp::Sub == instr.op;
        const AluOut out = dp_.alu(instr.op, Operands{.r = r, .s = s}, carry_in);
        z_ = 0 == out.f;
        if (out.carry) {
            c_ = *out.carry;
        }

        detail::Pending pending;
        switch (instr.dst) {
        case Dst::Q:
            dp_.set_q(out.f);
            break;
        case Dst::Nop:
            break;
        case Dst::Ram:
            pending.wb = detail::RegWrite{.reg = instr.rb, .value = out.f};
            break;
        case Dst::RamShr:
            pending.wb = shift_into_ram(out.f, instr.rb, false);
            break;
        case Dst::RamShl:
            pending.wb = shift_into_ram(out.f, instr.rb, true);
            break;
        }
        return pending;
    }

    // The RamShr and RamShl destinations shift F into B and Q by the same amount. Q changes here in
    // EX, and the returned B write goes through WB like any other register write.
    constexpr detail::RegWrite shift_into_ram(std::uint32_t f, std::uint8_t b, bool left) {
        const std::uint32_t old_q = dp_.q();
        dp_.set_q(shift(old_q, left));
        return detail::RegWrite{.reg = b, .value = shift(f, left)};
    }

    // Shifts `value` one bit in the direction the destination asks for.
    static constexpr std::uint32_t shift(std::uint32_t value, bool left) {
        return left ? Datapath<S>::shift_left(value) : Datapath<S>::shift_right(value);
    }

    // Reads a register operand in EX. The instruction in MEM has its result in `ex_mem`, which is
    // forwarded. Otherwise the register file is read, and it already includes this cycle's WB.
    [[nodiscard]] constexpr std::uint32_t operand(std::uint8_t index,
                                                  const detail::Pending& ex_mem) const {
        if (ex_mem.wb && ex_mem.wb->reg == index) {
            return ex_mem.wb->value;
        }
        return dp_.read_reg(index);
    }

    // Returns whether pin `index` is high in pins_in, which WAIT and JMP sample in EX.
    [[nodiscard]] constexpr bool pin_high(std::uint8_t index) const {
        return 0U != ((static_cast<unsigned>(pins_in_) >> index) & 1U);
    }

    // Evaluates a JMP condition against the current flags and pins.
    [[nodiscard]] constexpr bool condition(Cond cond, std::uint8_t pin) const {
        switch (cond) {
        case Cond::Always:
            return true;
        case Cond::Zero:
            return z_;
        case Cond::NotZero:
            return !z_;
        case Cond::Carry:
            return c_;
        case Cond::NotCarry:
            return !c_;
        case Cond::PinHigh:
            return pin_high(pin);
        case Cond::PinLow:
            return !pin_high(pin);
        }
        std::unreachable();
    }

    // Keeps the low eight bits of `value`. OUT drives eight pins, so a wider register shows only
    // its low byte on them.
    static constexpr std::uint8_t to_u8(std::uint32_t value) {
        return static_cast<std::uint8_t>(value);
    }

    std::array<std::uint16_t, kImemWords> imem_{};
    std::uint8_t pc_ = 0;
    Datapath<S> dp_{};
    bool z_ = false;
    bool c_ = false;
    std::uint8_t pins_in_ = 0;
    std::uint8_t pins_out_ = 0;
    std::optional<detail::Fetched> if_id_;
    std::optional<detail::Decoded> id_ex_;
    detail::Pending ex_mem_;
    std::optional<detail::RegWrite> mem_wb_;
    std::optional<std::uint16_t> delay_left_;
    std::uint64_t cycles_ = 0;
    std::optional<Trap> trap_;
    std::optional<std::uint8_t> out_;
    std::optional<Access> access_;
    [[no_unique_address]] Memory memory_{};
};

}  // namespace pe
