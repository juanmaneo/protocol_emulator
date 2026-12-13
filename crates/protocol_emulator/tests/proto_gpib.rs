// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the cycle-accurate behaviour of the GPIB talker in `examples/gpib_talker.asm`.
//!
//! A listener model answers DAV with NRFD and NDAC after configurable delays. The
//! traces are then checked against the source handshake rules.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use std::ops::Range;

use testkit::{program, run_closed_loop};

/// Masks the seven data lines on pins_out, pins 0 to 6.
const DATA: u8 = 0x7F;
/// Masks the DAV line on pins_out, pin 7, which the talker asserts when a byte is valid.
const DAV: u8 = 0x80;
/// Masks the NRFD line on pins_in, pin 0, which the listener asserts while it is busy.
const NRFD: u8 = 0x01;
/// Masks the NDAC line on pins_in, pin 1, which the listener drives after it accepts a byte.
const NDAC: u8 = 0x02;

/// Holds the listener's reply delays in cycles, counted from an edge of DAV until the answer
/// shows on pins_in. A delay of `n` shows in cycle `edge + n`, so 1 is the fastest reply.
#[derive(Clone, Copy)]
struct Delays {
    /// Gives the delay from DAV rising until NDAC goes low.
    accept: usize,
    /// Gives the delay from DAV falling until NDAC goes high.
    release: usize,
    /// Gives the delay from DAV falling until NRFD goes low.
    ready: usize,
}

/// Holds a listener that answers within a cycle or two, so the timing tests measure the
/// talker's own pace.
const PROMPT: Delays = Delays {
    accept: 2,
    release: 1,
    ready: 1,
};

/// Models a listener that asserts NRFD as soon as it latches a byte, so the talker sees it
/// busy until the listener has finished with that byte.
struct Listener {
    delays: Delays,
    dav: bool,
    /// Holds pins_in as it stands before the scheduled changes below are applied.
    pins: u8,
    /// Lists the changes as `(cycle, mask, level)`: from `cycle` on, the masked pins take `level`.
    scheduled: Vec<(usize, u8, bool)>,
    received: Vec<u8>,
}

impl Listener {
    /// Returns a listener that has latched no byte, with NDAC high because it starts released.
    const fn new(delays: Delays) -> Self {
        Self {
            delays,
            dav: false,
            pins: NDAC,
            scheduled: Vec::new(),
            received: Vec::new(),
        }
    }

    /// Reacts to pins_out of `cycle` by scheduling the listener's answer, then returns pins_in
    /// for cycle `cycle + 1`.
    fn respond(&mut self, cycle: usize, pins_out: u8) -> u8 {
        let dav = pins_out & DAV != 0;
        if dav && !self.dav {
            self.received.push(pins_out & DATA);
            self.pins |= NRFD;
            self.scheduled
                .push((cycle + self.delays.accept, NDAC, false));
        } else if !dav && self.dav {
            self.scheduled
                .push((cycle + self.delays.release, NDAC, true));
            self.scheduled
                .push((cycle + self.delays.ready, NRFD, false));
        }
        self.dav = dav;
        self.pins_at(cycle + 1)
    }

    /// Applies every change due by `cycle` and returns the resulting pins_in.
    fn pins_at(&mut self, cycle: usize) -> u8 {
        let pins = &mut self.pins;
        self.scheduled.retain(|&(at, mask, level)| {
            let due = at <= cycle;
            if due {
                if level {
                    *pins |= mask;
                } else {
                    *pins &= !mask;
                }
            }
            !due
        });
        *pins
    }
}

/// Holds the traces of one run. Entry `i` is cycle `i + 1`.
struct Run {
    pins_out: Vec<u8>,
    pins_in: Vec<u8>,
    received: Vec<u8>,
}

/// Runs the talker for `cycles` cycles and checks the handshake on the trace.
fn talk(delays: Delays, cycles: usize) -> Run {
    let words = program("gpib_talker");
    let mut listener = Listener::new(delays);
    let mut pins_in = Vec::with_capacity(cycles + 1);
    let pins_out = run_closed_loop(&words, cycles, |cycle, out| {
        let input = listener.respond(cycle, out);
        pins_in.push(input);
        input
    });
    let run = Run {
        pins_out,
        pins_in,
        received: listener.received,
    };
    assert_handshake(&run);
    run
}

/// Returns whether pin `bit` is high in `pins`, so the checks can name signals instead of
/// masking bits.
const fn high(pins: u8, bit: u8) -> bool {
    pins & bit != 0
}

/// Lists the DAV pulses that end inside the trace as `(first, end)`: DAV is high on indices
/// `first..end`. A pulse still high at the end is left out, because its length is not known yet.
fn dav_pulses(pins_out: &[u8]) -> Vec<(usize, usize)> {
    let mut pulses = Vec::new();
    let mut first = None;
    for (i, &pins) in pins_out.iter().enumerate() {
        match (first, high(pins, DAV)) {
            (None, true) => first = Some(i),
            (Some(start), false) => {
                pulses.push((start, i));
                first = None;
            }
            _ => {}
        }
    }
    pulses
}

/// Returns the DAV pulses of a run. It fails unless the talker sent at least three bytes, so
/// the gap checks have gaps to measure.
fn sent_pulses(run: &Run) -> Vec<(usize, usize)> {
    let pulses = dav_pulses(&run.pins_out);
    assert!(pulses.len() >= 3, "only {} bytes sent", pulses.len());
    pulses
}

/// Returns the index range between each pair of DAV pulses, the wait the talker has to keep.
fn gaps(pulses: &[(usize, usize)]) -> Vec<Range<usize>> {
    pulses.windows(2).map(|pair| pair[0].1..pair[1].0).collect()
}

/// Checks the handshake rules on every cycle of `run`.
fn assert_handshake(run: &Run) {
    for (i, &out) in run.pins_out.iter().enumerate() {
        let cycle = i + 1;
        let before = if i == 0 { 0 } else { run.pins_out[i - 1] };
        let input = run.pins_in[i];
        if high(out, DAV) && !high(before, DAV) {
            assert!(
                !high(input, NRFD),
                "cycle {cycle}: DAV rose while NRFD was asserted"
            );
            assert!(
                high(input, NDAC),
                "cycle {cycle}: DAV rose before NDAC was reset"
            );
        }
        if (out & DATA) != (before & DATA) {
            assert!(
                !high(input, NRFD),
                "cycle {cycle}: data changed while NRFD was asserted"
            );
            assert!(
                !high(before, DAV),
                "cycle {cycle}: data changed while DAV was asserted"
            );
        }
    }
}

#[test]
fn counter_is_sent_in_order_and_wraps_at_7f() {
    let run = talk(PROMPT, 4000);
    assert!(
        run.received.len() >= 130,
        "only {} bytes sent",
        run.received.len()
    );
    for (i, &byte) in run.received.iter().enumerate() {
        assert_eq!(byte, (i % 0x80) as u8, "byte {i}");
    }
}

#[test]
fn each_byte_takes_15_cycles_with_a_prompt_listener() {
    let rises: Vec<usize> = sent_pulses(&talk(PROMPT, 200))
        .iter()
        .map(|&(first, _)| first)
        .collect();
    for pair in rises.windows(2) {
        assert_eq!(
            pair[1] - pair[0],
            15,
            "DAV rises at indices {} and {}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn dav_stays_asserted_until_the_listener_accepts() {
    let run = talk(
        Delays {
            accept: 50,
            ..PROMPT
        },
        600,
    );
    for (first, end) in sent_pulses(&run) {
        assert!(
            end - first >= 50,
            "DAV at cycle {} lasted {} cycles",
            first + 1,
            end - first
        );
    }
}

#[test]
fn talker_waits_while_nrfd_is_asserted() {
    let run = talk(
        Delays {
            ready: 50,
            ..PROMPT
        },
        800,
    );
    for gap in gaps(&sent_pulses(&run)) {
        assert!(gap.len() >= 50, "gap {gap:?} is shorter than NRFD");
        let nrfd = gap.clone().filter(|&i| high(run.pins_in[i], NRFD)).count();
        assert!(nrfd >= 50, "NRFD asserted for {nrfd} cycles in gap {gap:?}");
        let held = run.pins_out[gap.start] & DATA;
        assert!(
            run.pins_out[gap.clone()]
                .iter()
                .all(|&pins| (pins & DATA) == held),
            "data changed in gap {gap:?}"
        );
    }
}

#[test]
fn talker_waits_for_ndac_to_reset_before_the_next_byte() {
    let run = talk(
        Delays {
            release: 50,
            ready: 0,
            ..PROMPT
        },
        800,
    );
    for gap in gaps(&sent_pulses(&run)) {
        assert!(gap.len() >= 50, "gap {gap:?} is shorter than NDAC");
        let ndac = gap.clone().filter(|&i| !high(run.pins_in[i], NDAC)).count();
        assert!(ndac >= 50, "NDAC low for {ndac} cycles in gap {gap:?}");
    }
}
