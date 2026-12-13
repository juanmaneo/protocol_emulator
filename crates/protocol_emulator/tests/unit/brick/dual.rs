// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// Test-only model of the superseded dual-port eTPU wrapper.
#[derive(Clone, Debug, Default)]
pub struct EtpuDual {
    matrix: MatrixUnit,
    out: Output,
    start_q: bool,
    ports: [EtpuPort; 2],
    done: bool,
}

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

/// Returns the operation that the matrix unit sees. The RTL ORs the two ports' codes, and only one
/// port is busy at a time, so the operation of the busy port is the one that counts.
fn combine(ops: [Op; 2]) -> Op {
    if ops[0] == Op::Nop { ops[1] } else { ops[0] }
}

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
