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

#[cfg(test)]
#[path = "../../tests/unit/brick/dual.rs"]
mod tests;
