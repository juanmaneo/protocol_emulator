// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Cycle-accurate checks for the logic-level USB4 sideband symbol examples.
//! Symbol framing and bit order follow USB4 Specification v2.0 (November 2025),
//! Section 4.1.1.1 and Figure 4-2. These are not transaction-level or electrical
//! compliance tests; see docs/usb4_sideband.md for citation and local stimulus choices.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::cpu::Cpu;
use testkit::program;

const BIT_CYCLES: usize = 96;
const SYMBOL_CYCLES: usize = 10 * BIT_CYCLES;
const TX_IDLE_START: usize = 7;
const TX_FIRST_START: usize = 103;
const ROUND_TRIP_CYCLES: usize = TX_FIRST_START + SYMBOL_CYCLES + 32;
const RX_INITIAL_OUT_CYCLE: usize = 6;
const RX_MARKER_OFFSET: usize = 916;

/// Runs a public CPU model and returns its pin trace and every OUT event as (cycle, value).
fn run_cpu<const SLICES: usize>(
    words: &[u16],
    cycles: usize,
    mut input: impl FnMut(usize) -> u8,
) -> (Vec<u8>, Vec<(usize, u8)>) {
    let mut cpu = Cpu::<SLICES>::new();
    cpu.load(words)
        .expect("the example should fit the 64-word IMEM");
    let mut trace = Vec::with_capacity(cycles);
    let mut events = Vec::new();
    for cycle in 1..=cycles {
        cpu.set_pins_in(input(cycle));
        cpu.step().unwrap_or_else(|error| {
            panic!("the example should execute without trapping at cycle {cycle}: {error}")
        });
        trace.push(cpu.pins_out());
        if let Some(value) = cpu.last_out() {
            events.push((cycle, value));
        }
    }
    (trace, events)
}

/// Changes only the payload immediate in the TX image; all waveform instructions stay intact.
fn tx_words(base: &[u16], byte: u8) -> Vec<u16> {
    let mut words = base.to_vec();
    assert_eq!(
        words.len(),
        20,
        "TX should retain its audited 20-word image"
    );
    assert_eq!(
        words[2] & 0xff00,
        0xca00,
        "TX word 2 should be the payload LDI r5 instruction"
    );
    words[2] = (words[2] & 0xff00) | u16::from(byte);
    words
}

/// Finds the first high-to-low transition, which should be the first TX start bit.
fn first_tx_start(trace: &[u8]) -> usize {
    trace
        .windows(2)
        .position(|pair| pair[0] & 1 != 0 && pair[1] & 1 == 0)
        .map(|index| index + 2)
        .expect("TX should drive idle high and then a low start bit")
}

/// Returns the required initial clear and marker/data/clear sequence for each valid symbol.
fn expected_events(symbols: &[(usize, u8)]) -> Vec<(usize, u8)> {
    let mut events = vec![(RX_INITIAL_OUT_CYCLE, 0)];
    for &(start, byte) in symbols {
        events.extend([
            (start + RX_MARKER_OFFSET, 0x01),
            (start + RX_MARKER_OFFSET + 1, byte),
            (start + RX_MARKER_OFFSET + 2, 0x00),
        ]);
    }
    events
}

/// Runs one actual TX waveform into RX, including TX's inherent reset-low prefix.
fn assert_round_trip<const SLICES: usize>(base_tx: &[u16], rx: &[u16], byte: u8) {
    let tx = tx_words(base_tx, byte);
    let (tx_trace, _) = run_cpu::<SLICES>(&tx, ROUND_TRIP_CYCLES, |_| 0);
    let start = first_tx_start(&tx_trace);
    assert_eq!(
        start,
        TX_FIRST_START,
        "TX should start at cycle {TX_FIRST_START} after one idle-high bit for byte {byte:#04X} at {} slices",
        4 * SLICES
    );

    let (_, events) = run_cpu::<SLICES>(rx, ROUND_TRIP_CYCLES, |cycle| tx_trace[cycle - 1] & 1);
    assert_eq!(
        events,
        expected_events(&[(start, byte)]),
        "TX->RX should round-trip byte {byte:#04X} at {} slices, with one valid marker, one data pulse and one clear; RX should ignore TX's reset-low prefix until idle high",
        4 * SLICES
    );
}

/// Appends one 96-cycle logic level. Upper input pins stay high to prove they are ignored.
fn push_level(slots: &mut Vec<u8>, high: bool) {
    let pins = if high { 0xff } else { 0xfe };
    slots.extend([pins; BIT_CYCLES]);
}

/// Appends a start bit, eight bit-0-through-bit-7 payload bits and the requested stop level.
fn push_symbol(slots: &mut Vec<u8>, byte: u8, stop_high: bool) {
    push_level(slots, false);
    for shift in 0..8 {
        push_level(slots, byte & (1_u8 << shift) != 0);
    }
    push_level(slots, stop_high);
}

#[test]
fn all_256_bytes_round_trip_at_two_four_and_eight_slices() {
    let tx = program("usb4_sb_tx");
    let rx = program("usb4_sb_rx");
    assert!(tx.len() <= 64, "TX should fit the 64-word IMEM");
    assert!(rx.len() <= 64, "RX should fit the 64-word IMEM");
    for byte in 0..=u8::MAX {
        assert_round_trip::<2>(&tx, &rx, byte);
        assert_round_trip::<4>(&tx, &rx, byte);
        assert_round_trip::<8>(&tx, &rx, byte);
    }
}

#[test]
fn tx_and_rx_use_lsb_first_order_and_exact_bit_slots() {
    const BYTE: u8 = 0x96;
    let tx = tx_words(&program("usb4_sb_tx"), BYTE);
    let (trace, _) = run_cpu::<2>(&tx, TX_FIRST_START + SYMBOL_CYCLES + BIT_CYCLES, |_| 0);
    assert_eq!(
        first_tx_start(&trace),
        TX_FIRST_START,
        "TX should provide one full idle-high bit before its first start bit"
    );
    for cycle in TX_IDLE_START..TX_FIRST_START {
        assert_eq!(
            trace[cycle - 1] & 1,
            1,
            "TX should be idle high before the first symbol at cycle {cycle}"
        );
    }
    for cycle in TX_FIRST_START..TX_FIRST_START + BIT_CYCLES {
        assert_eq!(
            trace[cycle - 1] & 1,
            0,
            "TX should hold its start bit low for all 96 cycles at cycle {cycle}"
        );
    }
    for shift in 0..8 {
        let expected = (BYTE >> shift) & 1;
        let slot_start = TX_FIRST_START + (shift + 1) * BIT_CYCLES;
        for cycle in slot_start..slot_start + BIT_CYCLES {
            assert_eq!(
                trace[cycle - 1] & 1,
                expected,
                "TX should send 0x96 LSB first: data bit {shift} should stay {expected} for 96 cycles, including cycle {cycle}"
            );
        }
    }
    let stop_start = TX_FIRST_START + 9 * BIT_CYCLES;
    for cycle in stop_start..stop_start + BIT_CYCLES {
        assert_eq!(
            trace[cycle - 1] & 1,
            1,
            "TX should hold the stop/idle-high level for all 96 cycles at cycle {cycle}"
        );
    }

    let rx = program("usb4_sb_rx");
    let (_, events) = run_cpu::<2>(&rx, ROUND_TRIP_CYCLES, |cycle| trace[cycle - 1] & 1);
    assert_eq!(
        events,
        expected_events(&[(TX_FIRST_START, BYTE)]),
        "RX should assemble the actual LSB-first TX waveform as 0x96, not its bit reverse"
    );
}

#[test]
fn rx_ignores_idle_high_between_symbols_and_makes_zero_observable() {
    let mut slots = vec![0xff; 2 * BIT_CYCLES];
    let first_start = slots.len() + 1;
    push_symbol(&mut slots, 0x00, true);
    slots.extend([0xff; 2 * BIT_CYCLES]);
    let second_start = slots.len() + 1;
    push_symbol(&mut slots, 0xa5, true);
    slots.extend([0xff; 2 * BIT_CYCLES]);

    let rx = program("usb4_sb_rx");
    let (trace, events) = run_cpu::<2>(&rx, slots.len(), |cycle| slots[cycle - 1]);
    assert_eq!(
        events,
        expected_events(&[(first_start, 0x00), (second_start, 0xa5)]),
        "RX should ignore idle-high gaps, emit no false symbols, and mark both 0x00 and 0xA5 as valid"
    );
    let zero_marker = first_start + RX_MARKER_OFFSET;
    assert_eq!(
        trace[zero_marker - 2],
        0,
        "RX should be idle low before the zero-byte marker"
    );
    assert_eq!(
        trace[zero_marker - 1],
        1,
        "A received zero byte should still produce a high valid-marker pin pulse"
    );
    assert_eq!(
        trace[zero_marker], 0,
        "The zero data phase should return pins_out low"
    );
    assert_eq!(
        trace[zero_marker + 1],
        0,
        "RX should return to idle low after the zero-byte result"
    );
}

#[test]
fn rx_rejects_a_bad_stop_bit_without_retriggering() {
    let mut slots = vec![0xff; 2 * BIT_CYCLES];
    let bad_start = slots.len() + 1;
    push_symbol(&mut slots, 0x3c, false);
    slots.extend([0xff; 2 * BIT_CYCLES]);
    let good_start = slots.len() + 1;
    push_symbol(&mut slots, 0xa5, true);
    slots.extend([0xff; 2 * BIT_CYCLES]);

    let rx = program("usb4_sb_rx");
    let (_, events) = run_cpu::<2>(&rx, slots.len(), |cycle| slots[cycle - 1]);
    assert_eq!(
        events,
        expected_events(&[(good_start, 0xa5)]),
        "RX should reject the symbol beginning at cycle {bad_start} because its stop bit is low, wait for idle high, and accept only the later valid 0xA5 symbol"
    );
}
