// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the cycle-accurate behaviour of `examples/uart_tx.asm`. The transmitter sends "Hi"
//! as 8N1 frames on TXD (pin 0), back to back, and repeats the pair forever.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use testkit::{
    BIT, FRAME, assert_bit_period_is_exact, assert_only_driven, assert_repeats, decode_8n1,
    program, run_closed_loop,
};

/// The loop body is two frames, so the trace repeats after this many cycles.
const PERIOD: usize = 2 * FRAME;
/// Holds the cycle (1-based) where the idle level first appears on TXD. An instruction reaches
/// MEM three cycles after it is fetched, so the first `out` (the third instruction) changes the
/// line on cycle 6.
const IDLE_START: usize = 6;
/// Holds the cycle (1-based) where the first start bit begins, one bit time after the idle level,
/// so the line is idle for a full bit before the first frame.
const FIRST_START: usize = IDLE_START + BIT;
const MESSAGE: &[u8; 2] = b"Hi";
const FRAMES: usize = 10;

/// Returns the first cycle (1-based) of frame `index`, so each check starts on a frame edge.
const fn frame_start(index: usize) -> usize {
    FIRST_START + index * FRAME
}

/// Returns pins_out after each cycle. Entry `i` is cycle `i + 1`. The trace runs one frame
/// past the last frame checked, so that off-by-one decodes stay in range.
fn trace() -> Vec<u8> {
    run_closed_loop(&program("uart_tx"), frame_start(FRAMES + 1), |_, _| 0)
}

#[test]
fn only_txd_is_driven() {
    assert_only_driven(&trace(), 0x01);
}

#[test]
fn line_is_high_for_one_bit_before_the_first_start_bit() {
    let trace = trace();
    for cycle in IDLE_START..FIRST_START {
        assert_eq!(trace[cycle - 1], 1, "idle low at cycle {cycle}");
    }
}

#[test]
fn sends_hi_then_hi_again() {
    let trace = trace();
    for index in 0..FRAMES {
        let byte = decode_8n1(&trace, frame_start(index), BIT).expect("valid 8N1 frame");
        assert_eq!(byte, MESSAGE[index % MESSAGE.len()], "frame {index}");
    }
}

#[test]
fn bit_period_off_by_one_fails_to_decode() {
    let trace = trace();
    for index in 0..FRAMES {
        let byte = MESSAGE[index % MESSAGE.len()];
        assert_bit_period_is_exact(&trace, frame_start(index), byte, index);
    }
}

#[test]
fn the_pair_repeats_every_two_frames() {
    assert_repeats(&trace(), FIRST_START, PERIOD);
}
