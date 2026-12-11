// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One eTPU of a brick, the counterpart of src/brick/dual.rs and crates/etpu: a 2 x 2 INT8 matrix
// unit with two operand ports, as rtl/etpu_dual.sv and rtl/etpu_port.sv build them. A job runs on
// one port. The port reads its operands from the bridge SRAM, streams them through the matrix unit
// and writes the four result halves back. This header has no SystemC dependency.
#pragma once

#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <utility>

#include "bridge.h"

namespace pe {

// Holds the rows and columns of the matrix unit.
inline constexpr std::size_t kMatrixDim = 2;
// Holds the operand ports of an eTPU: port a is index 0 and port b is index 1.
inline constexpr std::size_t kPorts = 2;
// Holds the LOAD words of a job, one for each weight row.
inline constexpr std::size_t kLoadWords = 2;
// Holds the 16-bit words that one matrix output is written as: two per accumulator row.
inline constexpr std::size_t kResultHalves = 4;
// Holds the bits of one INT8 operand, which is a byte of a 16-bit operation word.
inline constexpr unsigned kByteBits = 8;
// Holds the job's default addresses: the operands at words 0 and 1, the stream at words 2 and 3,
// and the four result halves at words 4 to 7.
inline constexpr std::uint8_t kDefaultStreamAddr = 2;
inline constexpr std::uint8_t kDefaultStreamCount = 2;
inline constexpr std::uint8_t kDefaultResultAddr = 4;

// Holds the addresses and count of a job, which the brick's ETPU_* parameters set. The addresses
// are SRAM word addresses on the bridge that runs the job, and they wrap modulo the SRAM size.
struct EtpuJob {
    // Holds the address of the first LOAD word. The second LOAD word is the next address.
    std::uint8_t base = 0;
    // Holds the address of the first STREAM word.
    std::uint8_t stream_addr = kDefaultStreamAddr;
    // Holds the number of STREAM words.
    std::uint8_t stream_count = kDefaultStreamCount;
    // Holds the address of the first of the four result halves.
    std::uint8_t result_addr = kDefaultResultAddr;
    friend constexpr bool operator==(const EtpuJob&, const EtpuJob&) = default;
};

// Names the operation that the matrix unit takes on its port. The codes match rtl/etpu.sv.
enum class OpKind : std::uint8_t {
    // Does nothing, and the output holds.
    Nop,
    // Loads the next weight row, from two INT8 weights with the first in the low byte.
    Load,
    // Streams one activation pair, which adds one step of both dot products to the accumulators.
    Stream,
    // Returns the ReLU of the next accumulator row. After the second row, the accumulators clear.
    Read,
};

// Holds one operation on the port, with its 16-bit data word. An operation that takes no data
// holds zero.
struct Op {
    OpKind kind = OpKind::Nop;
    std::uint16_t data = 0;
    friend constexpr bool operator==(const Op&, const Op&) = default;
};

// Holds what the output registers show after a clock.
struct MatrixOutput {
    bool valid = false;
    std::uint32_t data = 0;
};

namespace detail {

// Returns the INT8 operand in byte `index` of a 16-bit word, where byte 0 is the low byte.
constexpr std::int8_t byte_at(std::uint16_t word, unsigned index) {
    return static_cast<std::int8_t>(static_cast<std::uint8_t>(word >> (kByteBits * index)));
}

// Returns the ReLU of an accumulator, which is held as an unsigned word of two's complement.
constexpr std::uint32_t relu(std::uint32_t acc) {
    return std::bit_cast<std::int32_t>(acc) < 0 ? 0U : acc;
}

}  // namespace detail

// Models the matrix unit: the weights, the accumulators, the products of a stream whose MAC
// completes on the next clock, and the output registers. An operation on the port takes effect on
// the next clock, because the RTL registers the port on entry. The MAC is two-stage, as in
// rtl/etpu.sv: a STREAM registers its products on the step it applies and adds them into the
// accumulators on the next step, and a READ that lands on that completing step returns the
// completing value. The accumulators wrap modulo 2^32.
class MatrixUnit {
public:
    // Advances the unit by one clock with `op` on the port, and returns the output registers after
    // the edge. The output reflects the operation that was presented on the clock before.
    constexpr MatrixOutput step(Op op) {
        const Op applied = pending_;
        pending_ = op;
        out_.valid = false;
        const bool mac_busy = s1_valid_;
        // Stage 2 value: the sums the completing step stores into the accumulators. Computed before
        // any write so a READ on this step sees the value that the step itself stores.
        std::array<std::uint32_t, kMatrixDim> mac_value{};
        for (std::size_t row = 0; row < kMatrixDim; ++row) {
            mac_value.at(row) = acc_.at(row) + s1_.at(row).at(0) + s1_.at(row).at(1);
        }
        if (mac_busy) {
            acc_ = mac_value;
        }
        switch (applied.kind) {
        case OpKind::Nop:
            break;
        case OpKind::Load:
            weights_.at(load_row_) = {
                detail::byte_at(applied.data, 0),
                detail::byte_at(applied.data, 1),
            };
            load_row_ = (load_row_ + 1) % kMatrixDim;
            break;
        case OpKind::Stream:
            // Stage 1: register the products; the MAC completes on the next clock.
            stream(detail::byte_at(applied.data, 0), detail::byte_at(applied.data, 1));
            break;
        case OpKind::Read:
            out_ = MatrixOutput{
                .valid = true,
                .data = detail::relu(mac_busy ? mac_value.at(read_row_) : acc_.at(read_row_))};
            read_row_ = (read_row_ + 1) % kMatrixDim;
            if (0 == read_row_) {
                acc_ = {};
            }
            break;
        }
        // The MAC is busy only on the clock after the STREAM that registered its products, exactly
        // as the RTL clears its stage-1 valid every clock without a STREAM.
        s1_valid_ = OpKind::Stream == applied.kind;
        return out_;
    }

private:
    // Registers one step of products for both rows, with the activations `a0` and `a1`. The
    // products are signed and held as unsigned words, so the completing add wraps modulo 2^32.
    constexpr void stream(std::int8_t a0, std::int8_t a1) {
        for (std::size_t row = 0; row < kMatrixDim; ++row) {
            const auto& weights = weights_.at(row);
            s1_.at(row).at(0) = static_cast<std::uint32_t>(weights.at(0) * a0);
            s1_.at(row).at(1) = static_cast<std::uint32_t>(weights.at(1) * a1);
        }
    }

    std::array<std::array<std::int8_t, kMatrixDim>, kMatrixDim> weights_{};
    std::array<std::uint32_t, kMatrixDim> acc_{};
    std::array<std::array<std::uint32_t, kMatrixDim>, kMatrixDim> s1_{};
    bool s1_valid_ = false;
    std::size_t load_row_ = 0;
    std::size_t read_row_ = 0;
    Op pending_{};
    MatrixOutput out_{};
};

// Holds the step of one port's job. A step that touches the SRAM waits for its response, and a step
// that reads the matrix unit waits for the output of its READ.
enum class PortState : std::uint8_t {
    Idle,
    ReqBase0,
    WaitBase0,
    ReqBase1,
    WaitBase1,
    Load0,
    Load1,
    ReqStream,
    WaitStream,
    Stream,
    Read0,
    WaitRead0,
    Read1,
    WaitRead1,
    ReqWrite,
    WaitWrite,
};

// Holds one operand port: the sequencer of a job on one bridge. It reads two LOAD words, streams
// the stream words, reads both accumulator rows and writes their four halves back.
class EtpuPort {
public:
    // Returns whether a job runs on this port.
    [[nodiscard]] constexpr bool busy() const { return PortState::Idle != state_; }

    // Returns the SRAM request that this port presents in this clock, if any.
    [[nodiscard]] constexpr std::optional<Request> request() const {
        switch (state_) {
        case PortState::ReqBase0:
            return read_request(base_);
        case PortState::ReqBase1:
            return read_request(base_ + 1);
        case PortState::ReqStream:
            return read_request(stream_addr_);
        case PortState::ReqWrite:
            return Request{
                .write = true,
                .addr = wrap_sram(result_addr_ + write_index_),
                .wdata = result_.at(write_index_),
            };
        default:
            return std::nullopt;
        }
    }

    // Returns the operation that this port drives on the matrix unit in this clock.
    [[nodiscard]] constexpr Op op() const {
        switch (state_) {
        case PortState::Load0:
            return Op{.kind = OpKind::Load, .data = load_.at(0)};
        case PortState::Load1:
            return Op{.kind = OpKind::Load, .data = load_.at(1)};
        case PortState::Stream:
            return Op{.kind = OpKind::Stream, .data = stream_word_};
        case PortState::Read0:
        case PortState::Read1:
            return Op{.kind = OpKind::Read, .data = 0};
        default:
            return Op{};
        }
    }

    // Advances the port by one clock. `start` accepts a job, with its addresses in `job`. `granted`
    // and `response` are the arbiter's grant and response for this port, and `out` is the matrix
    // unit's output in this clock. Returns true in the clock that finishes the job.
    constexpr bool clock(bool start, const EtpuJob& job, bool granted,
                         std::optional<std::uint16_t> response, const MatrixOutput& out) {
        if (PortState::Idle == state_) {
            if (start) {
                begin(job);
            }
            return false;
        }
        if (state_ <= PortState::Stream) {
            advance_operands(granted, response);
            return false;
        }
        return advance_results(granted, response, out);
    }

private:
    // Takes the job's addresses and starts the job with its first LOAD word.
    constexpr void begin(const EtpuJob& job) {
        base_ = wrap_sram(job.base);
        stream_addr_ = wrap_sram(job.stream_addr);
        remaining_ = wrap_sram(job.stream_count);
        result_addr_ = wrap_sram(job.result_addr);
        state_ = PortState::ReqBase0;
    }

    // Advances the steps that read the operands and stream them, from ReqBase0 to Stream.
    constexpr void advance_operands(bool granted, std::optional<std::uint16_t> response) {
        switch (state_) {
        case PortState::ReqBase0:
            if (granted) {
                state_ = PortState::WaitBase0;
            }
            break;
        case PortState::WaitBase0:
            if (response) {
                load_.at(0) = *response;
                state_ = PortState::ReqBase1;
            }
            break;
        case PortState::ReqBase1:
            if (granted) {
                state_ = PortState::WaitBase1;
            }
            break;
        case PortState::WaitBase1:
            if (response) {
                load_.at(1) = *response;
                state_ = PortState::Load0;
            }
            break;
        case PortState::Load0:
            state_ = PortState::Load1;
            break;
        case PortState::Load1:
            state_ = 0 == remaining_ ? PortState::Read0 : PortState::ReqStream;
            break;
        case PortState::ReqStream:
            if (granted) {
                state_ = PortState::WaitStream;
            }
            break;
        case PortState::WaitStream:
            if (response) {
                stream_word_ = *response;
                state_ = PortState::Stream;
            }
            break;
        case PortState::Stream: {
            const bool last = 1 == remaining_;
            --remaining_;
            stream_addr_ = wrap_sram(stream_addr_ + 1);
            state_ = last ? PortState::Read0 : PortState::ReqStream;
            break;
        }
        default:
            std::unreachable();
        }
    }

    // Advances the steps that read the matrix unit and write the results, from Read0 to WaitWrite.
    // Returns true in the clock that writes the last result half.
    constexpr bool advance_results(bool granted, std::optional<std::uint16_t> response,
                                   const MatrixOutput& out) {
        switch (state_) {
        case PortState::Read0:
            state_ = PortState::WaitRead0;
            return false;
        case PortState::WaitRead0:
            if (out.valid) {
                store_halves(0, out.data);
                state_ = PortState::Read1;
            }
            return false;
        case PortState::Read1:
            state_ = PortState::WaitRead1;
            return false;
        case PortState::WaitRead1:
            if (out.valid) {
                store_halves(2, out.data);
                write_index_ = 0;
                state_ = PortState::ReqWrite;
            }
            return false;
        case PortState::ReqWrite:
            if (granted) {
                state_ = PortState::WaitWrite;
            }
            return false;
        case PortState::WaitWrite:
            if (!response) {
                return false;
            }
            if (kResultHalves - 1 == write_index_) {
                state_ = PortState::Idle;
                return true;
            }
            ++write_index_;
            state_ = PortState::ReqWrite;
            return false;
        default:
            std::unreachable();
        }
    }

    // Stores the two halves of an output word at `index` and `index + 1`, low half first.
    constexpr void store_halves(std::size_t index, std::uint32_t data) {
        result_.at(index) = static_cast<std::uint16_t>(data);
        result_.at(index + 1) = static_cast<std::uint16_t>(data >> kHalfBits);
    }

    // Returns a read of the SRAM word that `addr` names, which wraps modulo the SRAM size.
    [[nodiscard]] static constexpr Request read_request(std::size_t addr) {
        return Request{.write = false, .addr = wrap_sram(addr), .wdata = 0};
    }

    PortState state_ = PortState::Idle;
    std::size_t base_ = 0;
    std::size_t stream_addr_ = 0;
    std::size_t remaining_ = 0;
    std::size_t result_addr_ = 0;
    std::array<std::uint16_t, kLoadWords> load_{};
    std::uint16_t stream_word_ = 0;
    std::array<std::uint16_t, kResultHalves> result_{};
    std::size_t write_index_ = 0;
};

// Holds the two control inputs of an eTPU, which the fabric of its bridge drives.
struct EtpuControl {
    // Is true in the clock that starts a job. A start takes effect only on a rising edge.
    bool start = false;
    // Picks port b when true, and port a when false.
    bool sel = false;
};

// Holds one eTPU: a matrix unit and two operand ports. Port a is index 0 and port b is index 1.
class EtpuDual {
public:
    // Returns whether a job runs on either port.
    [[nodiscard]] constexpr bool busy() const { return ports_.at(0).busy() || ports_.at(1).busy(); }

    // Returns whether the done pulse is high in this clock.
    [[nodiscard]] constexpr bool done() const { return done_; }

    // Returns the SRAM request of port `port` in this clock, if any.
    [[nodiscard]] constexpr std::optional<Request> port_request(std::size_t port) const {
        return ports_.at(port).request();
    }

    // Advances the eTPU by one clock. A rising start while both ports are idle starts a job on the
    // port that `sel` picks. A start that comes while either port is busy is ignored. `granted`
    // and `responses` are given per port.
    constexpr void clock(const EtpuControl& control, const EtpuJob& job,
                         const std::array<bool, kPorts>& granted,
                         const std::array<std::optional<std::uint16_t>, kPorts>& responses) {
        const bool accept = control.start && !start_q_ && !busy();
        const Op op = combine({ports_.at(0).op(), ports_.at(1).op()});
        const MatrixOutput out = out_;
        const auto picked = static_cast<std::size_t>(control.sel);
        bool any_done = false;
        for (std::size_t index = 0; index < kPorts; ++index) {
            const bool finished = ports_.at(index).clock(
                accept && index == picked, job, granted.at(index), responses.at(index), out);
            any_done = any_done || finished;
        }
        out_ = matrix_.step(op);
        done_ = any_done;
        start_q_ = control.start;
    }

private:
    // Returns the operation that the matrix unit sees. The RTL ORs the two ports' codes, and only
    // one port is busy at a time, so the operation of the busy port is the one that counts.
    static constexpr Op combine(const std::array<Op, kPorts>& ops) {
        return OpKind::Nop == ops.at(0).kind ? ops.at(1) : ops.at(0);
    }

    MatrixUnit matrix_;
    MatrixOutput out_{};
    bool start_q_ = false;
    std::array<EtpuPort, kPorts> ports_{};
    bool done_ = false;
};

}  // namespace pe
