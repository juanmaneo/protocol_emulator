// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks generated Full-Speed CPU programs against the public packet waveform model.

// Test assertions use panic and expect to report failures; the workspace permits these in tests.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::firmware::{
    FirmwareError, compile_full_speed_packet, compile_low_speed_packet,
};
use protocol_emulator::usb::{
    DataPid, FULL_SPEED_CLOCKS_PER_BIT, HandshakePid, LOW_SPEED_CLOCKS_PER_BIT, LineState,
    TokenPid, UsbPacket,
};
use testkit::run_closed_loop;

const FIRST_SLOT_CYCLE: usize = 7;

/// Expands line slots to the 8-bit CPU pin trace, including setup latency and idle after EOP.
fn expected_trace(packet: &UsbPacket, clocks_per_slot: usize, low_speed: bool) -> Vec<u8> {
    let mut trace = vec![0; FIRST_SLOT_CYCLE - 1];
    for state in packet.full_speed_line_states() {
        let pins = match (state, low_speed) {
            (LineState::J, false) | (LineState::K, true) => 0b01,
            (LineState::K, false) | (LineState::J, true) => 0b10,
            (LineState::Se0, _) => 0,
        };
        trace.resize(trace.len() + clocks_per_slot, pins);
    }
    let idle_pins = if low_speed { 0b10 } else { 0b01 };
    let idle_end = trace.len() + 24;
    trace.resize(idle_end, idle_pins);
    trace
}

fn line_state_from_pins(pins: u8, low_speed: bool) -> LineState {
    match (pins & 0b11, low_speed) {
        (0b00, _) => LineState::Se0,
        (0b01, false) | (0b10, true) => LineState::J,
        (0b10, false) | (0b01, true) => LineState::K,
        _ => panic!("USB differential output cannot drive both lines high"),
    }
}

/// Checks a generated program against its line-rate timing and the packet decoder.
fn assert_packet_program(
    packet: UsbPacket,
    compile: fn(&UsbPacket) -> Result<Vec<u16>, FirmwareError>,
    clocks_per_slot: usize,
    low_speed: bool,
) {
    let words = compile(&packet).unwrap_or_else(|error| panic!("{packet:?}: {error}"));
    let expected = expected_trace(&packet, clocks_per_slot, low_speed);
    let actual = run_closed_loop(&words, expected.len(), |_, _| 0);
    assert_eq!(actual, expected, "generated packet waveform differs");
    if low_speed {
        let packet_slots = actual
            .iter()
            .skip(FIRST_SLOT_CYCLE - 1)
            .step_by(clocks_per_slot)
            .take(packet.low_speed_line_states().len())
            .map(|pins| line_state_from_pins(*pins, true))
            .collect::<Vec<_>>();
        assert_eq!(
            UsbPacket::decode_low_speed_line_states(&packet_slots),
            Ok(packet),
            "Low-Speed CPU output slots must decode to the source packet"
        );
    } else {
        let pin_samples = actual
            .iter()
            .map(|pins| line_state_from_pins(*pins, false))
            .collect::<Vec<_>>();
        assert_eq!(
            UsbPacket::decode_full_speed_clock_samples(&pin_samples),
            Ok(packet),
            "Full-Speed CPU output samples must decode to the source packet"
        );
    }
}

#[test]
fn generated_data_programs_cover_variable_payloads_and_both_data_pids() {
    for pid in [DataPid::Data0, DataPid::Data1] {
        for payload in [vec![], vec![0xFF], vec![0xFF; 2], vec![0xFF; 4]] {
            assert_packet_program(
                UsbPacket::data(pid, payload),
                compile_full_speed_packet,
                FULL_SPEED_CLOCKS_PER_BIT,
                false,
            );
        }
    }
}

#[test]
fn generated_firmware_supports_full_speed_token_sof_and_handshake_packets() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 0).expect("OUT token fields fit"),
        UsbPacket::token(TokenPid::In, 7, 0).expect("IN token fields fit"),
        UsbPacket::token(TokenPid::Setup, 7, 0).expect("SETUP token fields fit"),
        UsbPacket::sof(0x123).expect("SOF frame fits"),
        UsbPacket::handshake(HandshakePid::Ack),
        UsbPacket::handshake(HandshakePid::Nak),
        UsbPacket::handshake(HandshakePid::Stall),
    ];
    for packet in packets {
        assert_packet_program(
            packet,
            compile_full_speed_packet,
            FULL_SPEED_CLOCKS_PER_BIT,
            false,
        );
    }
}

#[test]
fn generated_low_speed_programs_use_64_cycle_bits_and_low_speed_polarity() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 1).expect("OUT token fields fit"),
        UsbPacket::data(DataPid::Data0, vec![0xa5]),
        UsbPacket::data(DataPid::Data1, vec![0x5a]),
        UsbPacket::handshake(HandshakePid::Ack),
        UsbPacket::handshake(HandshakePid::Nak),
        UsbPacket::handshake(HandshakePid::Stall),
    ];
    for packet in packets {
        assert_packet_program(
            packet,
            compile_low_speed_packet,
            LOW_SPEED_CLOCKS_PER_BIT,
            true,
        );
    }
}

#[test]
fn generated_program_rejects_high_speed_only_pids_and_programs_over_memory_limit() {
    assert_eq!(
        compile_full_speed_packet(
            &UsbPacket::token(TokenPid::Ping, 7, 0).expect("PING fields fit")
        ),
        Err(FirmwareError::UnsupportedPacket)
    );
    assert_eq!(
        compile_full_speed_packet(&UsbPacket::data(DataPid::Data2, vec![0x55])),
        Err(FirmwareError::UnsupportedPacket)
    );
    assert_eq!(
        compile_low_speed_packet(&UsbPacket::sof(1).expect("SOF frame fits")),
        Err(FirmwareError::UnsupportedPacket)
    );
    assert_eq!(
        compile_low_speed_packet(&UsbPacket::token(TokenPid::Ping, 7, 0).expect("PING fields fit")),
        Err(FirmwareError::UnsupportedPacket)
    );
    assert!(matches!(
        compile_full_speed_packet(&UsbPacket::data(DataPid::Data0, vec![0xAA; 8])),
        Err(FirmwareError::ProgramTooLong {
            words: 65..,
            capacity: 64,
        })
    ));
}
