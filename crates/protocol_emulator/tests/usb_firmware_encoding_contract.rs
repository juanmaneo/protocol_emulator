// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use anyhow::Context;
use protocol_emulator::isa::IMEM_WORDS;
use protocol_emulator::usb::firmware::{
    FirmwareError, compile_full_speed_handshake_receiver, compile_full_speed_packet,
    compile_low_speed_packet,
};
use protocol_emulator::usb::{DataPid, HandshakePid, LineState, TokenPid, UsbPacket};

fn expected_packet_words(
    packet: &UsbPacket,
    low_speed: bool,
) -> anyhow::Result<Result<Vec<u16>, FirmwareError>> {
    let states = packet.full_speed_line_states();
    let boundaries: Vec<_> = std::iter::once(0)
        .chain(
            states
                .windows(2)
                .enumerate()
                .filter(|(_, pair)| pair[0] != pair[1])
                .map(|(index, _)| index + 1),
        )
        .chain(std::iter::once(states.len()))
        .collect();
    let mut expected = if low_speed {
        vec![0xC202, 0xC401, 0xC600]
    } else {
        vec![0xC201, 0xC402, 0xC600]
    };
    for bounds in boundaries.windows(2) {
        let output = match states[bounds[0]] {
            LineState::J => 0x9200,
            LineState::K => 0x9400,
            LineState::Se0 => 0x9600,
        };
        let clocks = if low_speed { 64 } else { 8 };
        let cycles = (bounds[1] - bounds[0]) * clocks - 2;
        assert!(
            cycles <= 4095,
            "USB stuffing must bound each run before it is encoded"
        );
        expected.push(output);
        expected.push(0xD000 | u16::try_from(cycles).context("bounded cycle count fits u16")?);
    }
    let words = expected.len() + 1;
    if words > IMEM_WORDS {
        return Ok(Err(FirmwareError::ProgramTooLong {
            words,
            capacity: IMEM_WORDS,
        }));
    }
    expected.push(
        0x8000
            | u16::try_from(expected.len())
                .context("fitting program has a six-bit terminal address")?,
    );
    Ok(Ok(expected))
}

#[test]
fn every_one_byte_payload_keeps_the_exact_words_or_program_size_error() -> anyhow::Result<()> {
    let mut successes = 0;
    let mut overflows = 0;
    for pid in [DataPid::Data0, DataPid::Data1] {
        for byte in 0..=u8::MAX {
            let packet = UsbPacket::data(pid, vec![byte]);
            for low_speed in [false, true] {
                let expected = expected_packet_words(&packet, low_speed)?;
                if expected.is_err() {
                    overflows += 1;
                } else {
                    successes += 1;
                }
                let actual = if low_speed {
                    compile_low_speed_packet(&packet)
                } else {
                    compile_full_speed_packet(&packet)
                };
                assert_eq!(
                    actual, expected,
                    "{pid:?}, byte {byte:#04x}, low_speed={low_speed}"
                );
            }
        }
    }
    assert!(
        successes > 0 && overflows > 0,
        "fixtures must exercise both sides of instruction-memory capacity"
    );
    Ok(())
}

#[test]
fn token_handshake_and_sof_boundaries_preserve_their_waveform_words() -> anyhow::Result<()> {
    let mut packets = Vec::new();
    for pid in [TokenPid::Out, TokenPid::In, TokenPid::Setup] {
        for address in [0, 127] {
            for endpoint in [0, 15] {
                packets.push(
                    UsbPacket::token(pid, address, endpoint)
                        .context("boundary token fields must fit")?,
                );
            }
        }
    }
    for pid in [HandshakePid::Ack, HandshakePid::Nak, HandshakePid::Stall] {
        packets.push(UsbPacket::handshake(pid));
    }
    for packet in packets {
        assert_eq!(
            compile_full_speed_packet(&packet),
            expected_packet_words(&packet, false)?,
            "Full-Speed {packet:?}"
        );
        assert_eq!(
            compile_low_speed_packet(&packet),
            expected_packet_words(&packet, true)?,
            "Low-Speed {packet:?}"
        );
    }
    for frame in [0, 2047] {
        let packet = UsbPacket::sof(frame).context("boundary SOF field must fit")?;
        assert_eq!(
            compile_full_speed_packet(&packet),
            expected_packet_words(&packet, false)?,
            "SOF {frame}"
        );
        assert_eq!(
            compile_low_speed_packet(&packet),
            Err(FirmwareError::UnsupportedPacket),
            "SOF remains unsupported at Low-Speed"
        );
    }
    Ok(())
}

#[test]
fn fixed_handshake_receiver_preserves_all_sixty_four_words() {
    let mut expected = vec![0xC000, 0xF813, 0xB800, 0xB900, 0xD002];
    for address in 0..19_u16 {
        expected.extend([0xA000, 0xF800 | address]);
        if address != 18 {
            expected.push(0xD005);
        }
    }
    expected.extend([0xC001, 0xF813, 0x803F]);
    assert_eq!(
        expected.len(),
        64,
        "golden receiver must exactly fill instruction memory"
    );
    assert_eq!(
        compile_full_speed_handshake_receiver(),
        Ok(expected),
        "receiver stores, waits, delays and terminal jump must retain every bit"
    );
}
