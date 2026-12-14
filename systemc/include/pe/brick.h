// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One Matriochki brick: a 32-bit CPU, one shared 64 x 16 SRAM, one eFPGA with its serial client,
// and one single-client eTPU. One step is one clock. The model has no caches; the physical I/O ring
// is not part of this software model.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <expected>
#include <optional>
#include <ranges>

#include "bridge.h"
#include "cpu_port.h"
#include "datapath.h"
#include "efpga.h"
#include "etpu.h"
#include "machine.h"
#include "result.h"

namespace pe {

inline constexpr std::size_t kCpuClient = 0;
inline constexpr std::size_t kEtpuClient = 1;
inline constexpr std::size_t kEfpgaClient = 2;
inline constexpr Slices kBrickSlices = Slices::Eight;
using BrickCpu = Machine<kBrickSlices, CpuPort>;

// Names the address and data of a CPU word preload, so they cannot be swapped positionally.
struct CpuWord {
    std::uint8_t address = 0;
    std::uint32_t value = 0;
};

class Brick {
public:
    explicit Brick(const Program& program, EtpuJob job = EtpuJob{}) : cpu_(program), job_(job) {}

    [[nodiscard]] const BrickCpu& cpu() const { return cpu_; }
    void set_pins_in(std::uint8_t pins) { cpu_.set_pins_in(pins); }
    [[nodiscard]] std::uint8_t pins_out() const { return cpu_.pins_out(); }
    [[nodiscard]] std::uint8_t pc() const { return cpu_.pc(); }
    [[nodiscard]] std::uint64_t cycles() const { return cycles_; }
    [[nodiscard]] std::optional<std::uint8_t> last_out() const { return cpu_.last_out(); }
    [[nodiscard]] std::optional<Access> last_access() const { return cpu_.last_access(); }

    void set_ext_in(std::uint8_t value) { ext_in_ = value; }
    [[nodiscard]] std::uint8_t ext_out() const {
        return fabric_.outputs(ext_in_, internal_in()).ext;
    }
    [[nodiscard]] bool etpu_busy() const { return etpu_.busy(); }
    [[nodiscard]] bool etpu_done() const { return etpu_.done(); }

    // Reads or preloads SRAM directly. An address outside SRAM is a bug and panics.
    [[nodiscard]] std::uint16_t sram(std::uint8_t address) const { return sram_.word(address); }
    void set_sram(std::uint8_t address, std::uint16_t value) { sram_.set_word(address, value); }

    // CPU addresses 0..31 each map to one 32-bit word; invalid reads are zero and writes are
    // ignored.
    [[nodiscard]] std::uint32_t word(std::uint8_t address) const {
        if (address >= kSramWords / 2) {
            return 0;
        }
        const auto low_address = static_cast<std::uint8_t>(address << 1U);
        const auto low = static_cast<std::uint32_t>(sram_.word(low_address));
        const auto high =
            static_cast<std::uint32_t>(sram_.word(static_cast<std::uint8_t>(low_address + 1U)));
        return (high << kHalfBits) | low;
    }

    // Preloads one CPU word, low half first. An address outside the CPU map is ignored.
    void set_word(CpuWord word) {
        if (word.address < kSramWords / 2) {
            const auto low_address = static_cast<std::uint8_t>(word.address << 1U);
            sram_.set_word(low_address, static_cast<std::uint16_t>(word.value));
            sram_.set_word(static_cast<std::uint8_t>(low_address + 1U),
                           static_cast<std::uint16_t>(word.value >> kHalfBits));
        }
    }

    // Clocks the entire scan chain and update even if the CPU traps; returns its first trap.
    [[nodiscard]] Result<void, Trap> load_config(const FabricConfig& config) {
        std::optional<Trap> first_trap;
        const auto clock_pins = [this, &first_trap](const ConfigPins& pins) {
            config_pins_ = pins;
            const Result<void, Trap> stepped = step();
            if (!first_trap && !stepped) {
                first_trap = stepped.error();
            }
        };
        const ConfigBits& bits = config.bits();
        for (const std::uint8_t bit : std::views::reverse(bits)) {
            clock_pins(ConfigPins{.shift = true, .bit = 0 != bit, .update = false});
        }
        clock_pins(ConfigPins{.shift = false, .bit = false, .update = true});
        config_pins_ = ConfigPins{};
        if (first_trap) {
            return std::unexpected(*first_trap);
        }
        return {};
    }

    // Advances every component once. A CPU trap is returned without stopping the peripherals.
    [[nodiscard]] Result<void, Trap> step() {
        std::array<std::optional<std::uint16_t>, kClients> responses{};
        for (std::size_t client = 0; client < kClients; ++client) {
            responses.at(client) = sram_.response(client);
        }
        cpu_.memory_mut().begin_cycle(responses.at(kCpuClient));
        const Result<void, Trap> stepped = cpu_.step();

        const InternalIn int_in = internal_in();
        const FabricOutputs outputs = fabric_.outputs(ext_in_, int_in);
        ClientRequests requests{};
        requests.at(kCpuClient) = cpu_.memory().request();
        requests.at(kEtpuClient) = etpu_.request();
        requests.at(kEfpgaClient) = client_.request();
        const std::optional<Grant> grant = sram_.arbitrate(requests);
        const auto won = [&grant](std::size_t client) { return grant && grant->client == client; };

        cpu_.memory_mut().grant(cpu_.memory().request().has_value() && won(kCpuClient));
        etpu_.clock(bit_of(outputs.ext, 0), job_, won(kEtpuClient), responses.at(kEtpuClient));
        client_.clock(outputs.internal, won(kEfpgaClient), responses.at(kEfpgaClient));
        fabric_.clock(ext_in_, int_in, config_pins_);
        sram_.clock(grant);
        ++cycles_;
        return stepped;
    }

private:
    [[nodiscard]] InternalIn internal_in() const { return {client_.busy(), client_.rsp_bit()}; }

    BrickCpu cpu_;
    Bridge sram_{};
    Fabric fabric_{};
    SerialClient client_{};
    EtpuSingle etpu_{};
    EtpuJob job_{};
    std::uint8_t ext_in_ = 0;
    ConfigPins config_pins_{};
    std::uint64_t cycles_ = 0;
};

}  // namespace pe
