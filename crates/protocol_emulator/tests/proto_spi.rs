// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the cycle-accurate behaviour of the SPI master in `examples/spi_master.asm` (mode 0,
//! 8-bit frames, MSB first).
//!
//! A slave model drives MISO on the falling edge of SCK, and the trace is then decoded
//! the way a logic analyser would decode it: a frame is a run of CS# low, and each
//! rising edge of SCK samples MOSI.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use testkit::{assert_only_driven, program, run_closed_loop};

const MOSI: u8 = 0x01;
const SCK: u8 = 0x02;
const CS_N: u8 = 0x04;
const MISO: u8 = 0x80;

/// Holds the emulator cycles in one SPI bit, which the bit-timing test checks exactly.
const BIT: usize = 23;
/// Holds the cycles in each bit that SCK spends high, so the test checks the clock duty cycle.
const SCK_HIGH: usize = 10;
/// Holds the bits in one frame, which the master sends as one byte.
const FRAME_BITS: usize = 8;
/// Holds the cycles before the first OUT reaches MEM. Until then pins_out is 0, so CS# reads as
/// low and would look like a frame, which is why the trace leaves these cycles out.
const RESET_CYCLES: usize = 6;
/// Holds the bytes that the slave returns, one per frame, so each frame carries a different value.
const REPLIES: [u8; 4] = [0x96, 0x5B, 0xE1, 0x3C];
/// Holds the MOSI bytes that the master must send. It echoes the byte it received in the previous
/// frame, so frame 0 sends 0x00.
const EXPECTED_MOSI: [u8; 4] = [0x00, 0x96, 0x5B, 0xE1];
/// Holds the length of the run, which covers the four frames above with spare cycles so the last
/// frame ends inside the trace.
const CYCLES: usize = 1000;

/// Models the SPI slave. It sets the next MISO bit on each falling edge of SCK, and the first bit
/// when CS# falls, because mode 0 samples MISO on the rising edge.
struct Slave {
    frame: usize,
    bit: usize,
    prev: u8,
    miso: u8,
}

impl Slave {
    /// Returns a slave that has seen no frame. CS# starts high, so the first frame starts from
    /// an idle bus.
    const fn new() -> Self {
        Self {
            frame: 0,
            bit: 0,
            prev: CS_N,
            miso: 0,
        }
    }

    /// Returns the MISO level for the current bit of the reply, most significant bit first.
    const fn reply_bit(&self) -> u8 {
        let byte = REPLIES[self.frame % REPLIES.len()];
        if (byte >> (7 - self.bit)) & 1 == 1 {
            MISO
        } else {
            0
        }
    }

    /// Returns pins_in for the next cycle, given the pins_out of the cycle that just ran.
    const fn respond(&mut self, pins_out: u8) -> u8 {
        let selected = pins_out & CS_N == 0;
        let was_selected = self.prev & CS_N == 0;
        let sck_fell = self.prev & SCK != 0 && pins_out & SCK == 0;
        if selected && !was_selected {
            self.bit = 0;
            self.miso = self.reply_bit();
        } else if selected && sck_fell {
            self.bit += 1;
            if self.bit < FRAME_BITS {
                self.miso = self.reply_bit();
            }
        } else if !selected && was_selected {
            self.frame += 1;
        }
        self.prev = pins_out;
        self.miso
    }
}

/// Returns pins_out after each cycle, with the reset cycles removed, so decoding starts when CS#
/// is valid.
fn pins_trace() -> Vec<u8> {
    let mut slave = Slave::new();
    let mut trace = run_closed_loop(&program("spi_master"), CYCLES, |cycle, pins_out| {
        if cycle <= RESET_CYCLES {
            0
        } else {
            slave.respond(pins_out)
        }
    });
    trace.drain(..RESET_CYCLES);
    trace
}

/// Returns the MOSI bits sampled on each rising edge of SCK, one list per frame. A frame is
/// closed when CS# goes high again, so an unfinished frame at the end is left out.
fn decode_frames(trace: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut bits: Vec<u8> = Vec::new();
    let mut prev = CS_N;
    for &pins in trace {
        let selected = pins & CS_N == 0;
        let was_selected = prev & CS_N == 0;
        if selected && !was_selected {
            bits.clear();
        } else if !selected && was_selected {
            frames.push(bits.clone());
        }
        if selected && prev & SCK == 0 && pins & SCK != 0 {
            bits.push(pins & MOSI);
        }
        prev = pins;
    }
    frames
}

/// Returns the byte that `bits` spell, most significant bit first.
fn byte(bits: &[u8]) -> u8 {
    bits.iter().fold(0, |byte, &bit| byte << 1 | bit)
}

/// Returns the trace indices (0-based) where SCK rises, which mark the bit samples.
fn sck_rises(trace: &[u8]) -> Vec<usize> {
    (1..trace.len())
        .filter(|&i| trace[i - 1] & SCK == 0 && trace[i] & SCK != 0)
        .collect()
}

#[test]
fn every_frame_sends_eight_bits() {
    let frames = decode_frames(&pins_trace());
    assert!(
        frames.len() >= EXPECTED_MOSI.len(),
        "only {} frames",
        frames.len()
    );
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(
            frame.len(),
            FRAME_BITS,
            "frame {index} has {} SCK edges",
            frame.len()
        );
    }
}

#[test]
fn mosi_echoes_the_previous_slave_reply() {
    let frames = decode_frames(&pins_trace());
    for (index, expected) in EXPECTED_MOSI.iter().enumerate() {
        assert_eq!(byte(&frames[index]), *expected, "frame {index}");
    }
}

#[test]
fn sck_idles_low_and_cs_idles_high() {
    for (index, &pins) in pins_trace().iter().enumerate() {
        if pins & CS_N != 0 {
            assert_eq!(
                pins & SCK,
                0,
                "SCK high while CS# is high at trace index {index}"
            );
        }
    }
}

#[test]
fn mosi_changes_only_while_sck_is_low() {
    let trace = pins_trace();
    for index in 1..trace.len() {
        let (before, now) = (trace[index - 1], trace[index]);
        if now & SCK != 0 && before & SCK != 0 {
            assert_eq!(
                before & MOSI,
                now & MOSI,
                "MOSI moves while SCK is high at trace index {index}"
            );
        }
    }
}

#[test]
fn each_bit_is_twenty_three_cycles_with_sck_high_for_ten() {
    let trace = pins_trace();
    let rises = sck_rises(&trace);
    for frame in rises.chunks(FRAME_BITS) {
        for pair in frame.windows(2) {
            assert_eq!(
                pair[1] - pair[0],
                BIT,
                "bit starting at trace index {}",
                pair[0]
            );
        }
    }
    for &rise in rises.iter().filter(|&&rise| rise + BIT <= trace.len()) {
        let high = trace[rise..rise + BIT]
            .iter()
            .filter(|&&pins| pins & SCK != 0)
            .count();
        assert_eq!(high, SCK_HIGH, "bit starting at trace index {rise}");
    }
}

#[test]
fn only_mosi_sck_and_cs_are_driven() {
    assert_only_driven(&pins_trace(), MOSI | SCK | CS_N);
}
