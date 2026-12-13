// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the cycle-accurate behaviour of `examples/rs232_echo.asm`. A frame sent on RXD
//! (pin 0) must come back on TXD (pin 0) with the same byte and the same bit period.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use testkit::{
    BIT, FRAME, assert_bit_period_is_exact, assert_only_driven, decode_8n1, program,
    run_closed_loop,
};

/// Holds the spacing between frame starts. The three idle frames after each frame leave room for
/// its echo before the next byte arrives.
const SPACING: usize = 4 * FRAME;
const FIRST_START: usize = 100;
const BYTES: [u8; 6] = [0x00, 0xFF, 0x55, 0xA5, 0x80, 0x01];

/// Returns the ten slots of the 8N1 frame for `byte`, so `rxd` can index one slot by its number.
/// The order is start bit, eight data bits least significant first, then stop bit.
fn frame_bits(byte: u8) -> [u8; 10] {
    let mut bits = [1; 10];
    bits[0] = 0;
    for (i, bit) in bits[1..9].iter_mut().enumerate() {
        *bit = (byte >> i) & 1;
    }
    bits
}

/// Returns the first cycle (1-based) of frame `index` on RXD, which is the cycle of its start bit.
const fn frame_start(index: usize) -> usize {
    FIRST_START + index * SPACING
}

/// Returns the level of RXD in `cycle` when `bytes` are sent one frame per `SPACING`. With
/// `glitch`, the first and last three cycles of every data bit are inverted, so the receiver must
/// sample near the centre of each bit.
fn rxd(bytes: &[u8], glitch: bool, cycle: usize) -> u8 {
    let Some(offset) = cycle.checked_sub(FIRST_START) else {
        return 1;
    };
    let (index, within) = (offset / SPACING, offset % SPACING);
    if index >= bytes.len() || within >= FRAME {
        return 1;
    }
    let (slot, phase) = (within / BIT, within % BIT);
    let level = frame_bits(bytes[index])[slot];
    let inverted = glitch && (1..=8).contains(&slot) && !(3..BIT - 3).contains(&phase);
    level ^ u8::from(inverted)
}

/// Runs the echo program while `bytes` arrive on RXD. Returns pins_out after each
/// cycle. Input pins other than RXD follow `noise`.
fn run(bytes: &[u8], glitch: bool, noise: u8) -> Vec<u8> {
    let words = program("rs232_echo");
    let trace = run_closed_loop(&words, frame_start(bytes.len()), |n, _| {
        (noise & !1) | rxd(bytes, glitch, n + 1)
    });
    assert_only_driven(&trace, 0x01);
    trace
}

/// Returns the level of TXD in `cycle` (1-based). The trace is zero-based, so this hides the
/// offset that the 1-based cycle numbers would otherwise need.
const fn txd(trace: &[u8], cycle: usize) -> u8 {
    trace[cycle - 1]
}

/// Returns the first cycle of the echo frame. Its start edge must come after the sent stop bit
/// ends and within one frame time after that, so the search skips the frame that was sent.
fn echo_start(trace: &[u8], sent_start: usize) -> usize {
    (sent_start + FRAME..=sent_start + 2 * FRAME)
        .find(|&c| txd(trace, c - 1) == 1 && txd(trace, c) == 0)
        .expect("no echo start bit within one frame time after the sent stop bit")
}

/// Sends every test byte and checks that each one is echoed unchanged.
fn assert_echoes(noise: u8, glitch: bool) {
    let trace = run(&BYTES, glitch, noise);
    for (i, &byte) in BYTES.iter().enumerate() {
        let echo = echo_start(&trace, frame_start(i));
        let decoded = decode_8n1(&trace, echo, BIT).expect("echo is a valid 8N1 frame");
        assert_eq!(decoded, byte, "frame {i}");
    }
}

#[test]
fn echoes_each_test_byte() {
    assert_echoes(0, false);
}

#[test]
fn samples_each_bit_at_its_centre() {
    assert_echoes(0, true);
}

#[test]
fn other_input_pins_are_ignored() {
    assert_echoes(0xFE, false);
}

#[test]
fn bit_period_off_by_one_fails_to_decode() {
    let trace = run(&BYTES, false, 0);
    for (i, &byte) in BYTES.iter().enumerate() {
        assert_bit_period_is_exact(&trace, echo_start(&trace, frame_start(i)), byte, i);
    }
}
