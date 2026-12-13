// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the public USB 2.0 High-Speed bulk OUT endpoint API.

// Test assertions use expect and panic; these are permitted only in integration tests.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::high_speed::{
    HIGH_SPEED_BULK_MAX_PACKET_SIZE, HighSpeedBulkOutDevice, HighSpeedBulkOutDeviceError,
    HighSpeedBulkOutEndpoint, HighSpeedBulkOutError,
};
use protocol_emulator::usb::{DataPid, HandshakePid, TokenPid, UsbPacket};

fn token(pid: TokenPid, address: u8, endpoint: u8) -> UsbPacket {
    UsbPacket::token(pid, address, endpoint).expect("valid token fields")
}

fn ping() -> UsbPacket {
    token(TokenPid::Ping, 3, 2)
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

#[test]
fn device_validates_its_address_endpoint_and_buffer_capacity() {
    assert_eq!(
        HighSpeedBulkOutDevice::new(128, 2, 1).err(),
        Some(HighSpeedBulkOutDeviceError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        )),
        "device addresses must fit the seven-bit token field"
    );
    assert_eq!(
        HighSpeedBulkOutDevice::new(7, 16, 1).err(),
        Some(HighSpeedBulkOutDeviceError::Packet(
            protocol_emulator::usb::PacketError::EndpointOutOfRange(16)
        )),
        "endpoint numbers must fit the four-bit token field"
    );
    assert_eq!(
        HighSpeedBulkOutDevice::new(7, 2, 0).err(),
        Some(HighSpeedBulkOutDeviceError::Endpoint(
            HighSpeedBulkOutError::InvalidBufferCapacity
        )),
        "the device requires receive-buffer capacity"
    );
}

#[test]
fn device_pairs_out_tokens_and_data_and_handles_ping_readiness() {
    let mut device = HighSpeedBulkOutDevice::new(7, 2, 1).expect("valid endpoint configuration");
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 8, 2)),
        Ok(None),
        "the device ignores an OUT token addressed elsewhere"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xA5])),
        Err(HighSpeedBulkOutDeviceError::DataWithoutOutToken),
        "data without a matching OUT token is rejected"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 3)),
        Ok(None),
        "the device ignores PING for another endpoint"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 2)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "the addressed PING reports that the endpoint is ready"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 2)),
        Ok(None),
        "an OUT token waits for its DATA packet"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xA5])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nyet))),
        "the accepted packet fills the buffer and returns NYET"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 2)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nak))),
        "PING reports that the endpoint buffer is full"
    );
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 2)), Ok(None));
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xA5])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "a retry of the accepted packet is acknowledged"
    );
    assert_eq!(device.buffered_packet_count(), 1);
    assert_eq!(device.pop_received_payload(), Some(vec![0xA5]));
}

#[test]
fn device_stalls_ping_and_out_data_when_halted() {
    let mut device = HighSpeedBulkOutDevice::new(7, 2, 1).expect("valid endpoint configuration");
    device.set_halted(true);
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 2)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "a halted endpoint responds to PING with STALL"
    );
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 2)), Ok(None));
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xA5])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "a halted endpoint responds to OUT data with STALL"
    );
    device.set_halted(false);
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 2)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "clearing halt restores readiness"
    );
}

#[test]
fn device_ignores_unhandled_packets_and_cancels_an_incomplete_out_transaction() {
    let mut device = HighSpeedBulkOutDevice::new(7, 2, 1).expect("valid endpoint configuration");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 2)),
        Ok(None),
        "this OUT-only device does not respond to IN tokens"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Setup, 7, 2)),
        Ok(None),
        "this bulk endpoint does not respond to SETUP tokens"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::sof(1).expect("valid frame")),
        Ok(None)
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 2)), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::sof(2).expect("valid frame")),
        Ok(None)
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![])),
        Err(HighSpeedBulkOutDeviceError::DataWithoutOutToken),
        "an unrelated packet cancels the pending OUT token"
    );
}

#[test]
fn device_propagates_invalid_data_pid_and_payload_errors() {
    let mut device = HighSpeedBulkOutDevice::new(7, 2, 1).expect("valid endpoint configuration");
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 2)), Ok(None));
    assert_eq!(
        device.handle_packet(&data(DataPid::Data2, vec![])),
        Err(HighSpeedBulkOutDeviceError::Endpoint(
            HighSpeedBulkOutError::UnsupportedDataPid(DataPid::Data2)
        )),
        "the device reports unsupported data PIDs from its endpoint"
    );
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 2)), Ok(None));
    assert_eq!(
        device.handle_packet(&data(
            DataPid::Data0,
            vec![0; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1],
        )),
        Err(HighSpeedBulkOutDeviceError::Endpoint(
            HighSpeedBulkOutError::PayloadTooLarge {
                length: HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1,
                maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
            }
        )),
        "the device reports packets larger than the endpoint maximum"
    );
}
