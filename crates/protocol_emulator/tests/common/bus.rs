// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models the open-drain bus lines of the I2C and I3C tests. Pin 0 is SDA and pin 1 is SCL. A
//! line reads low when the master or a target pulls it low, and high otherwise.

pub const SDA: u8 = 0x01;
pub const SCL: u8 = 0x02;

/// Names the two bus conditions. Each is a change of SDA while SCL is high.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Start,
    Stop,
}

/// Holds the levels of the two lines, where `true` is high, so a test compares bus states
/// without bit masks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub scl: bool,
    pub sda: bool,
}

impl Lines {
    /// Holds the lines before the first cycle. The bus is idle, so SCL is low and SDA is released.
    pub const RESET: Lines = Lines {
        scl: false,
        sda: true,
    };

    /// Returns the levels that `pins_out` produces on the bus. A target can only pull SDA low,
    /// because the bus is open-drain, so `sda_pulled_low` overrides the master's release.
    pub const fn from_pins(pins_out: u8, sda_pulled_low: bool) -> Self {
        Self {
            scl: pins_out & SCL != 0,
            sda: pins_out & SDA != 0 && !sda_pulled_low,
        }
    }

    /// Returns the pins_in byte that shows these levels to the CPU, using the same pin layout that
    /// `from_pins` reads.
    pub fn to_pins(self) -> u8 {
        u8::from(self.sda) | u8::from(self.scl) << 1
    }

    /// Returns the START or STOP that the move to `next` makes. SCL must be high on both sides,
    /// because the bus protocol defines only SDA changes made while SCL is high as conditions.
    pub const fn condition_to(self, next: Lines) -> Option<Condition> {
        if !(self.scl && next.scl) || self.sda == next.sda {
            None
        } else if next.sda {
            Some(Condition::Stop)
        } else {
            Some(Condition::Start)
        }
    }
}

/// Returns the START and STOP conditions in a trace of pins_out, in order, so a test checks the
/// framing of a transaction without decoding each bit.
pub fn trace_conditions(trace: &[u8]) -> Vec<Condition> {
    trace
        .windows(2)
        .filter_map(|pair| {
            Lines::from_pins(pair[0], false).condition_to(Lines::from_pins(pair[1], false))
        })
        .collect()
}
