// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Serves the CPU's data memory from the brick's one 64 x 16 SRAM. A valid 32-bit access is two
//! 16-bit SRAM accesses, low half first. The 64-word macro therefore exposes 32 CPU words; accesses
//! outside that range read as zero and writes are ignored rather than wrapping or aliasing.

use super::bridge::Request;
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

/// Holds the CPU's data-memory port. Requests pass through the shared SRAM arbiter.
#[derive(Clone, Debug, Default)]
pub struct CpuPort {
    phase: Phase,
    word: u8,
    write: bool,
    wdata: u32,
    low: u16,
    response: Option<u16>,
    request: Option<Request>,
}

impl CpuPort {
    /// Starts a cycle with the response for the CPU client, and drops the previous request.
    pub const fn begin_cycle(&mut self, response: Option<u16>) {
        self.response = response;
        self.request = None;
    }

    /// Returns the request presented in this cycle, if any.
    pub const fn request(&self) -> Option<Request> {
        self.request
    }

    /// Records whether the arbiter granted the request presented in this cycle.
    pub const fn grant(&mut self, granted: bool) {
        match (self.phase, granted) {
            (Phase::Idle, true) => self.phase = Phase::WaitLow,
            (Phase::IssueHigh, true) => self.phase = Phase::WaitHigh,
            _ => {}
        }
    }

    /// Returns the request for one half of the current CPU word.
    const fn half(&self, half: u8) -> Request {
        Request {
            write: self.write,
            addr: self.word + half,
            wdata: if half == 0 {
                self.wdata as u16
            } else {
                (self.wdata >> 16) as u16
            },
        }
    }
}

impl DataMemory for CpuPort {
    /// Returns `None` until both SRAM halves have responded. Requests remain asserted until granted.
    fn access(&mut self, write: bool, addr: u8, wdata: u32) -> Option<u32> {
        match self.phase {
            Phase::Idle if addr >= 32 => Some(0),
            Phase::Idle => {
                self.word = addr << 1;
                self.write = write;
                self.wdata = wdata;
                self.request = Some(self.half(0));
                None
            }
            Phase::WaitLow => {
                self.low = self.response?;
                self.phase = Phase::IssueHigh;
                self.request = Some(self.half(1));
                None
            }
            Phase::IssueHigh => {
                self.request = Some(self.half(1));
                None
            }
            Phase::WaitHigh => {
                let high = self.response?;
                self.phase = Phase::Idle;
                Some((u32::from(high) << 16) | u32::from(self.low))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CpuPort;
    use crate::cpu::DataMemory;

    #[test]
    fn out_of_range_access_completes_without_requesting_sram() {
        let mut port = CpuPort::default();
        assert_eq!(port.access(false, 32, 0), Some(0));
        assert!(port.request().is_none());
        assert_eq!(port.access(true, 127, 0xDEAD_BEEF), Some(0));
        assert!(port.request().is_none());
    }

    #[test]
    fn cpu_access_requests_low_half_before_high_half() {
        let mut port = CpuPort::default();
        assert_eq!(port.access(false, 3, 0), None);
        assert_eq!(port.request().map(|request| request.addr), Some(6));
        port.grant(true);
        port.begin_cycle(Some(0x5678));

        assert_eq!(port.access(false, 3, 0), None);
        assert_eq!(port.request().map(|request| request.addr), Some(7));
        port.grant(true);
        port.begin_cycle(Some(0x1234));

        assert_eq!(port.access(false, 3, 0), Some(0x1234_5678));
        assert!(port.request().is_none());
    }
}
