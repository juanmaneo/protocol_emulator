// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models one bridge's 64 x 16 SRAM and its four-client arbiter, as `systemverilog/rtl/br_sram_arbiter.sv` does.
//! A grant in cycle g performs the access on the edge that ends it, and the response is visible in
//! cycle g + 2. The model has no cache, so a response is the SRAM word itself.

/// Holds the words of one bridge SRAM.
pub const SRAM_WORDS: usize = 64;
/// Holds the arbiter clients of the brick SRAM: the CPU, eTPU sequencer and eFPGA client.
pub const CLIENTS: usize = 3;

/// Holds one client's request for one cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// Writes `wdata` to the word, rather than reading it.
    pub write: bool,
    /// Holds the word address, 0 to 63.
    pub addr: u8,
    /// Holds the write data, which a read ignores.
    pub wdata: u16,
}

/// Holds one bridge's SRAM and the arbiter registers, which pick the next grant.
#[derive(Clone, Debug)]
pub struct Bridge {
    sram: [u16; SRAM_WORDS],
    /// Holds the client that the round robin tries first.
    rr_start: usize,
    /// Holds the client granted in the last cycle, whose access is in the SRAM now.
    granted_q: Option<usize>,
    /// Holds the client whose response is visible in this cycle.
    responding_q: Option<usize>,
    /// Holds the word on the SRAM output, which the access of the last grant put there.
    sram_out: u16,
    /// Holds the response data, captured one cycle after the SRAM output.
    rdata_q: u16,
}

impl Default for Bridge {
    /// Returns a bridge with every word zero and no access in flight.
    fn default() -> Self {
        Self {
            sram: [0; SRAM_WORDS],
            rr_start: 0,
            granted_q: None,
            responding_q: None,
            sram_out: 0,
            rdata_q: 0,
        }
    }
}

impl Bridge {
    /// Returns the word at `addr`, so a test can read the SRAM without an access.
    pub const fn word(&self, addr: u8) -> u16 {
        self.sram[addr as usize]
    }

    /// Sets the word at `addr` without an access, so a test can preload the SRAM.
    pub const fn set_word(&mut self, addr: u8, value: u16) {
        self.sram[addr as usize] = value;
    }

    /// Returns the request that the round robin grants this cycle: the first requesting client,
    /// counting from the round-robin start and wrapping after the last client.
    pub fn arbitrate(&self, requests: &[Option<Request>; CLIENTS]) -> Option<(usize, Request)> {
        (0..CLIENTS)
            .map(|offset| (self.rr_start + offset) % CLIENTS)
            .find_map(|client| requests[client].map(|request| (client, request)))
    }

    /// Returns the response for `client` in this cycle, or `None` if that client has none.
    pub const fn response(&self, client: usize) -> Option<u16> {
        match self.responding_q {
            Some(owner) if owner == client => Some(self.rdata_q),
            _ => None,
        }
    }

    /// Advances the bridge by one clock. `grant` is the request that the arbiter granted in this
    /// cycle. A write commits on this edge, and a read returns the word as it is now. A write's
    /// response is the word it wrote, because the SRAM is write-through.
    pub fn clock(&mut self, grant: Option<(usize, Request)>) {
        self.rdata_q = self.sram_out;
        self.responding_q = self.granted_q;
        self.granted_q = grant.map(|(client, _)| client);
        if let Some((client, request)) = grant {
            let addr = usize::from(request.addr);
            if request.write {
                self.sram[addr] = request.wdata;
            }
            self.sram_out = self.sram[addr];
            self.rr_start = (client + 1) % CLIENTS;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Bridge, CLIENTS, Request};

    #[test]
    fn round_robin_grants_all_three_contending_clients_and_tags_two_clock_responses() {
        let mut bridge = Bridge::default();
        bridge.set_word(10, 0xA00A);
        bridge.set_word(11, 0xB00B);
        bridge.set_word(12, 0xC00C);
        let requests = std::array::from_fn(|client| {
            Some(Request {
                write: false,
                addr: 10 + client as u8,
                wdata: 0,
            })
        });

        for cycle in 0..CLIENTS + 1 {
            let expected = cycle % CLIENTS;
            let (client, request) = bridge.arbitrate(&requests).expect("contending request");
            assert_eq!(client, expected);
            bridge.clock(Some((client, request)));

            if cycle == 0 {
                assert!((0..CLIENTS).all(|id| bridge.response(id).is_none()));
            } else {
                let response_owner = (cycle - 1) % CLIENTS;
                assert_eq!(
                    bridge.response(response_owner),
                    Some(bridge.word(10 + response_owner as u8))
                );
                for other in 0..CLIENTS {
                    if other != response_owner {
                        assert!(bridge.response(other).is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn write_response_is_tagged_and_reports_written_value_after_two_clocks() {
        let mut bridge = Bridge::default();
        let write = Request {
            write: true,
            addr: 7,
            wdata: 0xCAFE,
        };
        bridge.clock(Some((2, write)));
        assert!(bridge.response(2).is_none());
        bridge.clock(None);
        assert_eq!(bridge.response(2), Some(0xCAFE));
        assert!(bridge.response(1).is_none());
        assert_eq!(bridge.word(7), 0xCAFE);
    }
}
