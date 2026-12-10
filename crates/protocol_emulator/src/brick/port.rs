// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Serves the CPU's data memory from the bridges. A 32-bit access is two 16-bit SRAM accesses on
//! client 0 of one bridge, the low half first, as `rtl/pe_cache_bridge.sv` splits it. It completes
//! when the response of the high half arrives, so the CPU's EX stage stalls until then.

use super::bridge::Request;
use super::{BRIDGES, locate};
use crate::cpu::DataMemory;

/// Holds where one 32-bit access is in its two SRAM accesses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// No access is in flight, so the next cycle requests the low half.
    #[default]
    Idle,
    /// The low half is granted, and its response is due.
    WaitLow,
    /// The low half has its response, and the high half is to be requested.
    IssueHigh,
    /// The high half is granted, and its response is due.
    WaitHigh,
}

/// Holds the CPU's data-memory port of a brick. It presents one request per cycle, and the brick
/// grants it through the bridge arbiters.
#[derive(Clone, Debug, Default)]
pub struct CpuPort {
    phase: Phase,
    bridge: usize,
    word: u8,
    write: bool,
    wdata: u32,
    low: u16,
    responses: [Option<u16>; BRIDGES],
    request: Option<(usize, Request)>,
}

impl CpuPort {
    /// Starts a cycle with the response that each bridge gives client 0 in this cycle, and drops
    /// the request of the last cycle.
    pub const fn begin_cycle(&mut self, responses: [Option<u16>; BRIDGES]) {
        self.responses = responses;
        self.request = None;
    }

    /// Returns the bridge and request that the CPU presents in this cycle, if any.
    pub const fn request(&self) -> Option<(usize, Request)> {
        self.request
    }

    /// Records whether the arbiter granted the request presented in this cycle. A granted request
    /// moves the access on to its response.
    pub const fn grant(&mut self, granted: bool) {
        match (self.phase, granted) {
            (Phase::Idle, true) => self.phase = Phase::WaitLow,
            (Phase::IssueHigh, true) => self.phase = Phase::WaitHigh,
            _ => {}
        }
    }

    /// Returns the request for one half of the current access: 0 for the low half, 1 for the high.
    const fn half(&self, half: u8) -> (usize, Request) {
        let wdata = if half == 0 {
            self.wdata as u16
        } else {
            (self.wdata >> 16) as u16
        };
        let request = Request {
            write: self.write,
            addr: self.word + half,
            wdata,
        };
        (self.bridge, request)
    }
}

impl DataMemory for CpuPort {
    /// Returns `None` until both halves have responded. The access that is pending is retried on
    /// every cycle, so the request stays on the bus until it is granted.
    fn access(&mut self, write: bool, addr: u8, wdata: u32) -> Option<u32> {
        match self.phase {
            Phase::Idle => {
                (self.bridge, self.word) = locate(addr);
                self.write = write;
                self.wdata = wdata;
                self.request = Some(self.half(0));
                None
            }
            Phase::WaitLow => {
                self.low = self.responses[self.bridge]?;
                self.phase = Phase::IssueHigh;
                self.request = Some(self.half(1));
                None
            }
            Phase::IssueHigh => {
                self.request = Some(self.half(1));
                None
            }
            Phase::WaitHigh => {
                let high = self.responses[self.bridge]?;
                self.phase = Phase::Idle;
                Some((u32::from(high) << 16) | u32::from(self.low))
            }
        }
    }
}
