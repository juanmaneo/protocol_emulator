// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the CPU-driven pixel stream from `fpga/oled_fill.asm`. The Arty-specific SSD1331
//! initialization and board pin handoff are checked at RTL in `fpga/tb_arty_a7_top.sv`.
//!
//! The decoder reads the trace like a logic analyser: a transfer is a run of CS# low, and each
//! rising edge of SCK samples MOSI and D/C#.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use std::fs;

use protocol_emulator::asm::assemble;
use testkit::{assert_only_driven, run_closed_loop};

const MOSI: u8 = 0x01;
const SCK: u8 = 0x02;
const CS_N: u8 = 0x04;
const DC: u8 = 0x08;
const RESET_N: u8 = 0x10;
const VCC_EN: u8 = 0x20;
const DRIVEN: u8 = 0x3F;
const INIT_IDLE: u8 = VCC_EN | RESET_N | CS_N | SCK;
const CYCLES: usize = 3_500_000;
const SCREEN_BYTES: usize = 96 * 64 * 2;
const EDGE_MARGIN: usize = 8;

fn program() -> Vec<u16> {
    let path = testkit::repo_root().join("fpga/oled_fill.asm");
    let source = fs::read_to_string(&path).expect("read oled_fill.asm");
    assemble(&source)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .iter()
        .map(|item| item.word)
        .collect()
}

struct Transfer {
    bytes: Vec<(u8, bool)>,
}

/// Decodes bus bytes and rejects incomplete transfers or D/C# changes within a byte.
fn decode(trace: &[u8]) -> Vec<Transfer> {
    let mut transfers: Vec<Transfer> = Vec::new();
    let mut bits: Vec<(bool, bool)> = Vec::new();
    let mut prev_sck = 0;
    let mut selected = false;
    for (index, &pins) in trace.iter().enumerate() {
        let cycle = index + 1;
        let now_selected = pins & CS_N == 0;
        let rising = pins & SCK != 0 && prev_sck == 0;
        prev_sck = pins & SCK;
        if now_selected && !selected {
            transfers.push(Transfer { bytes: Vec::new() });
        }
        selected = now_selected;
        if !selected {
            assert!(bits.is_empty(), "CS# rose at cycle {cycle} inside a byte");
            continue;
        }
        if !rising {
            continue;
        }
        bits.push((pins & MOSI != 0, pins & DC != 0));
        if bits.len() == 8 {
            let dc = bits[0].1;
            assert!(
                bits.iter().all(|&(_, level)| level == dc),
                "D/C# changes inside the byte that ends at cycle {cycle}"
            );
            let byte = bits
                .iter()
                .fold(0u8, |acc, &(bit, _)| (acc << 1) | u8::from(bit));
            transfers
                .last_mut()
                .expect("a selected bus belongs to a transfer")
                .bytes
                .push((byte, dc));
            bits.clear();
        }
    }
    assert!(bits.is_empty(), "trace ended in the middle of a byte");
    transfers
}

/// Verifies setup/hold margins around SCK edges and the minimum high/low phases.
fn assert_edge_timing(trace: &[u8]) {
    let stable = MOSI | DC | CS_N;
    let last = trace.len() - 1;
    let mut last_edge: Option<usize> = None;
    for index in 1..=last {
        if (trace[index] ^ trace[index - 1]) & SCK == 0 {
            continue;
        }
        if let Some(previous) = last_edge {
            assert!(
                index - previous >= EDGE_MARGIN,
                "SCK holds its level for only {} cycles before cycle {}",
                index - previous,
                index + 1
            );
        }
        last_edge = Some(index);
        if trace[index] & SCK == 0 {
            continue;
        }
        let level = trace[index] & stable;
        let window = index.saturating_sub(EDGE_MARGIN)..=(index + EDGE_MARGIN).min(last);
        for near in window {
            assert_eq!(
                trace[near] & stable,
                level,
                "a control line changes {} cycles from the SCK edge at cycle {}",
                near.abs_diff(index),
                index + 1
            );
        }
    }
}

#[test]
fn oled_firmware_streams_a_white_rgb565_frame() {
    let trace = run_closed_loop(&program(), CYCLES, |_, _| 0);
    assert_only_driven(&trace, DRIVEN);
    let final_pins = trace[trace.len() - 1];
    assert_ne!(final_pins & CS_N, 0, "firmware must finish with CS# high");
    assert_ne!(final_pins & SCK, 0, "mode-3 SCK must idle high");
    assert_ne!(
        final_pins & RESET_N,
        0,
        "firmware must keep OLED reset released"
    );
    assert_ne!(
        final_pins & VCC_EN,
        0,
        "firmware must keep OLED supply enabled"
    );

    // Match `arty_a7_top.sv`: the init sequencer holds Mode-3 idle pins until firmware raises RES#.
    let bus: Vec<u8> = trace
        .iter()
        .map(|&pins| if pins & RESET_N != 0 { pins } else { INIT_IDLE })
        .collect();

    assert_edge_timing(&bus);
    let transfers = decode(&bus);
    let [screen] = transfers.as_slice() else {
        panic!(
            "expected one firmware pixel transfer, got {}",
            transfers.len()
        );
    };
    assert_eq!(screen.bytes.len(), SCREEN_BYTES);
    assert!(
        screen.bytes.iter().all(|&byte| byte == (0xFF, true)),
        "screen data is not all white"
    );
}
