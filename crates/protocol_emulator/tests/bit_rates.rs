// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Pins the cycles per bit that `docs/rate_ceiling.md` reports for the bit-banging examples,
//! and checks that they do not depend on the datapath width: 2, 4 and 8 slices give the same
//! pins_out trace.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::cpu::Cpu;
use testkit::program;

/// Holds the cycle budget: several frames of every example.
const CYCLES: usize = 2000;

/// Returns pins_out after each cycle with all input pins held low. Low inputs make the I2C
/// device ACK every byte and keep the SPI MISO byte at zero, so the waveform never stalls.
fn trace<const SLICES: usize>(name: &str) -> Vec<u8> {
    let mut cpu = Cpu::<SLICES>::new();
    cpu.load(&program(name))
        .expect("program fits instruction memory");
    (0..CYCLES)
        .map(|_| {
            cpu.step().expect("no trap expected");
            cpu.pins_out()
        })
        .collect()
}

/// Returns the trace at 2 slices after checking that 4 and 8 slices give the same one.
fn width_independent_trace(name: &str) -> Vec<u8> {
    let narrow = trace::<2>(name);
    assert_eq!(
        narrow,
        trace::<4>(name),
        "{name}: 16-bit trace differs from 8-bit"
    );
    assert_eq!(
        narrow,
        trace::<8>(name),
        "{name}: 32-bit trace differs from 8-bit"
    );
    narrow
}

/// Returns the cycle indexes where `mask` of pins_out goes from all zero to non-zero.
fn rising_edges(trace: &[u8], mask: u8) -> Vec<usize> {
    trace
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] & mask == 0 && pair[1] & mask != 0)
        .map(|(index, _)| index + 1)
        .collect()
}

/// Returns the cycle indexes where any bit of `mask` changes.
fn transitions(trace: &[u8], mask: u8) -> Vec<usize> {
    trace
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| (pair[0] ^ pair[1]) & mask != 0)
        .map(|(index, _)| index + 1)
        .collect()
}

/// Asserts that most gaps between `edges` are `period`, the clock of a data bit. Frame gaps and
/// the I2C ACK slot are the exceptions.
fn assert_clock_period(name: &str, edges: &[usize], period: usize) {
    let gaps: Vec<usize> = edges.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps.len() > 16, "{name}: too few clock edges");

    let at_period = gaps.iter().filter(|&&gap| gap == period).count();
    assert!(
        2 * at_period > gaps.len(),
        "{name}: {period} is not the usual clock period"
    );
}

/// Asserts that every line change lands on the bit grid that starts at the first change, and
/// that some bits last exactly one `period`.
fn assert_bit_grid(name: &str, changes: &[usize], period: usize) {
    let first = *changes.first().expect("the line changes");
    for &change in changes {
        assert_eq!(
            (change - first) % period,
            0,
            "{name}: change at cycle {change} is off the grid"
        );
    }
    let shortest = changes.windows(2).map(|pair| pair[1] - pair[0]).min();
    assert_eq!(shortest, Some(period), "{name}: shortest bit");
}

#[test]
fn uart_bit_is_sixteen_cycles_at_every_width() {
    assert_bit_grid(
        "uart_tx",
        &transitions(&width_independent_trace("uart_tx"), 0x01),
        16,
    );
}

#[test]
fn spi_bit_is_twenty_three_cycles_at_every_width() {
    let edges = rising_edges(&width_independent_trace("spi_master"), 0x02);
    assert_clock_period("spi_master", &edges, 23);
}

#[test]
fn i2c_bit_is_nineteen_cycles_at_every_width() {
    let edges = rising_edges(&width_independent_trace("i2c_write"), 0x02);
    assert_clock_period("i2c_write", &edges, 19);
}

#[test]
fn usb_full_speed_bit_is_eight_cycles_at_every_width() {
    let trace = width_independent_trace("usb_fs_ack");
    assert_bit_grid("usb_fs_ack", &transitions(&trace, 0x03), 8);
}

#[test]
fn usb_low_speed_bit_is_sixty_four_cycles_at_every_width() {
    let trace = width_independent_trace("usb_ls");
    assert_bit_grid("usb_ls", &transitions(&trace, 0x03), 64);
}
