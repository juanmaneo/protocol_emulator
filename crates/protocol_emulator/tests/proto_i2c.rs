// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the cycle-accurate behaviour of the I2C master in `examples/i2c_write.asm`.
//!
//! An EEPROM model sits on the open-drain bus. The bus is wired-AND: a line reads low
//! if the master or the device pulls it low. The device recognises START and STOP,
//! receives bytes and pulls SDA low to acknowledge. It NACKs the first address it sees,
//! as a device does while it is busy, so the master must send STOP and retry.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use testkit::bus::{Condition, Lines, SCL, SDA, trace_conditions};
use testkit::{assert_only_driven, program, run_closed_loop};

/// Holds the address byte that starts a write to device 0x50, with R/W = 0 in bit 0.
const WRITE_ADDRESS: u8 = 0x50 << 1;
/// Counts the address bytes the device NACKs before it accepts one, as a busy device does.
const BUSY_NACKS: u32 = 1;
/// Holds the data bytes that the master writes after the address in each transaction.
const PAYLOAD: [u8; 2] = [0x10, 0xAB];
/// Holds the cycle budget, which is long enough for the busy attempt and several complete
/// transactions.
const CYCLES: usize = 3000;

/// Describes what the device saw on the bus: a START, a STOP, or a byte with its ACK result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Start,
    Stop,
    Byte { value: u8, acked: bool },
}

/// Tracks where the device is within a byte: idle, receiving bits, or handling the ACK bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Receiving,
    /// Waits for SCL to fall, because SDA may change for the ACK only while SCL is low.
    AckLow,
    /// Holds the ACK bit on the bus, which the master samples while SCL is high.
    AckHigh,
}

/// Models an EEPROM that decodes START, STOP, bytes and ACK from the bus lines it sees.
struct Eeprom {
    phase: Phase,
    count: u8,
    shift: u8,
    /// Holds whether the next byte after START is the address byte.
    addressed: bool,
    /// Holds whether the device has accepted its address in this transaction, so it ACKs data.
    selected: bool,
    busy_nacks: u32,
    ack: bool,
    pull_low: bool,
    prev: Lines,
    events: Vec<Event>,
}

impl Eeprom {
    /// Returns an idle EEPROM with BUSY_NACKS matching addresses still to refuse.
    const fn new() -> Self {
        Self {
            phase: Phase::Idle,
            count: 0,
            shift: 0,
            addressed: false,
            selected: false,
            busy_nacks: BUSY_NACKS,
            ack: false,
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
                self.phase = Phase::Receiving;
                self.count = 0;
                self.shift = 0;
                self.addressed = true;
                self.selected = false;
                self.events.push(Event::Start);
            }
            Some(Condition::Stop) => {
                self.phase = Phase::Idle;
                self.pull_low = false;
                self.events.push(Event::Stop);
            }
            None => {}
        }

        if !prev.scl && now.scl {
            if self.phase == Phase::Receiving {
                self.shift = self.shift << 1 | u8::from(sda);
                self.count += 1;
                if self.count == 8 {
                    self.finish_byte();
                }
            }
        } else if prev.scl && !now.scl {
            match self.phase {
                Phase::AckLow => {
                    self.pull_low = self.ack;
                    self.phase = Phase::AckHigh;
                }
                Phase::AckHigh => {
                    self.pull_low = false;
                    self.phase = Phase::Receiving;
                    self.count = 0;
                    self.shift = 0;
                }
                Phase::Idle | Phase::Receiving => {}
            }
        }

        self.prev = now;
        now.to_pins()
    }

    /// Decides the ACK for the byte just received, then records the byte as a bus event.
    fn finish_byte(&mut self) {
        let value = self.shift;
        let acked = if self.addressed {
            self.addressed = false;
            if value != WRITE_ADDRESS {
                false
            } else if self.busy_nacks > 0 {
                self.busy_nacks -= 1;
                false
            } else {
                self.selected = true;
                true
            }
        } else {
            self.selected
        };
        self.ack = acked;
        self.phase = Phase::AckLow;
        self.events.push(Event::Byte { value, acked });
    }
}

/// Runs the master against the EEPROM model. Returns the master's pins_out trace and
/// the bus events seen by the device.
fn simulate() -> (Vec<u8>, Vec<Event>) {
    let mut eeprom = Eeprom::new();
    let trace = run_closed_loop(&program("i2c_write"), CYCLES, |_, pins_out| {
        eeprom.respond(pins_out)
    });
    (trace, eeprom.events)
}

/// Returns a byte that the device ACKs, which is what a successful transaction produces.
const fn byte(value: u8) -> Event {
    Event::Byte { value, acked: true }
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
            Event::Byte { .. } => None,
        })
        .collect();
    assert_eq!(trace_conditions(&trace), seen);
}

#[test]
fn busy_device_is_retried_after_stop() {
    let (_, events) = simulate();
    let expected = [
        Event::Start,
        Event::Byte {
            value: WRITE_ADDRESS,
            acked: false,
        },
        Event::Stop,
        Event::Start,
        byte(WRITE_ADDRESS),
        byte(PAYLOAD[0]),
        byte(PAYLOAD[1]),
        Event::Stop,
    ];
    assert_eq!(&events[..expected.len()], &expected);
}

#[test]
fn every_complete_transaction_writes_the_payload() {
    let (_, events) = simulate();
    let transaction = [
        Event::Start,
        byte(WRITE_ADDRESS),
        byte(PAYLOAD[0]),
        byte(PAYLOAD[1]),
        Event::Stop,
    ];
    let complete: Vec<&[Event]> = events[3..].chunks_exact(transaction.len()).collect();
    assert!(complete.len() >= 3, "only {} transactions", complete.len());
    for (index, events) in complete.iter().enumerate() {
        assert_eq!(events, &transaction, "transaction {index}");
    }
}

#[test]
fn bytes_are_sent_msb_first() {
    let (_, events) = simulate();
    let values: Vec<u8> = events
        .iter()
        .filter_map(|event| match event {
            Event::Byte { value, .. } => Some(*value),
            _ => None,
        })
        .collect();
    assert_eq!(values[0], WRITE_ADDRESS);
    assert_eq!(&values[1..4], &[WRITE_ADDRESS, PAYLOAD[0], PAYLOAD[1]]);
}
