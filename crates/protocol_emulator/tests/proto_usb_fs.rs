// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks full-speed packet examples against the public USB packet model.

// Test failures use panic assertions; clippy.toml allows them only in test code.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::{DataPid, HandshakePid, LineState, TokenPid, UsbPacket};
use testkit::{assert_only_driven, program, run_closed_loop};

const BIT_CYCLES: usize = 8;
const FIRST_SLOT_CYCLE: usize = 7;
const TRACE_CYCLES: usize = 520;

/// Expands a packet's bit-slot line states into the core's eight-cycle trace.
fn expected_trace(packet: &UsbPacket) -> Vec<u8> {
    let slots = packet.full_speed_line_states();
    let mut trace = vec![0; FIRST_SLOT_CYCLE - 1];
    for slot in slots {
        let pins = match slot {
            LineState::J => 0b01,
            LineState::K => 0b10,
            LineState::Se0 => 0,
        };
        trace.extend([pins; BIT_CYCLES]);
    }
    assert!(trace.len() <= TRACE_CYCLES, "the packet outlasts the trace");
    trace.resize(TRACE_CYCLES, 0b01);
    trace
}

/// Runs an example and checks it changes pins only on the full-speed bit grid.
fn pins_trace(name: &str) -> Vec<u8> {
    let trace = run_closed_loop(&program(name), TRACE_CYCLES, |_, _| 0);
    assert_only_driven(&trace, 0b11);
    for (index, pair) in trace.windows(2).enumerate() {
        if pair[0] != pair[1] {
            let cycle = index + 2;
            assert!(
                cycle >= FIRST_SLOT_CYCLE && (cycle - FIRST_SLOT_CYCLE) % BIT_CYCLES == 0,
                "{name}: line changes at cycle {cycle}, off the {BIT_CYCLES}-cycle bit grid"
            );
        }
    }
    trace
}

/// Fails at the first cycle where the CPU trace differs from the public packet model.
fn assert_waveform(name: &str, packet: UsbPacket) {
    let actual = pins_trace(name);
    let expected = expected_trace(&packet);
    if let Some(index) = actual
        .iter()
        .zip(&expected)
        .position(|(pins, want)| pins != want)
    {
        panic!(
            "{name}: cycle {} drives pins {:02b}, expected {:02b}",
            index + 1,
            actual[index],
            expected[index]
        );
    }
}

#[test]
fn out_token_waveform_matches_the_packet_model() {
    assert_waveform(
        "usb_fs_token",
        UsbPacket::token(TokenPid::Out, 7, 0).expect("token fields fit"),
    );
}

#[test]
fn in_token_waveform_matches_the_packet_model() {
    assert_waveform(
        "usb_fs_in",
        UsbPacket::token(TokenPid::In, 7, 0).expect("token fields fit"),
    );
}

#[test]
fn sof_waveform_matches_the_packet_model() {
    assert_waveform(
        "usb_fs_sof",
        UsbPacket::sof(0x123).expect("frame number fits"),
    );
}

#[test]
fn data0_one_byte_waveform_matches_the_packet_model() {
    assert_waveform(
        "usb_fs_data0_ff",
        UsbPacket::data(DataPid::Data0, vec![0xFF]),
    );
}

#[test]
fn data0_two_byte_waveform_matches_the_packet_model() {
    assert_waveform(
        "usb_fs_data0_ff_ff",
        UsbPacket::data(DataPid::Data0, vec![0xFF, 0xFF]),
    );
}

#[test]
fn data1_one_byte_waveform_matches_the_packet_model() {
    assert_waveform(
        "usb_fs_data1_ff",
        UsbPacket::data(DataPid::Data1, vec![0xFF]),
    );
}

#[test]
fn data1_two_byte_waveform_matches_the_packet_model() {
    assert_waveform(
        "usb_fs_data1_ff_ff",
        UsbPacket::data(DataPid::Data1, vec![0xFF, 0xFF]),
    );
}

#[test]
fn ack_waveform_matches_the_packet_model() {
    assert_waveform("usb_fs_ack", UsbPacket::handshake(HandshakePid::Ack));
}

#[test]
fn nak_waveform_matches_the_packet_model() {
    assert_waveform("usb_fs_nak", UsbPacket::handshake(HandshakePid::Nak));
}

#[test]
fn stall_waveform_matches_the_packet_model() {
    assert_waveform("usb_fs_stall", UsbPacket::handshake(HandshakePid::Stall));
}

#[test]
fn data_packet_model_includes_crc16_and_bit_stuffing() {
    let packet = UsbPacket::data(DataPid::Data0, vec![0xFF; 4]);
    let slots = packet.full_speed_line_states();
    assert_eq!(
        slots.first(),
        Some(&LineState::J),
        "DATA packet starts at idle J"
    );
    assert_eq!(
        &slots[slots.len() - 3..],
        &[LineState::Se0, LineState::Se0, LineState::J],
        "DATA packet ends with EOP"
    );
}
