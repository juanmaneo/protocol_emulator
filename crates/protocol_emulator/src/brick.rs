// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models the revised Matriochki brick: one 32-bit CPU, one shared 64 x 16 data SRAM, one eFPGA
//! with its serial client, and one single-client eTPU. One `Brick::step` is one clock. The model
//! has no caches, so LD/ST latency differs from the cached RTL implementation.

mod bridge;
mod dual;
mod efpga;
mod port;

use crate::cpu::{Cpu, ProgramTooLong, Trap};
use bridge::{Bridge, CLIENTS, Request};
use dual::EtpuSingle;
use efpga::{ConfigPins, Fabric, Outputs, SerialClient};

pub use dual::EtpuJob;
pub use efpga::{CFG_BITS, FabricConfig};
pub use port::CpuPort;

const CPU_CLIENT: usize = 0;
const ETPU_CLIENT: usize = 1;
const EFPGA_CLIENT: usize = 2;
const SRAM_WORDS: usize = 64;
const CPU_WORDS: usize = SRAM_WORDS / 2;

/// Holds one brick and the single shared SRAM arbiter.
pub struct Brick {
    cpu: Cpu<8, CpuPort>,
    sram: Bridge,
    fabric: Fabric,
    client: SerialClient,
    etpu: EtpuSingle,
    job: EtpuJob,
    ext_in: u8,
    config_pins: ConfigPins,
    cycles: u64,
}

impl Default for Brick {
    fn default() -> Self {
        Self::new()
    }
}

impl Brick {
    /// Returns a reset brick whose eTPU runs the default job.
    pub fn new() -> Self {
        Self::with_job(EtpuJob::default())
    }

    /// Returns a reset brick whose eTPU runs `job`.
    pub fn with_job(job: EtpuJob) -> Self {
        Self {
            cpu: Cpu::with_memory(CpuPort::default()),
            sram: Bridge::default(),
            fabric: Fabric::default(),
            client: SerialClient::default(),
            etpu: EtpuSingle::default(),
            job,
            ext_in: 0,
            config_pins: ConfigPins::default(),
            cycles: 0,
        }
    }

    /// Loads `words` into the CPU instruction memory at address zero.
    pub const fn load(&mut self, words: &[u16]) -> Result<(), ProgramTooLong> {
        self.cpu.load(words)
    }

    /// Returns the CPU, so a test can inspect registers, pins and memory accesses.
    pub const fn cpu(&self) -> &Cpu<8, CpuPort> {
        &self.cpu
    }

    pub const fn set_pins_in(&mut self, pins: u8) {
        self.cpu.set_pins_in(pins);
    }

    pub const fn pins_out(&self) -> u8 {
        self.cpu.pins_out()
    }

    pub const fn pc(&self) -> u8 {
        self.cpu.pc()
    }

    pub const fn cycles(&self) -> u64 {
        self.cycles
    }

    /// Sets the eFPGA external input bus.
    pub const fn set_ext_in(&mut self, value: u8) {
        self.ext_in = value;
    }

    /// Returns the eFPGA external output bus in this cycle.
    pub fn ext_out(&self) -> u8 {
        self.fabric.outputs(self.ext_in, self.int_in()).ext
    }

    pub const fn etpu_busy(&self) -> bool {
        self.etpu.busy()
    }

    pub const fn etpu_done(&self) -> bool {
        self.etpu.done()
    }

    /// Returns an SRAM word without an access.
    pub const fn sram(&self, word: u8) -> u16 {
        self.sram.word(word)
    }

    /// Sets an SRAM word without an access.
    pub const fn set_sram(&mut self, word: u8, value: u16) {
        self.sram.set_word(word, value);
    }

    /// Returns a CPU data word. Addresses outside the 32-word map read as zero.
    pub const fn word(&self, addr: u8) -> u32 {
        if addr >= CPU_WORDS as u8 {
            return 0;
        }
        let low = self.sram.word(addr << 1) as u32;
        let high = self.sram.word((addr << 1) + 1) as u32;
        (high << 16) | low
    }

    /// Sets a CPU data word. Addresses outside the 32-word map are ignored.
    pub const fn set_word(&mut self, addr: u8, value: u32) {
        if addr < CPU_WORDS as u8 {
            self.sram.set_word(addr << 1, value as u16);
            self.sram.set_word((addr << 1) + 1, (value >> 16) as u16);
        }
    }

    /// Shifts a configuration into the eFPGA, then updates it. The whole brick runs during these
    /// clocks, and this returns the first CPU trap while still completing the configuration.
    pub fn load_config(&mut self, config: &FabricConfig) -> Result<(), Trap> {
        let mut result = Ok(());
        for &bit in config.bits().iter().rev() {
            self.config_pins = ConfigPins {
                shift: true,
                bit,
                update: false,
            };
            result = result.and(self.step());
        }
        self.config_pins = ConfigPins {
            shift: false,
            bit: false,
            update: true,
        };
        result = result.and(self.step());
        self.config_pins = ConfigPins::default();
        result
    }

    /// Advances every block one clock. Reads observe pre-edge state, then all blocks clock.
    pub fn step(&mut self) -> Result<(), Trap> {
        let responses: [Option<u16>; CLIENTS] =
            std::array::from_fn(|client| self.sram.response(client));
        self.cpu.memory_mut().begin_cycle(responses[CPU_CLIENT]);
        let stepped = self.cpu.step();
        let cpu_request = self.cpu.memory().request();

        let int_in = self.int_in();
        let outputs: Outputs = self.fabric.outputs(self.ext_in, int_in);
        let mut requests: [Option<Request>; CLIENTS] = [None; CLIENTS];
        requests[CPU_CLIENT] = cpu_request;
        requests[ETPU_CLIENT] = self.etpu.request();
        requests[EFPGA_CLIENT] = self.client.request();
        let grant = self.sram.arbitrate(&requests);
        let granted = |client| grant.is_some_and(|(winner, _)| winner == client);

        self.cpu
            .memory_mut()
            .grant(cpu_request.is_some() && granted(CPU_CLIENT));
        self.etpu.clock(
            outputs.ext & 1 != 0,
            self.job,
            granted(ETPU_CLIENT),
            responses[ETPU_CLIENT],
        );
        let [bit_in, shift, go] = outputs.int;
        self.client.clock(
            bit_in,
            shift,
            go,
            granted(EFPGA_CLIENT),
            responses[EFPGA_CLIENT],
        );
        self.fabric.clock(self.ext_in, int_in, self.config_pins);
        self.sram.clock(grant);
        self.cycles += 1;
        stepped
    }

    const fn int_in(&self) -> [bool; 2] {
        [self.client.busy(), self.client.rsp_bit()]
    }
}
