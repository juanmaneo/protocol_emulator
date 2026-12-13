// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the cycle-accurate behaviour of the I3C master in `examples/i3c_write.asm`.
//!
//! A target model sits on the open-drain bus, wired-AND as in `proto_i2c.rs`. It
//! recognises START and STOP and samples bytes on SCL rising edges. It acknowledges the
//! header for dynamic address 0x2A by pulling SDA low during the 9th bit. It does not
//! acknowledge data bytes. Instead it checks the parity bit T that follows each one. The
//! target NACKs the first header, as a busy device would, so the master must send STOP
//! and retry.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use testkit::bus::{Condition, Lines, SCL, SDA, trace_conditions};
use testkit::{assert_only_driven, program, run_closed_loop};

/// Holds the header of a private write to dynamic address 0x2A: address << 1 | write.
const WRITE_HEADER: u8 = 0x2A << 1;
/// Counts the headers the target NACKs before it accepts one, as a busy target does.
const BUSY_NACKS: u32 = 1;
/// Holds the data bytes that the master writes after each accepted header.
const PAYLOAD: [u8; 2] = [0x3C, 0x07];
/// Holds the cycle budget, which is long enough for the busy attempt and several complete
/// transactions.
const CYCLES: usize = 3000;

/// Describes what the target saw on the bus: a START, a STOP, a header, or a data byte with its
/// parity bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Start,
    Stop,
    Header {
        value: u8,
        acked: bool,
    },
    /// Holds `t`, the parity bit as it appeared on the bus. Holds `parity_ok`, which is true when
    /// `t` is the odd-parity bit of `value`, so `value` and `t` hold an odd number of ones.
    Data {
        value: u8,
        t: bool,
        parity_ok: bool,
    },
}

/// Tracks where the target is within a byte: idle, receiving bits, or handling the ninth bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    /// Holds the bits received so far: `count` bits are in `shift`, the first one in the MSB.
    Bits {
        count: u8,
        shift: u8,
        header: bool,
    },
    /// Waits for the ninth bit, which carries the ACK of a header or the parity bit of data.
    Ninth {
        value: u8,
        header: bool,
    },
    /// Holds the state after the ninth bit, because SDA is released only when SCL falls.
    Released,
}

/// Models a target that ACKs one header, NACKs busy headers, and checks the parity bit of data.
struct Target {
    phase: Phase,
    busy_nacks: u32,
    pull_low: bool,
    prev: Lines,
    events: Vec<Event>,
}

impl Target {
    /// Returns an idle target that will NACK its first matching header, as a busy device does.
    const fn new() -> Self {
        Self {
            phase: Phase::Idle,
            busy_nacks: BUSY_NACKS,
            pull_low: false,
            prev: Lines::RESET,
            events: Vec::new(),
        }
    }

    /// Reacts to the master's pins_out for one cycle and returns the pins_in that the master
    /// reads next.
    fn respond(&mut self, pins_out: u8) -> u8 {
        let prev = self.prev;
        let now = Lines::from_pins(pins_out, self.pull_low);
        let sda = now.sda;

        match prev.condition_to(now) {
            Some(Condition::Start) => {
                self.phase = Phase::Bits {
                    count: 0,
                    shift: 0,
                    header: true,
                };
                self.events.push(Event::Start);
            }
            Some(Condition::Stop) => {
                self.phase = Phase::Idle;
                self.pull_low = false;
                self.events.push(Event::Stop);
            }
            None => {}
        }

        let rising = !prev.scl && now.scl;
        let falling = prev.scl && !now.scl;
        if rising {
            self.phase = match self.phase {
                Phase::Bits {
                    count,
                    shift,
                    header,
                } => {
                    let shift = shift << 1 | u8::from(sda);
                    if count == 7 {
                        Phase::Ninth {
                            value: shift,
                            header,
                        }
                    } else {
                        Phase::Bits {
                            count: count + 1,
                            shift,
                            header,
                        }
                    }
                }
                Phase::Ninth { value, header } => {
                    self.events.push(if header {
                        Event::Header { value, acked: !sda }
                    } else {
                        Event::Data {
                            value,
                            t: sda,
                            parity_ok: sda == (value.count_ones() % 2 == 0),
                        }
                    });
                    Phase::Released
                }
                other => other,
            };
        } else if falling {
            match self.phase {
                Phase::Ninth {
                    value,
                    header: true,
                } => self.pull_low = self.acknowledges(value),
                Phase::Released => {
                    self.pull_low = false;
                    self.phase = Phase::Bits {
                        count: 0,
                        shift: 0,
                        header: false,
                    };
                }
                _ => {}
            }
        }

        self.prev = now;
        now.to_pins()
    }

    /// Returns whether the target ACKs a header with `value`. A busy target NACKs the first
    /// matching header, so the master must retry.
    const fn acknowledges(&mut self, value: u8) -> bool {
        if value != WRITE_HEADER {
            false
        } else if self.busy_nacks > 0 {
            self.busy_nacks -= 1;
            false
        } else {
            true
        }
    }
}

/// Runs the master against the target model. Returns the master's pins_out trace and the
/// bus events seen by the target.
fn simulate() -> (Vec<u8>, Vec<Event>) {
    let mut target = Target::new();
    let trace = run_closed_loop(&program("i3c_write"), CYCLES, |_, pins_out| {
        target.respond(pins_out)
    });
    (trace, target.events)
}

/// Returns the header event of the write transaction, with the ACK result `acked`.
const fn header(acked: bool) -> Event {
    Event::Header {
        value: WRITE_HEADER,
        acked,
    }
}

/// Returns the data event for `value` as a correct master sends it, with parity bit `t` set to
/// make an odd count of ones.
const fn data(value: u8) -> Event {
    Event::Data {
        value,
        t: value.count_ones() % 2 == 0,
        parity_ok: true,
    }
}

#[test]
fn only_sda_and_scl_are_driven() {
    let (trace, _) = simulate();
    assert_only_driven(&trace, SDA | SCL);
}

#[test]
fn sda_changes_with_scl_high_only_for_start_and_stop() {
    let (trace, events) = simulate();
    let seen: Vec<Condition> = events
        .iter()
        .filter_map(|event| match event {
            Event::Start => Some(Condition::Start),
            Event::Stop => Some(Condition::Stop),
            Event::Header { .. } | Event::Data { .. } => None,
        })
        .collect();
    assert_eq!(trace_conditions(&trace), seen);
}

#[test]
fn busy_target_is_retried_after_stop() {
    let (_, events) = simulate();
    let expected = [
        Event::Start,
        header(false),
        Event::Stop,
        Event::Start,
        header(true),
        data(PAYLOAD[0]),
        data(PAYLOAD[1]),
        Event::Stop,
    ];
    assert_eq!(&events[..expected.len()], &expected);
}

#[test]
fn every_complete_transaction_writes_the_payload() {
    let (_, events) = simulate();
    let transaction = [
        Event::Start,
        header(true),
        data(PAYLOAD[0]),
        data(PAYLOAD[1]),
        Event::Stop,
    ];
    let complete: Vec<&[Event]> = events[3..].chunks_exact(transaction.len()).collect();
    assert!(complete.len() >= 3, "only {} transactions", complete.len());
    for (index, events) in complete.iter().enumerate() {
        assert_eq!(events, &transaction, "transaction {index}");
    }
}

#[test]
fn every_data_byte_has_odd_parity_and_both_parity_values_occur() {
    let (_, events) = simulate();
    let parity: Vec<(bool, bool)> = events
        .iter()
        .filter_map(|event| match event {
            Event::Data { t, parity_ok, .. } => Some((*t, *parity_ok)),
            _ => None,
        })
        .collect();
    assert!(parity.iter().all(|&(_, ok)| ok), "bad parity: {parity:?}");
    assert!(parity.contains(&(true, true)) && parity.contains(&(false, true)));
}
