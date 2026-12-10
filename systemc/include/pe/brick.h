// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// One Matriochki brick, the counterpart of src/brick.rs: the 32-bit CPU, four bridges with their
// SRAM, four eTPUs and four eFPGAs, wired as rtl/br_brick.sv wires them. One step is one clock. The
// model has no caches, so its LD and ST take the cycles that docs/brick_model.md section 9 lists.
// This header has no SystemC dependency.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <ranges>
#include <utility>

#include "bridge.h"
#include "cpu_port.h"
#include "datapath.h"
#include "efpga.h"
#include "etpu.h"
#include "machine.h"
#include "result.h"

namespace pe {

// Holds the eTPUs of a brick.
inline constexpr std::size_t kEtpus = 4;
// Holds the arbiter client of the CPU on every bridge.
inline constexpr std::size_t kCpuClient = 0;
// Holds the arbiter client of the eFPGA serial client on every bridge.
inline constexpr std::size_t kEfpgaClient = 3;
// Holds the slice count of the brick's CPU, which is the 32-bit CPU.
inline constexpr Slices kBrickSlices = Slices::Eight;

// Holds the CPU of a brick. Its data memory is the bridge SRAM, through CpuPort.
using BrickCpu = Machine<kBrickSlices, CpuPort>;

// Holds the bridge and arbiter client that one eTPU port uses.
struct PortSite {
    std::size_t bridge = 0;
    std::size_t client = 0;
};

// Holds one external output bit of a bridge's fabric, which drives an eTPU control.
struct OutSite {
    std::size_t bridge = 0;
    std::size_t bit = 0;
};

// Holds the two ports of each eTPU, port a first. The wiring is in rtl/br_etpu_grid.sv.
inline constexpr auto kEtpuSites = std::to_array<std::array<PortSite, kPorts>>({
    {{{.bridge = 0, .client = 1}, {.bridge = 1, .client = 1}}},
    {{{.bridge = 0, .client = 2}, {.bridge = 2, .client = 1}}},
    {{{.bridge = 3, .client = 1}, {.bridge = 1, .client = 2}}},
    {{{.bridge = 3, .client = 2}, {.bridge = 2, .client = 2}}},
});

// Holds the external output that starts each eTPU. rtl/br_brick.sv picks these bits.
inline constexpr auto kEtpuStart = std::to_array<OutSite>({
    {.bridge = 0, .bit = 0},
    {.bridge = 0, .bit = 2},
    {.bridge = 3, .bit = 0},
    {.bridge = 3, .bit = 2},
});

// Holds the external output that selects port b of each eTPU. rtl/br_brick.sv picks these bits.
inline constexpr auto kEtpuSel = std::to_array<OutSite>({
    {.bridge = 0, .bit = 1},
    {.bridge = 0, .bit = 3},
    {.bridge = 3, .bit = 1},
    {.bridge = 3, .bit = 3},
});

// Holds one brick: the CPU, whose data memory is the four bridge SRAMs, and the eTPUs and eFPGAs
// on those bridges.
class Brick {
public:
    // Returns a brick at reset that runs `program`. Its eTPUs all run `job`, as the ETPU_*
    // parameters of rtl/br_brick.sv give every eTPU the same addresses.
    explicit Brick(const Program& program, EtpuJob job = EtpuJob{}) : cpu_(program), job_(job) {}

    // Returns the CPU, so a test can read its registers, pins and last access.
    [[nodiscard]] const BrickCpu& cpu() const { return cpu_; }
    // Sets the input pins of the CPU, which IN, WAIT and JMP sample in EX.
    void set_pins_in(std::uint8_t pins) { cpu_.set_pins_in(pins); }
    // Returns the output pins of the CPU.
    [[nodiscard]] std::uint8_t pins_out() const { return cpu_.pins_out(); }
    // Returns the CPU's next fetch address.
    [[nodiscard]] std::uint8_t pc() const { return cpu_.pc(); }
    // Returns the number of brick clocks run so far. A clock that traps the CPU is counted too.
    [[nodiscard]] std::uint64_t cycles() const { return cycles_; }
    // Returns the pin value that the last step drove in MEM, or nothing if no OUT reached MEM.
    [[nodiscard]] std::optional<std::uint8_t> last_out() const { return cpu_.last_out(); }
    // Returns the data access that the last step completed in EX, or nothing if it made none.
    [[nodiscard]] std::optional<Access> last_access() const { return cpu_.last_access(); }

    // Sets the external inputs of bridge `bridge`, with bit j on ext_in[j].
    void set_ext_in(std::size_t bridge, std::uint8_t value) { ext_in_.at(bridge) = value; }
    // Returns the external outputs of bridge `bridge` in this clock. They follow the state of the
    // fabric and its external inputs, so they can change between clocks.
    [[nodiscard]] std::uint8_t ext_out(std::size_t bridge) const {
        return fabrics_.at(bridge).outputs(ext_in_.at(bridge), internal_in(bridge)).ext;
    }
    // Returns whether eTPU `k` runs a job.
    [[nodiscard]] bool etpu_busy(std::size_t k) const { return etpus_.at(k).busy(); }
    // Returns whether eTPU `k` has its done pulse in this clock.
    [[nodiscard]] bool etpu_done(std::size_t k) const { return etpus_.at(k).done(); }

    // Returns word `sram_word` of the SRAM of bridge `bridge`, without an access.
    [[nodiscard]] std::uint16_t sram(std::size_t bridge, std::uint8_t sram_word) const {
        return bridges_.at(bridge).word(sram_word);
    }
    // Sets word `sram_word` of the SRAM of bridge `bridge`, without an access.
    void set_sram(std::size_t bridge, std::uint8_t sram_word, std::uint16_t value) {
        bridges_.at(bridge).set_word(sram_word, value);
    }

    // Returns the 32-bit word at CPU address `addr`, as the CPU reads it. Throws std::out_of_range
    // if `addr` is 128 or more, because no bridge holds it.
    [[nodiscard]] std::uint32_t word(std::uint8_t addr) const {
        const Location at = locate(addr);
        const Bridge& bridge = bridges_.at(at.bridge);
        const auto low = static_cast<std::uint32_t>(bridge.word(at.word));
        const auto high =
            static_cast<std::uint32_t>(bridge.word(static_cast<std::uint8_t>(at.word + 1)));
        return (high << kHalfBits) | low;
    }

    // Shifts `config` into the fabric of bridge `bridge` and then updates the fabric, which takes
    // kCfgBits + 1 clocks. The whole brick runs during those clocks, so a loaded program keeps
    // running. Returns the first trap, and the configuration loads either way.
    [[nodiscard]] Result<void, Trap> load_config(std::size_t bridge, const FabricConfig& config) {
        std::optional<Trap> first_trap;
        const auto clock_pins = [this, bridge, &first_trap](const ConfigPins& pins) {
            config_pins_.at(bridge) = pins;
            const Result<void, Trap> stepped = step();
            if (!first_trap && !stepped) {
                first_trap = stepped.error();
            }
        };
        const ConfigBits& bits = config.bits();
        for (const bool bit : std::views::reverse(bits)) {
            clock_pins(ConfigPins{.shift = true, .bit = bit, .update = false});
        }
        clock_pins(ConfigPins{.shift = false, .bit = false, .update = true});
        config_pins_.at(bridge) = ConfigPins{};
        if (first_trap) {
            return std::unexpected(*first_trap);
        }
        return {};
    }

    // Advances the brick by one clock. Every block reads its inputs before any block clocks, so
    // each one sees the state from the start of the clock, as the RTL's registers do. The CPU runs
    // first, because its request in this clock is what the arbiters grant. Returns the CPU's
    // result, and the other blocks keep running in the clock of a trap.
    [[nodiscard]] Result<void, Trap> step() {
        const Responses responses = bridge_responses();
        std::array<std::optional<std::uint16_t>, kBridges> cpu_responses{};
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            cpu_responses.at(bridge) = responses.at(bridge).at(kCpuClient);
        }
        cpu_.memory_mut().begin_cycle(cpu_responses);
        const Result<void, Trap> stepped = cpu_.step();
        const std::optional<BridgeRequest> cpu_request = cpu_.memory().request();

        FabricsOut outputs{};
        std::array<InternalIn, kBridges> int_in{};
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            int_in.at(bridge) = internal_in(bridge);
            outputs.at(bridge) = fabrics_.at(bridge).outputs(ext_in_.at(bridge), int_in.at(bridge));
        }

        const Grants grants = arbitrate(cpu_request);
        cpu_.memory_mut().grant(cpu_request.has_value() &&
                                winner(grants, cpu_request->bridge) == kCpuClient);
        clock_etpus(outputs, grants, responses);
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            clients_.at(bridge).clock(outputs.at(bridge).internal,
                                      winner(grants, bridge) == kEfpgaClient,
                                      responses.at(bridge).at(kEfpgaClient));
        }
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            fabrics_.at(bridge).clock(ext_in_.at(bridge), int_in.at(bridge),
                                      config_pins_.at(bridge));
        }
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            bridges_.at(bridge).clock(grants.at(bridge));
        }
        ++cycles_;
        return stepped;
    }

private:
    // Holds the response of each client of each bridge, as the bridges give them in one clock.
    using Responses = std::array<std::array<std::optional<std::uint16_t>, kClients>, kBridges>;
    // Holds the arbiter's grant of each bridge in one clock.
    using Grants = std::array<std::optional<Grant>, kBridges>;
    // Holds the outputs of each bridge's fabric in one clock.
    using FabricsOut = std::array<FabricOutputs, kBridges>;

    // Returns the internal inputs of the fabric of bridge `bridge`: busy, then rsp_bit.
    [[nodiscard]] InternalIn internal_in(std::size_t bridge) const {
        return InternalIn{clients_.at(bridge).busy(), clients_.at(bridge).rsp_bit()};
    }

    // Returns the response of each client of each bridge in this clock.
    [[nodiscard]] Responses bridge_responses() const {
        Responses responses{};
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            for (std::size_t client = 0; client < kClients; ++client) {
                responses.at(bridge).at(client) = bridges_.at(bridge).response(client);
            }
        }
        return responses;
    }

    // Collects the requests of every client and returns the grant that each bridge's arbiter makes.
    [[nodiscard]] Grants arbitrate(const std::optional<BridgeRequest>& cpu_request) const {
        std::array<ClientRequests, kBridges> requests{};
        if (cpu_request) {
            requests.at(cpu_request->bridge).at(kCpuClient) = cpu_request->request;
        }
        for (std::size_t k = 0; k < kEtpus; ++k) {
            for (std::size_t port = 0; port < kPorts; ++port) {
                const PortSite site = kEtpuSites.at(k).at(port);
                requests.at(site.bridge).at(site.client) = etpus_.at(k).port_request(port);
            }
        }
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            requests.at(bridge).at(kEfpgaClient) = clients_.at(bridge).request();
        }
        Grants grants{};
        for (std::size_t bridge = 0; bridge < kBridges; ++bridge) {
            grants.at(bridge) = bridges_.at(bridge).arbitrate(requests.at(bridge));
        }
        return grants;
    }

    // Clocks each eTPU with its start and select, and with the grants and responses of its ports.
    void clock_etpus(const FabricsOut& outputs, const Grants& grants, const Responses& responses) {
        for (std::size_t k = 0; k < kEtpus; ++k) {
            const EtpuControl control{
                .start = output_bit(outputs, kEtpuStart.at(k)),
                .sel = output_bit(outputs, kEtpuSel.at(k)),
            };
            std::array<bool, kPorts> port_granted{};
            std::array<std::optional<std::uint16_t>, kPorts> port_responses{};
            for (std::size_t port = 0; port < kPorts; ++port) {
                const PortSite site = kEtpuSites.at(k).at(port);
                port_granted.at(port) = winner(grants, site.bridge) == site.client;
                port_responses.at(port) = responses.at(site.bridge).at(site.client);
            }
            etpus_.at(k).clock(control, job_, port_granted, port_responses);
        }
    }

    // Returns the client that won the arbitration of bridge `bridge` in this clock, if any.
    [[nodiscard]] static std::optional<std::size_t> winner(const Grants& grants,
                                                           std::size_t bridge) {
        return grants.at(bridge).transform([](const Grant& grant) { return grant.client; });
    }

    // Returns the external output bit that `site` names.
    [[nodiscard]] static bool output_bit(const FabricsOut& outputs, OutSite site) {
        return bit_of(outputs.at(site.bridge).ext, site.bit);
    }

    BrickCpu cpu_;
    std::array<Bridge, kBridges> bridges_{};
    std::array<Fabric, kBridges> fabrics_{};
    std::array<SerialClient, kBridges> clients_{};
    std::array<EtpuDual, kEtpus> etpus_{};
    EtpuJob job_{};
    std::array<std::uint8_t, kBridges> ext_in_{};
    std::array<ConfigPins, kBridges> config_pins_{};
    std::uint64_t cycles_ = 0;
};

}  // namespace pe
