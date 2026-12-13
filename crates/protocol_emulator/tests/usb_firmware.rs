// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks generated Full-Speed CPU programs against the public packet waveform model.

// Test assertions use panic and expect to report failures; the workspace permits these in tests.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::firmware::{FirmwareError, compile_full_speed_packet};
use protocol_emulator::usb::{DataPid, HandshakePid, LineState, TokenPid, UsbPacket};
use testkit::run_closed_loop;

const CYCLES_PER_SLOT: usize = 8;
const FIRST_SLOT_CYCLE: usize = 7;

/// Expands line slots to the 8-bit CPU pin trace, including setup latency and idle after EOP.
fn expected_trace(packet: &UsbPacket) -> Vec<u8> {
    let mut trace = vec![0; FIRST_SLOT_CYCLE - 1];
    for state in packet.full_speed_line_states() {
        let pins = match state {
            LineState::J => 0b01,
            LineState::K => 0b10,
            LineState::Se0 => 0,
        };
        trace.extend([pins; CYCLES_PER_SLOT]);
    }
    let idle_end = trace.len() + 24;
    trace.resize(idle_end, 0b01);
    trace
}

/// Checks that the generated CPU program emits all packet slots at the required cycle offsets.
fn assert_packet_program(packet: UsbPacket) {
    let words =
        compile_full_speed_packet(&packet).unwrap_or_else(|error| panic!("{packet:?}: {error}"));
    let expected = expected_trace(&packet);
    let actual = run_closed_loop(&words, expected.len(), |_, _| 0);
    assert_eq!(actual, expected, "generated packet waveform differs");
    let pin_samples = actual
        .iter()
        .map(|pins| match pins & 0b11 {
            0b00 => LineState::Se0,
            0b01 => LineState::J,
            0b10 => LineState::K,
            _ => panic!("USB differential output cannot drive both lines high"),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        UsbPacket::decode_full_speed_clock_samples(&pin_samples),
        Ok(packet),
        "CPU output samples must decode to the source packet"
    );
}

#[test]
fn generated_data_programs_cover_variable_payloads_and_both_data_pids() {
    for pid in [DataPid::Data0, DataPid::Data1] {
        for payload in [vec![], vec![0xFF], vec![0xFF; 2], vec![0xFF; 4]] {
            assert_packet_program(UsbPacket::data(pid, payload));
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
        assert_packet_program(packet);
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
    assert!(matches!(
        compile_full_speed_packet(&UsbPacket::data(DataPid::Data0, vec![0xAA; 8])),
        Err(FirmwareError::ProgramTooLong {
            words: 65..,
            capacity: 64,
        })
    ));
}
