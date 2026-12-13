// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks USB 2.0 packet encoding through the public packet API.

// Test failures use panic assertions; clippy.toml allows them only in test code.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::{
    Address, DataPid, Endpoint, EndpointDirection, EndpointError, FrameNumber, FullSpeedEndpoint,
    HandshakePid, LineState, TokenPid, UsbPacket,
};

/// Decodes a generated line-state trace to the bytes sent after SYNC, while independently checking
/// NRZI transitions and removal of stuffed bits.
fn packet_bytes(packet: &UsbPacket) -> Vec<u8> {
    let states = packet.full_speed_line_states();
    assert_eq!(
        states.first(),
        Some(&LineState::J),
        "packet must begin at idle J"
    );
    assert_eq!(
        &states[states.len() - 3..],
        &[LineState::Se0, LineState::Se0, LineState::J],
        "packet must finish with two SE0 slots and J"
    );

    let packet_states = &states[1..states.len() - 3];
    let mut previous = LineState::J;
    let encoded_bits: Vec<bool> = packet_states
        .iter()
        .map(|&state| {
            assert!(
                state != LineState::Se0,
                "SE0 is only valid in end-of-packet"
            );
            let bit = state == previous;
            previous = state;
            bit
        })
        .collect();
    assert!(encoded_bits.len() >= 8, "packet must contain SYNC");
    assert_eq!(
        &encoded_bits[..8],
        &[false, false, false, false, false, false, false, true],
        "packet must begin with the USB SYNC pattern"
    );

    let mut bits = encoded_bits[..8].to_vec();
    let mut ones = 0;
    let mut index = 8;
    while index < encoded_bits.len() {
        let bit = encoded_bits[index];
        bits.push(bit);
        ones = if bit { ones + 1 } else { 0 };
        index += 1;
        if ones == 6 {
            assert!(index < encoded_bits.len(), "stuffed zero must be present");
            assert!(
                !encoded_bits[index],
                "six one bits must be followed by a stuffed zero"
            );
            index += 1;
            ones = 0;
        }
    }

    assert_eq!(
        bits.len() % 8,
        0,
        "packet fields must end on a byte boundary"
    );
    bits[8..]
        .chunks_exact(8)
        .map(|byte| {
            byte.iter()
                .enumerate()
                .fold(0_u8, |value, (bit, &set)| value | (u8::from(set) << bit))
        })
        .collect()
}

fn line_states_from_bytes(bytes: &[u8]) -> Vec<LineState> {
    let mut bits = vec![false, false, false, false, false, false, false, true];
    for &byte in bytes {
        bits.extend((0..8).map(|bit| byte & (1 << bit) != 0));
    }
    let mut stuffed = bits[..8].to_vec();
    let mut ones = 0;
    for bit in bits.into_iter().skip(8) {
        stuffed.push(bit);
        ones = if bit { ones + 1 } else { 0 };
        if ones == 6 {
            stuffed.push(false);
            ones = 0;
        }
    }
    let mut line = LineState::J;
    let mut states = vec![LineState::J];
    for bit in stuffed {
        if !bit {
            line = match line {
                LineState::J => LineState::K,
                LineState::K => LineState::J,
                LineState::Se0 => LineState::J,
            };
        }
        states.push(line);
    }
    states.extend([LineState::Se0, LineState::Se0, LineState::J]);
    states
}

fn stuffed_zero_index(states: &[LineState]) -> Option<usize> {
    let packet_states = &states[1..states.len() - 3];
    let mut previous = LineState::J;
    let mut ones = 0;
    for (index, &state) in packet_states.iter().enumerate().skip(8) {
        let bit = state == previous;
        previous = state;
        ones = if bit { ones + 1 } else { 0 };
        if ones == 6 {
            return Some(index + 2);
        }
    }
    None
}

#[test]
fn out_endpoint_delivers_expected_data_and_deduplicates_retries() {
    let mut endpoint =
        FullSpeedEndpoint::new(EndpointDirection::Out, 64).expect("endpoint size fits");
    let data0 = UsbPacket::data(DataPid::Data0, vec![0x12, 0x34]);
    assert_eq!(endpoint.receive_out_packet(&data0), Ok(HandshakePid::Ack));
    assert_eq!(endpoint.next_data_pid(), DataPid::Data1);
    assert_eq!(endpoint.receive_out_packet(&data0), Ok(HandshakePid::Ack));
    assert_eq!(endpoint.received_out_payloads(), &[vec![0x12, 0x34]]);
    assert_eq!(
        endpoint.receive_out_packet(&UsbPacket::data(DataPid::Data1, vec![0x56])),
        Ok(HandshakePid::Ack)
    );
    assert_eq!(endpoint.next_data_pid(), DataPid::Data0);
    assert_eq!(
        endpoint.received_out_payloads(),
        &[vec![0x12, 0x34], vec![0x56]]
    );
}

#[test]
fn out_endpoint_rejects_in_requests_and_stalls_when_halted() {
    let mut endpoint =
        FullSpeedEndpoint::new(EndpointDirection::Out, 64).expect("endpoint size fits");
    assert_eq!(
        endpoint.next_in_packet(),
        Err(EndpointError::WrongDirection)
    );
    endpoint.set_halted(true);
    assert_eq!(
        endpoint.receive_out_packet(&UsbPacket::data(DataPid::Data0, Vec::new())),
        Ok(HandshakePid::Stall)
    );
    assert!(endpoint.received_out_payloads().is_empty());
}

#[test]
fn out_endpoint_rejects_non_data_and_oversized_packets() {
    let mut endpoint =
        FullSpeedEndpoint::new(EndpointDirection::Out, 1).expect("endpoint size fits");
    assert_eq!(
        endpoint.receive_out_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(EndpointError::NotDataPacket)
    );
    assert_eq!(
        endpoint.receive_out_packet(&UsbPacket::data(DataPid::Data0, vec![1, 2])),
        Err(EndpointError::PayloadTooLarge {
            length: 2,
            maximum: 1,
        })
    );
    assert!(endpoint.received_out_payloads().is_empty());
}

#[test]
fn in_endpoint_naks_then_retransmits_until_ack_and_toggles() {
    let mut endpoint =
        FullSpeedEndpoint::new(EndpointDirection::In, 64).expect("endpoint size fits");
    assert_eq!(
        endpoint.next_in_packet(),
        Ok(UsbPacket::handshake(HandshakePid::Nak))
    );
    endpoint
        .queue_in_payload(vec![0xA5])
        .expect("payload fits endpoint");
    let first = UsbPacket::data(DataPid::Data0, vec![0xA5]);
    assert_eq!(endpoint.next_in_packet(), Ok(first.clone()));
    assert_eq!(endpoint.next_in_packet(), Ok(first));
    assert_eq!(endpoint.next_data_pid(), DataPid::Data0);
    assert_eq!(
        endpoint.acknowledge_in_packet(HandshakePid::Nak),
        Err(EndpointError::UnexpectedHandshake(HandshakePid::Nak))
    );
    endpoint
        .acknowledge_in_packet(HandshakePid::Ack)
        .expect("host ACKs pending packet");
    assert_eq!(endpoint.next_data_pid(), DataPid::Data1);
    assert_eq!(
        endpoint.next_in_packet(),
        Ok(UsbPacket::handshake(HandshakePid::Nak))
    );
    endpoint
        .queue_in_payload(vec![0x5A])
        .expect("payload fits endpoint");
    assert_eq!(
        endpoint.next_in_packet(),
        Ok(UsbPacket::data(DataPid::Data1, vec![0x5A]))
    );
}

#[test]
fn in_endpoint_rejects_wrong_direction_oversize_and_unexpected_ack() {
    let mut out_endpoint =
        FullSpeedEndpoint::new(EndpointDirection::Out, 64).expect("endpoint size fits");
    assert_eq!(
        out_endpoint.queue_in_payload(vec![1]),
        Err(EndpointError::WrongDirection)
    );
    assert_eq!(
        out_endpoint.acknowledge_in_packet(HandshakePid::Ack),
        Err(EndpointError::WrongDirection)
    );
    let mut in_endpoint =
        FullSpeedEndpoint::new(EndpointDirection::In, 1).expect("endpoint size fits");
    assert_eq!(
        in_endpoint.receive_out_packet(&UsbPacket::data(DataPid::Data0, vec![1])),
        Err(EndpointError::WrongDirection)
    );
    assert_eq!(
        in_endpoint.queue_in_payload(vec![1, 2]),
        Err(EndpointError::PayloadTooLarge {
            length: 2,
            maximum: 1,
        })
    );
    assert_eq!(
        in_endpoint.acknowledge_in_packet(HandshakePid::Ack),
        Err(EndpointError::NoPendingInPacket)
    );
}

#[test]
fn halted_in_endpoint_returns_stall_without_sending_queued_data() {
    let mut endpoint =
        FullSpeedEndpoint::new(EndpointDirection::In, 64).expect("endpoint size fits");
    endpoint
        .queue_in_payload(vec![0xA5])
        .expect("payload fits endpoint");
    endpoint.set_halted(true);
    assert_eq!(
        endpoint.next_in_packet(),
        Ok(UsbPacket::handshake(HandshakePid::Stall))
    );
    assert_eq!(endpoint.next_data_pid(), DataPid::Data0);
}

#[test]
fn endpoint_rejects_zero_or_excessive_maximum_packet_sizes() {
    assert!(matches!(
        FullSpeedEndpoint::new(EndpointDirection::Out, 0),
        Err(EndpointError::InvalidMaximumPacketSize(0))
    ));
    assert!(matches!(
        FullSpeedEndpoint::new(EndpointDirection::In, 1024),
        Err(EndpointError::InvalidMaximumPacketSize(1024))
    ));
}

#[test]
fn token_packet_matches_known_wire_bytes() {
    let packet = UsbPacket::token(TokenPid::Out, 7, 0).expect("token fields fit");
    assert_eq!(packet_bytes(&packet), [0xE1, 0x07, 0x68]);
}

#[test]
fn sof_packet_matches_known_wire_bytes() {
    let packet = UsbPacket::sof(0x123).expect("frame number fits");
    assert_eq!(packet_bytes(&packet), [0xA5, 0x23, 0xF1]);
}

#[test]
fn data_packet_uses_usb_crc16_and_little_endian_crc_bytes() {
    let packet = UsbPacket::data(DataPid::Data0, b"123456789".to_vec());
    assert_eq!(
        packet_bytes(&packet),
        [
            0xC3, b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', 0xC8, 0xB4
        ]
    );
}

#[test]
fn high_speed_pid_bytes_match_the_usb_pid_table() {
    assert_eq!(
        packet_bytes(&UsbPacket::data(DataPid::Data2, Vec::new())),
        [0x87, 0x00, 0x00]
    );
    assert_eq!(
        packet_bytes(&UsbPacket::data(DataPid::Mdata, Vec::new())),
        [0x0F, 0x00, 0x00]
    );
    assert_eq!(
        packet_bytes(&UsbPacket::handshake(HandshakePid::Nyet)),
        [0x96]
    );
    assert_eq!(
        packet_bytes(&UsbPacket::token(TokenPid::Ping, 7, 0).expect("PING fields fit")),
        [0xB4, 0x07, 0x68]
    );
}

#[test]
fn full_speed_endpoint_rejects_high_speed_data_pids() {
    let mut endpoint =
        FullSpeedEndpoint::new(EndpointDirection::Out, 64).expect("endpoint size fits");
    assert_eq!(
        endpoint.receive_out_packet(&UsbPacket::data(DataPid::Data2, vec![1])),
        Err(EndpointError::UnsupportedDataPid(DataPid::Data2))
    );
    assert_eq!(
        endpoint.receive_out_packet(&UsbPacket::data(DataPid::Mdata, vec![1])),
        Err(EndpointError::UnsupportedDataPid(DataPid::Mdata))
    );
}

#[test]
fn zero_length_data1_packet_has_zero_crc() {
    let packet = UsbPacket::data(DataPid::Data1, Vec::new());
    assert_eq!(packet_bytes(&packet), [0x4B, 0x00, 0x00]);
}

#[test]
fn handshake_packet_encodes_the_nak_pid() {
    let packet = UsbPacket::handshake(HandshakePid::Nak);
    assert_eq!(packet_bytes(&packet), [0x5A]);
}

#[test]
fn all_packet_types_round_trip_through_the_public_decoder() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 0).expect("OUT token fields fit"),
        UsbPacket::token(TokenPid::In, 127, 15).expect("IN token fields fit"),
        UsbPacket::token(TokenPid::Setup, 1, 2).expect("SETUP token fields fit"),
        UsbPacket::token(TokenPid::Ping, 7, 0).expect("PING token fields fit"),
        UsbPacket::sof(0x123).expect("frame number fits"),
        UsbPacket::data(DataPid::Data0, vec![0xFF; 4]),
        UsbPacket::data(DataPid::Data1, b"payload".to_vec()),
        UsbPacket::data(DataPid::Data2, vec![0xA5]),
        UsbPacket::data(DataPid::Mdata, vec![0x5A]),
        UsbPacket::handshake(HandshakePid::Ack),
        UsbPacket::handshake(HandshakePid::Nak),
        UsbPacket::handshake(HandshakePid::Stall),
        UsbPacket::handshake(HandshakePid::Nyet),
    ];
    for packet in packets {
        let waveform = packet.full_speed_line_states();
        assert_eq!(
            UsbPacket::decode_full_speed_line_states(&waveform),
            Ok(packet),
            "packet must decode to its original fields"
        );
    }
}

#[test]
fn decoder_rejects_invalid_idle_or_eop_framing() {
    let mut waveform = UsbPacket::handshake(HandshakePid::Ack).full_speed_line_states();
    waveform[0] = LineState::K;
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::InvalidFraming)
    );
}

#[test]
fn decoder_rejects_invalid_eop() {
    let mut waveform = UsbPacket::handshake(HandshakePid::Ack).full_speed_line_states();
    let eop_index = waveform.len() - 3;
    waveform[eop_index] = LineState::K;
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::InvalidFraming)
    );
}

#[test]
fn decoder_rejects_se0_before_eop() {
    let mut waveform = UsbPacket::handshake(HandshakePid::Ack).full_speed_line_states();
    waveform[10] = LineState::Se0;
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::UnexpectedSe0)
    );
}

#[test]
fn decoder_rejects_invalid_sync() {
    let mut waveform = UsbPacket::handshake(HandshakePid::Ack).full_speed_line_states();
    waveform[1] = LineState::J;
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::InvalidSync)
    );
}

#[test]
fn decoder_rejects_a_missing_stuffed_zero() {
    let waveform = UsbPacket::data(DataPid::Data0, vec![0xFF; 4]).full_speed_line_states();
    let stuffed_index = stuffed_zero_index(&waveform).expect("all-one payload has a stuffed bit");
    let mut truncated = waveform[..stuffed_index].to_vec();
    truncated.extend([LineState::Se0, LineState::Se0, LineState::J]);
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&truncated),
        Err(protocol_emulator::usb::PacketError::MissingStuffedBit)
    );
}

#[test]
fn decoder_rejects_a_nonzero_stuffed_bit() {
    let mut waveform = UsbPacket::data(DataPid::Data0, vec![0xFF; 4]).full_speed_line_states();
    let stuffed_index = stuffed_zero_index(&waveform).expect("all-one payload has a stuffed bit");
    waveform[stuffed_index] = waveform[stuffed_index - 1];
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::InvalidStuffedBit)
    );
}

#[test]
fn decoder_rejects_fields_that_do_not_end_on_a_byte_boundary() {
    let waveform = UsbPacket::handshake(HandshakePid::Ack).full_speed_line_states();
    let mut truncated = waveform[..13].to_vec();
    truncated.extend([LineState::Se0, LineState::Se0, LineState::J]);
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&truncated),
        Err(protocol_emulator::usb::PacketError::IncompleteByte)
    );
}

#[test]
fn decoder_rejects_a_pid_with_an_invalid_complement() {
    let waveform = line_states_from_bytes(&[0x02]);
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::InvalidPidComplement(
            0x02
        ))
    );
}

#[test]
fn decoder_rejects_a_packet_without_a_pid() {
    let waveform = line_states_from_bytes(&[]);
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::InvalidPacketLength)
    );
}

#[test]
fn decoder_rejects_a_complemented_but_unsupported_pid() {
    let waveform = line_states_from_bytes(&[0xF0]);
    assert_eq!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::UnsupportedPid(0))
    );
}

#[test]
fn decoder_rejects_a_token_with_the_wrong_crc5() {
    let waveform = line_states_from_bytes(&[0xE1, 0x07, 0x60]);
    assert!(matches!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::Crc5Mismatch { .. })
    ));
}

#[test]
fn decoder_rejects_sof_with_the_wrong_crc5() {
    let waveform = line_states_from_bytes(&[0xA5, 0x23, 0xF0]);
    assert!(matches!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::Crc5Mismatch { .. })
    ));
}

#[test]
fn decoder_rejects_packets_with_invalid_field_lengths() {
    for bytes in [&[0xE1][..], &[0xA5], &[0xC3], &[0xD2, 0xD2]] {
        assert_eq!(
            UsbPacket::decode_full_speed_line_states(&line_states_from_bytes(bytes)),
            Err(protocol_emulator::usb::PacketError::InvalidPacketLength),
            "packet with bytes {bytes:02X?} must be rejected"
        );
    }
}

#[test]
fn decoder_rejects_data_with_the_wrong_crc16() {
    let waveform = line_states_from_bytes(&[0xC3, 0x00, 0x01, 0x00]);
    assert!(matches!(
        UsbPacket::decode_full_speed_line_states(&waveform),
        Err(protocol_emulator::usb::PacketError::Crc16Mismatch { .. })
    ));
}

#[test]
fn address_field_accepts_its_maximum() {
    assert_eq!(Address::new(127).expect("seven-bit address").get(), 127);
}

#[test]
fn address_field_rejects_values_over_seven_bits() {
    assert_eq!(
        Address::new(128),
        Err(protocol_emulator::usb::PacketError::AddressOutOfRange(128))
    );
}

#[test]
fn endpoint_field_accepts_its_maximum() {
    assert_eq!(Endpoint::new(15).expect("four-bit endpoint").get(), 15);
}

#[test]
fn endpoint_field_rejects_values_over_four_bits() {
    assert_eq!(
        Endpoint::new(16),
        Err(protocol_emulator::usb::PacketError::EndpointOutOfRange(16))
    );
}

#[test]
fn frame_field_accepts_its_maximum() {
    assert_eq!(
        FrameNumber::new(2047).expect("eleven-bit frame").get(),
        2047
    );
}

#[test]
fn frame_field_rejects_values_over_eleven_bits() {
    assert_eq!(
        FrameNumber::new(2048),
        Err(protocol_emulator::usb::PacketError::FrameOutOfRange(2048))
    );
}

#[test]
fn token_constructor_rejects_an_invalid_address_or_endpoint() {
    assert_eq!(
        UsbPacket::token(TokenPid::In, 128, 0),
        Err(protocol_emulator::usb::PacketError::AddressOutOfRange(128))
    );
    assert_eq!(
        UsbPacket::token(TokenPid::In, 0, 16),
        Err(protocol_emulator::usb::PacketError::EndpointOutOfRange(16))
    );
}

#[test]
fn sof_constructor_rejects_an_invalid_frame() {
    assert_eq!(
        UsbPacket::sof(2048),
        Err(protocol_emulator::usb::PacketError::FrameOutOfRange(2048))
    );
}
