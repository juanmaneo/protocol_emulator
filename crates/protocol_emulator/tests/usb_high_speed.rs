// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the public USB 2.0 High-Speed bulk OUT endpoint API.

// Test assertions use expect and panic; these are permitted only in integration tests.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::high_speed::{
    HIGH_SPEED_BULK_MAX_PACKET_SIZE, HighSpeedBulkOutEndpoint, HighSpeedBulkOutError,
};
use protocol_emulator::usb::{DataPid, HandshakePid, TokenPid, UsbPacket};

fn ping() -> UsbPacket {
    UsbPacket::token(TokenPid::Ping, 3, 2).expect("valid PING token fields")
}

const fn data(pid: DataPid, payload: Vec<u8>) -> UsbPacket {
    UsbPacket::data(pid, payload)
}

#[test]
fn endpoint_requires_at_least_one_receive_buffer_slot() {
    assert_eq!(
        HighSpeedBulkOutEndpoint::new(0).err(),
        Some(HighSpeedBulkOutError::InvalidBufferCapacity),
        "zero receive slots cannot accept High-Speed bulk packets"
    );
    assert_eq!(
        HighSpeedBulkOutEndpoint::new(1)
            .expect("one receive slot is valid")
            .buffer_capacity(),
        1,
        "the endpoint reports its configured packet capacity"
    );
}

#[test]
fn ping_reports_available_capacity_and_naks_when_full() {
    let mut endpoint = HighSpeedBulkOutEndpoint::new(1).expect("one slot is valid");
    assert_eq!(
        endpoint.receive_ping(&ping()),
        Ok(HandshakePid::Ack),
        "PING is ACKed while a receive slot is free"
    );
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data0, vec![0xA5])),
        Ok(HandshakePid::Nyet),
        "an accepted packet that fills the buffer is answered with NYET"
    );
    assert_eq!(
        endpoint.receive_ping(&ping()),
        Ok(HandshakePid::Nak),
        "PING is NAKed while every receive slot is occupied"
    );
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data1, vec![0x5A])),
        Ok(HandshakePid::Nak),
        "a new data packet is not accepted while the buffer is full"
    );
    assert_eq!(
        endpoint.expected_data_pid(),
        DataPid::Data1,
        "a NAKed packet does not advance the DATA toggle"
    );
    assert_eq!(
        endpoint.pop_received_payload(),
        Some(vec![0xA5]),
        "the application receives the accepted payload"
    );
    assert_eq!(
        endpoint.receive_ping(&ping()),
        Ok(HandshakePid::Ack),
        "consuming a payload frees a slot for another transfer"
    );
}

#[test]
fn duplicate_packets_are_acked_but_delivered_only_once() {
    let mut endpoint = HighSpeedBulkOutEndpoint::new(1).expect("one slot is valid");
    let packet = data(DataPid::Data0, vec![0x11, 0x22]);
    assert_eq!(
        endpoint.receive_data_packet(&packet),
        Ok(HandshakePid::Nyet),
        "the first DATA0 is accepted and fills the buffer"
    );
    assert_eq!(
        endpoint.receive_data_packet(&packet),
        Ok(HandshakePid::Ack),
        "a retransmitted DATA0 is acknowledged even when the queue is full"
    );
    assert_eq!(
        endpoint.buffered_packet_count(),
        1,
        "a retransmission does not deliver the payload twice"
    );
    assert_eq!(
        endpoint.expected_data_pid(),
        DataPid::Data1,
        "a duplicate does not advance the expected toggle"
    );
}

#[test]
fn accepted_packets_toggle_and_are_returned_in_order() {
    let mut endpoint = HighSpeedBulkOutEndpoint::new(2).expect("two slots are valid");
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data0, vec![0x10])),
        Ok(HandshakePid::Ack),
        "DATA0 is accepted when another slot remains"
    );
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data1, vec![0x20])),
        Ok(HandshakePid::Nyet),
        "DATA1 is accepted and fills the second slot"
    );
    assert_eq!(endpoint.expected_data_pid(), DataPid::Data0);
    assert_eq!(endpoint.pop_received_payload(), Some(vec![0x10]));
    assert_eq!(endpoint.pop_received_payload(), Some(vec![0x20]));
    assert_eq!(endpoint.pop_received_payload(), None);
}

#[test]
fn halted_endpoint_stalls_until_cleared_and_restarts_at_data0() {
    let mut endpoint = HighSpeedBulkOutEndpoint::new(2).expect("two slots are valid");
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data0, vec![])),
        Ok(HandshakePid::Ack),
        "the endpoint accepts its first zero-length DATA0 packet"
    );
    endpoint.set_halted(true);
    assert_eq!(endpoint.receive_ping(&ping()), Ok(HandshakePid::Stall));
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data1, vec![1])),
        Ok(HandshakePid::Stall)
    );
    endpoint.set_halted(false);
    assert_eq!(
        endpoint.expected_data_pid(),
        DataPid::Data0,
        "clearing halt resets the endpoint DATA toggle"
    );
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data0, vec![2])),
        Ok(HandshakePid::Nyet),
        "the endpoint accepts DATA0 after halt is cleared and fills the remaining slot"
    );
}

#[test]
fn endpoint_rejects_wrong_packet_kinds_unsupported_pids_and_oversized_data() {
    let mut endpoint = HighSpeedBulkOutEndpoint::new(1).expect("one slot is valid");
    let out_token = UsbPacket::token(TokenPid::Out, 3, 2).expect("valid OUT token fields");
    assert_eq!(
        endpoint.receive_ping(&out_token),
        Err(HighSpeedBulkOutError::NotPingToken),
        "an OUT token cannot be processed as a PING"
    );
    assert_eq!(
        endpoint.receive_data_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(HighSpeedBulkOutError::NotDataPacket),
        "a handshake cannot be processed as an OUT data packet"
    );
    for pid in [DataPid::Data2, DataPid::Mdata] {
        assert_eq!(
            endpoint.receive_data_packet(&data(pid, vec![])),
            Err(HighSpeedBulkOutError::UnsupportedDataPid(pid)),
            "High-Speed bulk OUT accepts only DATA0 and DATA1"
        );
    }
    assert_eq!(
        endpoint.receive_data_packet(&data(
            DataPid::Data0,
            vec![0; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1],
        )),
        Err(HighSpeedBulkOutError::PayloadTooLarge {
            length: HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1,
            maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
        }),
        "payloads larger than the High-Speed bulk limit are rejected"
    );
}
