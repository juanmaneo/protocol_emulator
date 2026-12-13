// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models one eTPU, as `systemverilog/rtl/etpu_dual.sv` and `systemverilog/rtl/etpu_port.sv` do: a matrix unit from the `etpu`
//! crate and two operand ports. The ports sit on two bridges, and a job runs from the one that
//! `sel` picks. Each port steps through its job one SRAM request at a time.

use etpu::{Etpu as MatrixUnit, Op, Output};

use super::bridge::Request;

/// Holds the addresses and count of a job, which the brick's `ETPU_*` parameters set. The addresses
/// are SRAM word addresses on the bridge that runs the job, and they wrap modulo 64.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EtpuJob {
    /// Holds the address of the first LOAD word. The second LOAD word is the next address.
    pub base: u8,
    /// Holds the address of the first STREAM word.
    pub stream_addr: u8,
    /// Holds the number of STREAM words.
    pub stream_count: u8,
    /// Holds the address of the first of the four result halves.
    pub result_addr: u8,
}

impl Default for EtpuJob {
    /// Returns the brick's defaults: operands at words 0 and 1, the stream at words 2 and 3, and
    /// the result halves at words 4 to 7.
    fn default() -> Self {
        Self {
            base: 0,
            stream_addr: 2,
            stream_count: 2,
            result_addr: 4,
        }
    }
}

/// Holds the step of a job. A step that touches the SRAM waits for its response, and a step that
/// reads the matrix unit waits for the output of its READ.
#[derive(Clone, Copy, Debug, Default)]
enum State {
    #[default]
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
}

/// Returns a read request for `addr`.
const fn read(addr: u8) -> Request {
    Request {
        write: false,
        addr,
        wdata: 0,
    }
}

/// Holds one operand port, the sequencer of a job on one bridge. It reads two LOAD words, streams
/// the stream words, reads both accumulator rows and writes their four halves.
#[derive(Clone, Debug, Default)]
pub struct EtpuPort {
    state: State,
    base: u8,
    stream_addr: u8,
    remaining: u8,
    result_addr: u8,
    load: [u16; 2],
    stream_word: u16,
    result: [u16; 4],
    write_index: usize,
}

impl EtpuPort {
    /// Returns the operation that this port drives on the matrix unit in this cycle.
    const fn op(&self) -> Op {
        match self.state {
            State::Load0 => Op::Load(self.load[0]),
            State::Load1 => Op::Load(self.load[1]),
            State::Stream => Op::Stream(self.stream_word),
            State::Read0 | State::Read1 => Op::Read,
            _ => Op::Nop,
        }
    }

    /// Returns whether a job runs on this port.
    pub const fn busy(&self) -> bool {
        !matches!(self.state, State::Idle)
    }

    /// Returns the SRAM request that this port presents in this cycle, if any.
    pub const fn request(&self) -> Option<Request> {
        match self.state {
            State::ReqBase0 => Some(read(self.base)),
            State::ReqBase1 => Some(read((self.base + 1) & 63)),
            State::ReqStream => Some(read(self.stream_addr)),
            State::ReqWrite => Some(Request {
                write: true,
                addr: (self.result_addr + self.write_index as u8) & 63,
                wdata: self.result[self.write_index],
            }),
            _ => None,
        }
    }

    /// Advances the port by one clock. `start` accepts a job, with its addresses in `job`.
    /// `granted` and `response` are the arbiter's grant and response for this port, and `out` is
    /// the matrix unit's output in this cycle. Returns true in the cycle that finishes the job.
    pub const fn clock(
        &mut self,
        start: bool,
        job: EtpuJob,
        granted: bool,
        response: Option<u16>,
        out: Output,
    ) -> bool {
        let mut finished = false;
        match self.state {
            State::Idle => {
                if start {
                    self.base = job.base & 63;
                    self.stream_addr = job.stream_addr & 63;
                    self.remaining = job.stream_count & 63;
                    self.result_addr = job.result_addr & 63;
                    self.state = State::ReqBase0;
                }
            }
            State::ReqBase0 => {
                if granted {
                    self.state = State::WaitBase0;
                }
            }
            State::WaitBase0 => {
                if let Some(word) = response {
                    self.load[0] = word;
                    self.state = State::ReqBase1;
                }
            }
            State::ReqBase1 => {
                if granted {
                    self.state = State::WaitBase1;
                }
            }
            State::WaitBase1 => {
                if let Some(word) = response {
                    self.load[1] = word;
                    self.state = State::Load0;
                }
            }
            State::Load0 => self.state = State::Load1,
            State::Load1 => {
                self.state = if self.remaining == 0 {
                    State::Read0
                } else {
                    State::ReqStream
                };
            }
            State::ReqStream => {
                if granted {
                    self.state = State::WaitStream;
                }
            }
            State::WaitStream => {
                if let Some(word) = response {
                    self.stream_word = word;
                    self.state = State::Stream;
                }
            }
            State::Stream => {
                let last = self.remaining == 1;
                self.remaining -= 1;
                self.stream_addr = (self.stream_addr + 1) & 63;
                self.state = if last { State::Read0 } else { State::ReqStream };
            }
            State::Read0 => self.state = State::WaitRead0,
            State::WaitRead0 => {
                if out.valid {
                    self.result[0] = out.data as u16;
                    self.result[1] = (out.data >> 16) as u16;
                    self.state = State::Read1;
                }
            }
            State::Read1 => self.state = State::WaitRead1,
            State::WaitRead1 => {
                if out.valid {
                    self.result[2] = out.data as u16;
                    self.result[3] = (out.data >> 16) as u16;
                    self.write_index = 0;
                    self.state = State::ReqWrite;
                }
            }
            State::ReqWrite => {
                if granted {
                    self.state = State::WaitWrite;
                }
            }
            State::WaitWrite => {
                if response.is_some() {
                    if self.write_index == 3 {
                        self.state = State::Idle;
                        finished = true;
                    } else {
                        self.write_index += 1;
                        self.state = State::ReqWrite;
                    }
                }
            }
        }
        finished
    }
}

/// Test-only model of the superseded dual-port eTPU wrapper.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub struct EtpuDual {
    matrix: MatrixUnit,
    out: Output,
    start_q: bool,
    ports: [EtpuPort; 2],
    done: bool,
}

#[cfg(test)]
impl EtpuDual {
    /// Returns whether a job runs on either port.
    pub const fn busy(&self) -> bool {
        self.ports[0].busy() || self.ports[1].busy()
    }

    /// Returns whether the done pulse is high in this cycle.
    pub const fn done(&self) -> bool {
        self.done
    }

    /// Returns the SRAM request of port `port` (0 for a, 1 for b) in this cycle, if any.
    pub const fn port_request(&self, port: usize) -> Option<Request> {
        self.ports[port].request()
    }

    /// Advances the eTPU by one clock. A rising `start` while both ports are idle starts a job on
    /// the port that `sel` picks, and a start edge while either port is busy is ignored. `granted`
    /// and `responses` are per port.
    pub fn clock(
        &mut self,
        start: bool,
        sel: bool,
        job: EtpuJob,
        granted: [bool; 2],
        responses: [Option<u16>; 2],
    ) {
        let accept = start && !self.start_q && !self.busy();
        let op = combine([self.ports[0].op(), self.ports[1].op()]);
        let out = self.out;
        let mut done = false;
        for (index, port) in self.ports.iter_mut().enumerate() {
            let start_port = accept && index == usize::from(sel);
            done |= port.clock(start_port, job, granted[index], responses[index], out);
        }
        self.out = self.matrix.step(op);
        self.done = done;
        self.start_q = start;
    }
}

/// Holds one eTPU with a single sequencer and one SRAM client.
#[derive(Clone, Debug, Default)]
pub struct EtpuSingle {
    matrix: MatrixUnit,
    out: Output,
    start_q: bool,
    port: EtpuPort,
    done: bool,
}

impl EtpuSingle {
    /// Returns whether the sequencer is running a job.
    pub const fn busy(&self) -> bool {
        self.port.busy()
    }

    /// Returns whether the done pulse is high in this cycle.
    pub const fn done(&self) -> bool {
        self.done
    }

    /// Returns the SRAM request presented by the sequencer in this cycle.
    pub const fn request(&self) -> Option<Request> {
        self.port.request()
    }

    /// Advances the single-port eTPU by one clock.
    pub fn clock(&mut self, start: bool, job: EtpuJob, granted: bool, response: Option<u16>) {
        let accept = start && !self.start_q && !self.busy();
        let op = self.port.op();
        let out = self.out;
        self.done = self.port.clock(accept, job, granted, response, out);
        self.out = self.matrix.step(op);
        self.start_q = start;
    }
}

/// Returns the operation that the matrix unit sees. The RTL ORs the two ports' codes, and only one
/// port is busy at a time, so the operation of the busy port is the one that counts.
#[cfg(test)]
fn combine(ops: [Op; 2]) -> Op {
    if ops[0] == Op::Nop { ops[1] } else { ops[0] }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holds what one job did on port a: the SRAM requests that were granted, the cycles in which
    /// the eTPU was busy and the done pulses it raised.
    struct Run {
        grants: usize,
        busy_cycles: usize,
        done_pulses: usize,
    }

    /// Runs `job` on port a of a new eTPU, with port b idle and `sram` as the bridge. Each request
    /// waits one cycle for its grant, and its response arrives two cycles after the grant, as the
    /// bridge delivers it.
    fn run_on_port_a(job: EtpuJob, sram: &mut [u16; 64]) -> Run {
        let mut etpu = EtpuDual::default();
        let mut pipe: [Option<u16>; 2] = [None, None];
        let mut waited = 0;
        let mut run = Run {
            grants: 0,
            busy_cycles: 0,
            done_pulses: 0,
        };
        for cycle in 0..100 {
            assert_eq!(etpu.port_request(1), None);
            let request = etpu.port_request(0);
            waited = if request.is_some() { waited + 1 } else { 0 };
            let grant = request.is_some() && waited == 2;
            let response = pipe[0].take();
            pipe[0] = pipe[1].take();
            if let Some(request) = request.filter(|_| grant) {
                run.grants += 1;
                let word = if request.write {
                    sram[usize::from(request.addr)] = request.wdata;
                    request.wdata
                } else {
                    sram[usize::from(request.addr)]
                };
                pipe[1] = Some(word);
            }
            run.busy_cycles += usize::from(etpu.busy());
            etpu.clock(cycle == 0, false, job, [grant, false], [response, None]);
            run.done_pulses += usize::from(etpu.done());
        }
        assert!(!etpu.busy());
        run
    }

    #[test]
    fn job_on_port_a_computes_the_matmul_when_each_request_waits_a_cycle() {
        let mut sram = [0u16; 64];
        sram[..4].copy_from_slice(&[0xFE03, 0x0401, 0xFF05, 0x02FD]);
        let run = run_on_port_a(EtpuJob::default(), &mut sram);
        assert_eq!(run.grants, 8);
        // The uncontended job takes 34 busy cycles, and each of its eight requests waits one more.
        assert_eq!(run.busy_cycles, 42);
        assert_eq!(run.done_pulses, 1);
        assert_eq!(&sram[4..8], &[4, 0, 6, 0]);
    }

    #[test]
    fn job_without_stream_words_reads_zero_accumulators() {
        let mut sram = [u16::MAX; 64];
        let job = EtpuJob {
            stream_count: 0,
            ..EtpuJob::default()
        };
        let run = run_on_port_a(job, &mut sram);
        assert_eq!(run.grants, 6);
        // Uncontended, a job without stream words takes 26 busy cycles, and each of its six
        // requests waits one more.
        assert_eq!(run.busy_cycles, 32);
        assert_eq!(run.done_pulses, 1);
        assert_eq!(&sram[4..8], &[0, 0, 0, 0]);
    }
}
