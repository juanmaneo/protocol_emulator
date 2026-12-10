// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models one Matriochki brick, wired as `rtl/br_brick.sv` wires it: a 32-bit CPU, four bridges,
//! four eTPUs and four eFPGAs. One `Brick::step` is one clock. The model has no caches, so its
//! values and events match the RTL, but its LD/ST cycle counts do not. `docs/brick_model.md` lists
//! the differences.

mod bridge;
mod dual;
mod efpga;
mod port;

use std::array;

use crate::cpu::{Cpu, ProgramTooLong, Trap};
use bridge::{Bridge, CLIENTS, Request};
use dual::EtpuDual;
use efpga::{ConfigPins, Fabric, Outputs, SerialClient};

pub use dual::EtpuJob;
pub use efpga::{CFG_BITS, FabricConfig};
pub use port::CpuPort;

/// Holds the bridges of a brick, which are North, East, West and South in that order.
const BRIDGES: usize = 4;
/// Holds the eTPUs of a brick.
const ETPUS: usize = 4;
/// Holds the arbiter client of the CPU on every bridge.
const CPU_CLIENT: usize = 0;
/// Holds the arbiter client of the eFPGA on every bridge.
const EFPGA_CLIENT: usize = 3;

/// Holds the bridge and arbiter client of the two ports of each eTPU, port a first. The wiring is
/// in `rtl/br_etpu_grid.sv`.
const ETPU_PORTS: [[(usize, usize); 2]; ETPUS] = [
    [(0, 1), (1, 1)],
    [(0, 2), (2, 1)],
    [(3, 1), (1, 2)],
    [(3, 2), (2, 2)],
];

/// Holds the `ext_out` bit that starts each eTPU, as (bridge, bit). `rtl/br_brick.sv` picks these
/// bits, and the docs leave the choice open.
const ETPU_START: [(usize, usize); ETPUS] = [(0, 0), (0, 2), (3, 0), (3, 2)];
/// Holds the `ext_out` bit that selects port a or b for each eTPU, as (bridge, bit).
const ETPU_SEL: [(usize, usize); ETPUS] = [(0, 1), (0, 3), (3, 1), (3, 3)];

/// Returns the bridge that holds CPU word `addr` and the SRAM word of its low half. The high half
/// is the next SRAM word.
const fn locate(addr: u8) -> (usize, u8) {
    ((addr >> 5) as usize, (addr & 31) << 1)
}

/// Returns the bit `bit` of the external outputs of bridge `bridge`, which drives an eTPU control.
const fn output_bit(outputs: &[Outputs; BRIDGES], (bridge, bit): (usize, usize)) -> bool {
    (outputs[bridge].ext >> bit) & 1 == 1
}

/// Holds one brick: the CPU, whose data memory is the four bridge SRAMs, and the eTPUs and eFPGAs
/// on those bridges.
pub struct Brick {
    cpu: Cpu<8, CpuPort>,
    bridges: [Bridge; BRIDGES],
    fabrics: [Fabric; BRIDGES],
    clients: [SerialClient; BRIDGES],
    etpus: [EtpuDual; ETPUS],
    job: EtpuJob,
    ext_in: [u8; BRIDGES],
    config_pins: [ConfigPins; BRIDGES],
    cycles: u64,
}

impl Default for Brick {
    /// Returns the brick at reset, as `new` does.
    fn default() -> Self {
        Self::new()
    }
}

impl Brick {
    /// Returns a brick at reset whose eTPUs run the default job.
    pub fn new() -> Self {
        Self::with_job(EtpuJob::default())
    }

    /// Returns a brick at reset whose eTPUs all run `job`, as the `ETPU_*` parameters of `br_brick`
    /// give every eTPU the same addresses.
    pub fn with_job(job: EtpuJob) -> Self {
        Self {
            cpu: Cpu::with_memory(CpuPort::default()),
            bridges: array::from_fn(|_| Bridge::default()),
            fabrics: array::from_fn(|_| Fabric::default()),
            clients: [SerialClient::default(); BRIDGES],
            etpus: array::from_fn(|_| EtpuDual::default()),
            job,
            ext_in: [0; BRIDGES],
            config_pins: [ConfigPins::default(); BRIDGES],
            cycles: 0,
        }
    }

    /// Loads `words` into the CPU's instruction memory at address 0, as `Cpu::load` does.
    pub const fn load(&mut self, words: &[u16]) -> Result<(), ProgramTooLong> {
        self.cpu.load(words)
    }

    /// Returns the CPU, so a test can read its registers, pins and last access.
    pub const fn cpu(&self) -> &Cpu<8, CpuPort> {
        &self.cpu
    }

    /// Sets the input pins of the CPU.
    pub const fn set_pins_in(&mut self, pins: u8) {
        self.cpu.set_pins_in(pins);
    }

    /// Returns the output pins of the CPU.
    pub const fn pins_out(&self) -> u8 {
        self.cpu.pins_out()
    }

    /// Returns the CPU's next fetch address.
    pub const fn pc(&self) -> u8 {
        self.cpu.pc()
    }

    /// Returns the number of brick clocks run so far. A clock that traps the CPU is counted too.
    pub const fn cycles(&self) -> u64 {
        self.cycles
    }

    /// Sets the external inputs of bridge `bridge`, with bit j on `ext_in[j]`.
    pub const fn set_ext_in(&mut self, bridge: usize, value: u8) {
        self.ext_in[bridge] = value;
    }

    /// Returns the external outputs of bridge `bridge` in this cycle. They follow the fabric's
    /// state and external inputs, so they can change between clocks.
    pub fn ext_out(&self, bridge: usize) -> u8 {
        self.fabrics[bridge]
            .outputs(self.ext_in[bridge], self.int_in(bridge))
            .ext
    }

    /// Returns whether eTPU `k` runs a job.
    pub const fn etpu_busy(&self, k: usize) -> bool {
        self.etpus[k].busy()
    }

    /// Returns whether eTPU `k` has its done pulse in this cycle.
    pub const fn etpu_done(&self, k: usize) -> bool {
        self.etpus[k].done()
    }

    /// Returns word `word` of the SRAM of bridge `bridge`, without an access.
    pub const fn sram(&self, bridge: usize, word: u8) -> u16 {
        self.bridges[bridge].word(word)
    }

    /// Sets word `word` of the SRAM of bridge `bridge`, without an access.
    pub const fn set_sram(&mut self, bridge: usize, word: u8, value: u16) {
        self.bridges[bridge].set_word(word, value);
    }

    /// Returns the 32-bit word at CPU address `addr`, as the CPU reads it. Panics if `addr` is
    /// 128 or more.
    pub const fn word(&self, addr: u8) -> u32 {
        let (bridge, word) = locate(addr);
        let low = self.bridges[bridge].word(word) as u32;
        let high = self.bridges[bridge].word(word + 1) as u32;
        (high << 16) | low
    }

    /// Sets the 32-bit word at CPU address `addr` in the SRAM, without an access. Panics if `addr`
    /// is 128 or more.
    pub const fn set_word(&mut self, addr: u8, value: u32) {
        let (bridge, word) = locate(addr);
        self.bridges[bridge].set_word(word, value as u16);
        self.bridges[bridge].set_word(word + 1, (value >> 16) as u16);
    }

    /// Shifts `config` into the fabric of bridge `bridge`, then updates the fabric, which takes
    /// `CFG_BITS + 1` clocks. The whole brick runs during those clocks, as the RTL's clock does, so
    /// a loaded program keeps running. Returns the first trap, and the configuration loads either
    /// way.
    pub fn load_config(&mut self, bridge: usize, config: &FabricConfig) -> Result<(), Trap> {
        let mut result = Ok(());
        for &bit in config.bits().iter().rev() {
            self.config_pins[bridge] = ConfigPins {
                shift: true,
                bit,
                update: false,
            };
            result = result.and(self.step());
        }
        self.config_pins[bridge] = ConfigPins {
            shift: false,
            bit: false,
            update: true,
        };
        result = result.and(self.step());
        self.config_pins[bridge] = ConfigPins::default();
        result
    }

    /// Advances the brick by one clock. Every block reads its inputs before any block clocks, so
    /// each one sees the state from the start of the cycle, as the RTL's registers do. The CPU runs
    /// first because its request in this cycle is what the arbiters grant. Returns the CPU's
    /// result, and the other blocks run in the cycle of a trap.
    pub fn step(&mut self) -> Result<(), Trap> {
        let responses: [[Option<u16>; CLIENTS]; BRIDGES] =
            array::from_fn(|b| array::from_fn(|c| self.bridges[b].response(c)));
        self.cpu
            .memory_mut()
            .begin_cycle(array::from_fn(|b| responses[b][CPU_CLIENT]));
        let stepped = self.cpu.step();
        let cpu_request = self.cpu.memory().request();

        let int_in: [[bool; 2]; BRIDGES] = array::from_fn(|b| self.int_in(b));
        let outputs: [Outputs; BRIDGES] =
            array::from_fn(|b| self.fabrics[b].outputs(self.ext_in[b], int_in[b]));

        let mut requests = [[None; CLIENTS]; BRIDGES];
        if let Some((bridge, request)) = cpu_request {
            requests[bridge][CPU_CLIENT] = Some(request);
        }
        for (k, ports) in ETPU_PORTS.iter().enumerate() {
            for (port, &(bridge, client)) in ports.iter().enumerate() {
                requests[bridge][client] = self.etpus[k].port_request(port);
            }
        }
        for (bridge, client) in self.clients.iter().enumerate() {
            requests[bridge][EFPGA_CLIENT] = client.request();
        }
        let grants: [Option<(usize, Request)>; BRIDGES] =
            array::from_fn(|b| self.bridges[b].arbitrate(&requests[b]));
        let granted =
            |bridge: usize, client: usize| grants[bridge].is_some_and(|(won, _)| won == client);

        self.cpu
            .memory_mut()
            .grant(cpu_request.is_some_and(|(bridge, _)| granted(bridge, CPU_CLIENT)));
        for (k, etpu) in self.etpus.iter_mut().enumerate() {
            let start = output_bit(&outputs, ETPU_START[k]);
            let sel = output_bit(&outputs, ETPU_SEL[k]);
            let ports = ETPU_PORTS[k];
            etpu.clock(
                start,
                sel,
                self.job,
                ports.map(|(bridge, client)| granted(bridge, client)),
                ports.map(|(bridge, client)| responses[bridge][client]),
            );
        }
        for (bridge, client) in self.clients.iter_mut().enumerate() {
            let [bit_in, shift, go] = outputs[bridge].int;
            client.clock(
                bit_in,
                shift,
                go,
                granted(bridge, EFPGA_CLIENT),
                responses[bridge][EFPGA_CLIENT],
            );
        }
        for (bridge, fabric) in self.fabrics.iter_mut().enumerate() {
            fabric.clock(
                self.ext_in[bridge],
                int_in[bridge],
                self.config_pins[bridge],
            );
        }
        for (bridge, grant) in self.bridges.iter_mut().zip(grants) {
            bridge.clock(grant);
        }
        self.cycles += 1;
        stepped
    }

    /// Returns the status inputs that the eFPGA of bridge `bridge` reads: `busy`, then `rsp_bit`.
    const fn int_in(&self, bridge: usize) -> [bool; 2] {
        [self.clients[bridge].busy(), self.clients[bridge].rsp_bit()]
    }
}
