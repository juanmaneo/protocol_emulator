// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the USB 1.1 low-speed ACK waveform at the CPU pins.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::{DataPid, HandshakePid, LineState, TokenPid, UsbPacket};
use testkit::{assert_only_driven, program, run_closed_loop};

const J: u8 = 0b10;
const K: u8 = 0b01;
const SE0: u8 = 0;
const BIT_CYCLES: usize = 64;
// Target clock (`clock_hz` in `tiny_tapeout/info.yaml`) and the USB low-speed bit rate.
const CLOCK_HZ: usize = 96_000_000;
const LOW_SPEED_BPS: usize = 1_500_000;
// At the target clock a bit of BIT_CYCLES is exactly one low-speed bit time.
const _: () = assert!(BIT_CYCLES * LOW_SPEED_BPS == CLOCK_HZ);
const FIRST_SLOT_CYCLE: usize = 7;
const PACKET_SLOTS: usize = 20;
const TRACE_CYCLES: usize = 1350;

/// Returns the output trace for one ACK packet and the following idle period.
fn pins_trace() -> Vec<u8> {
    run_closed_loop(&program("usb_ls"), TRACE_CYCLES, |_, _| 0)
}

/// Samples the low-speed packet's slots, failing if an output changes within a bit time.
fn packet_slots(trace: &[u8]) -> Vec<u8> {
    (0..PACKET_SLOTS)
        .map(|slot| {
            let first_cycle = FIRST_SLOT_CYCLE - 1 + slot * BIT_CYCLES;
            let window = &trace[first_cycle..first_cycle + BIT_CYCLES];
            assert!(
                window.iter().all(|&pins| pins == window[0]),
                "USB slot {slot} changes within its {BIT_CYCLES}-cycle bit time"
            );
            window[0] & 0b11
        })
        .collect()
}

/// Decodes one LSB-first NRZI byte, using the preceding slot as the starting line state.
fn decode_nrzi_byte(slots: &[u8], first_slot: usize) -> u8 {
    let mut previous = slots[first_slot - 1];
    let mut byte = 0;
    for bit in 0..8 {
        let current = slots[first_slot + bit];
        if current == previous {
            byte |= 1u8 << bit;
        }
        previous = current;
    }
    byte
}

#[test]
fn packet_contains_usb_sync_and_ack_pid() {
    let slots = packet_slots(&pins_trace());

    assert_eq!(slots[0], J, "the line must idle at low-speed J before SYNC");
    assert_eq!(
        &slots[1..9],
        &[K, J, K, J, K, J, K, K],
        "SYNC must produce the low-speed NRZI line states"
    );
    assert_eq!(
        decode_nrzi_byte(&slots, 1),
        0x80,
        "the SYNC field must decode to 0x80, LSB first"
    );
    assert_eq!(
        decode_nrzi_byte(&slots, 9),
        0xD2,
        "the handshake PID must decode to ACK (0xD2), LSB first"
    );
}

#[test]
fn packet_uses_exact_low_speed_slots_and_eop() {
    let trace = pins_trace();
    let slots = packet_slots(&trace);
    let packet = UsbPacket::handshake(HandshakePid::Ack);
    let expected: Vec<u8> = packet
        .low_speed_line_states()
        .into_iter()
        .map(|state| match state {
            LineState::J => J,
            LineState::K => K,
            LineState::Se0 => SE0,
        })
        .collect();

    assert_only_driven(&trace, 0b11);
    assert_eq!(
        slots, expected,
        "CPU slots must match the low-speed packet model"
    );
    assert_eq!(
        &slots[17..20],
        &[SE0, SE0, J],
        "EOP must be two SE0 bit times followed by J"
    );
    assert!(
        trace[FIRST_SLOT_CYCLE - 1 + PACKET_SLOTS * BIT_CYCLES..]
            .iter()
            .all(|&pins| pins == J),
        "the bus must remain at J after EOP"
    );
}

#[test]
fn low_speed_packet_decoder_accepts_tokens_and_data() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 1).expect("OUT token fields fit"),
        UsbPacket::data(DataPid::Data0, vec![0x00, 0xFF]),
        UsbPacket::data(DataPid::Data1, vec![0xFF, 0x00]),
        UsbPacket::handshake(HandshakePid::Ack),
    ];

    for packet in packets {
        let slots = packet.low_speed_line_states();
        assert_eq!(UsbPacket::decode_low_speed_line_states(&slots), Ok(packet));
    }
}
