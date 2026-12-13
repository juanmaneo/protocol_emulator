// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the cycle-accurate behaviour of the Camera Link base configuration serializer.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use testkit::{assert_only_driven, assert_repeats, program, run_closed_loop};

const LANES: usize = 4;
const LANE_BITS: usize = 7;
const SLOTS: usize = 7;
const SLOT_CYCLES: usize = 6;
const PERIOD: usize = SLOTS * SLOT_CYCLES;
/// Holds the cycle (1-based) where slot 0 starts. Earlier cycles are start-up, while the pins
/// are still zero.
const FIRST_SLOT_CYCLE: usize = 6;
const PERIODS: usize = 6;
const WORD: u32 = 0x96CD555;
const CLOCK: [u8; SLOTS] = [1, 1, 1, 1, 0, 0, 0];

/// Returns the pins_out value that slot `slot` must drive: the clock on pin 4 and lane `L` on
/// pin `L`.
fn expected_pins(slot: usize) -> u8 {
    (0..LANES).fold(CLOCK[slot] << 4, |pins, lane| {
        let bit = (WORD >> (LANE_BITS * lane + slot)) & 1;
        pins | ((bit as u8) << lane)
    })
}

/// Returns pins_out after each cycle of `PERIODS` periods. Entry `i` is cycle `i + 1`, so an index
/// matches the cycle numbers that the assertions quote.
fn pins_trace() -> Vec<u8> {
    run_closed_loop(
        &program("camera_link"),
        FIRST_SLOT_CYCLE - 1 + PERIODS * PERIOD,
        |_, _| 0,
    )
}

/// Returns the value of each slot, sampled at its first cycle. Panics if the pins change inside
/// a slot's window of `SLOT_CYCLES` cycles, because the slot then has no single value.
fn slot_values(trace: &[u8]) -> Vec<u8> {
    (0..PERIODS * SLOTS)
        .map(|slot| {
            let start = FIRST_SLOT_CYCLE - 1 + slot * SLOT_CYCLES;
            let window = &trace[start..start + SLOT_CYCLES];
            assert!(
                window.iter().all(|&pins| pins == window[0]),
                "slot {slot} changes inside its window: {window:02X?}"
            );
            window[0]
        })
        .collect()
}

#[test]
fn clock_lane_follows_1111000_in_every_period() {
    let values = slot_values(&pins_trace());
    for (index, &pins) in values.iter().enumerate() {
        assert_eq!(
            (pins >> 4) & 1,
            CLOCK[index % SLOTS],
            "clock in slot {index}"
        );
    }
}

#[test]
fn each_lane_reconstructs_its_seven_bits_in_every_period() {
    let values = slot_values(&pins_trace());
    for period in values.chunks(SLOTS) {
        for lane in 0..LANES {
            let bits = period.iter().enumerate().fold(0u32, |bits, (slot, &pins)| {
                bits | (u32::from((pins >> lane) & 1) << slot)
            });
            assert_eq!(bits, (WORD >> (LANE_BITS * lane)) & 0x7F, "lane {lane}");
        }
    }
}

#[test]
fn every_slot_holds_its_value_for_exactly_b_cycles() {
    let values = slot_values(&pins_trace());
    for (index, &pins) in values.iter().enumerate() {
        assert_eq!(pins, expected_pins(index % SLOTS), "slot {index}");
    }
}

#[test]
fn period_is_7b_and_boundaries_fall_on_multiples_of_b() {
    assert!(
        (0..SLOTS).all(|slot| expected_pins(slot) != expected_pins((slot + 1) % SLOTS)),
        "adjacent slots must differ, or a boundary cannot be seen"
    );
    let trace = pins_trace();
    let mut previous = 0;
    for (index, &pins) in trace.iter().enumerate() {
        if pins != previous {
            let cycle = index + 1;
            assert_eq!(cycle % SLOT_CYCLES, 0, "pins change at cycle {cycle}");
        }
        previous = pins;
    }
    assert_repeats(&trace, FIRST_SLOT_CYCLE, PERIOD);
}

#[test]
fn bits_5_to_7_stay_zero() {
    assert_only_driven(&pins_trace(), 0x1F);
}
