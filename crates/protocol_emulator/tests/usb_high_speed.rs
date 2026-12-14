// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks public packet-level USB 2.0 High-Speed endpoint and host APIs.

// Test assertions use expect and panic; these are permitted only in integration tests.
#![allow(clippy::expect_used, clippy::panic)]

use std::num::NonZeroUsize;

use protocol_emulator::usb::high_speed::{
    HIGH_SPEED_BULK_MAX_PACKET_SIZE, HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
    HIGH_SPEED_ISOCHRONOUS_MAX_PACKET_SIZE, HighSpeedBulkDevice, HighSpeedBulkDeviceError,
    HighSpeedBulkInDevice, HighSpeedBulkInDeviceError, HighSpeedBulkInEndpoint,
    HighSpeedBulkInError, HighSpeedBulkInHost, HighSpeedBulkInHostError,
    HighSpeedBulkInHostProgress, HighSpeedBulkOutDevice, HighSpeedBulkOutDeviceError,
    HighSpeedBulkOutEndpoint, HighSpeedBulkOutError, HighSpeedBulkOutHost,
    HighSpeedBulkOutHostError, HighSpeedBulkOutHostProgress, HighSpeedControlDevice,
    HighSpeedControlDeviceError, HighSpeedDevice, HighSpeedDeviceError, HighSpeedHost,
    HighSpeedInEndpointError, HighSpeedInterruptInDevice, HighSpeedInterruptInDeviceError,
    HighSpeedInterruptInEndpoint, HighSpeedInterruptInHost, HighSpeedInterruptInHostError,
    HighSpeedInterruptInHostProgress, HighSpeedInterruptOutDevice, HighSpeedInterruptOutEndpoint,
    HighSpeedInterruptOutError, HighSpeedInterruptOutHost, HighSpeedInterruptOutHostError,
    HighSpeedInterruptOutHostProgress, HighSpeedIsochronousEndpointError,
    HighSpeedIsochronousInEndpoint, HighSpeedIsochronousOutEndpoint, HighSpeedMicroframe,
    HighSpeedPeriodicTransferError,
};
use protocol_emulator::usb::{
    Address, DataPid, Endpoint, EndpointDirection, EndpointTransferType, EnumerationError,
    HandshakePid, HostTransactionResponse, TokenPid, UsbPacket, UsbPacketBus,
};

fn token(pid: TokenPid, address: u8, endpoint: u8) -> UsbPacket {
    UsbPacket::token(pid, address, endpoint).expect("valid token fields")
}

fn ping() -> UsbPacket {
    token(TokenPid::Ping, 3, 2)
}

const fn data(pid: DataPid, payload: Vec<u8>) -> UsbPacket {
    UsbPacket::data(pid, payload)
}

const fn transfer_length(length: usize) -> NonZeroUsize {
    NonZeroUsize::new(length).expect("transfer lengths are nonzero")
}

fn configuration_with_descriptors(interface_count: u8, descriptors: &[u8]) -> Vec<u8> {
    let total_length = u16::try_from(9 + descriptors.len()).expect("descriptor length fits u16");
    let mut configuration = vec![9, 2, 0, 0, interface_count, 1, 0, 0x80, 50];
    configuration[2..4].copy_from_slice(&total_length.to_le_bytes());
    configuration.extend_from_slice(descriptors);
    configuration
}

const fn high_speed_device_descriptor() -> [u8; 18] {
    [
        18, 1, 0, 2, 0, 0, 0, 64, 0x34, 0x12, 0x78, 0x56, 0, 1, 0, 0, 0, 1,
    ]
}

fn high_speed_bulk_configuration() -> Vec<u8> {
    configuration_with_descriptors(
        1,
        &[
            9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 0x01, 2, 0, 2, 0, 7, 5, 0x81, 2, 0, 2, 0, 9, 4, 0,
            1, 1, 0xff, 0, 0, 0, 7, 5, 0x82, 2, 0, 2, 0,
        ],
    )
}

fn high_speed_interrupt_configuration(endpoint_address: u8, maximum_packet_size: u16) -> Vec<u8> {
    high_speed_interrupt_configuration_with_interval(endpoint_address, maximum_packet_size, 4)
}

fn high_speed_interrupt_configuration_with_interval(
    endpoint_address: u8,
    maximum_packet_size: u16,
    interval: u8,
) -> Vec<u8> {
    let [packet_size_low, packet_size_high] = maximum_packet_size.to_le_bytes();
    configuration_with_descriptors(
        1,
        &[
            9,
            4,
            0,
            0,
            1,
            0xff,
            0,
            0,
            0,
            7,
            5,
            endpoint_address,
            3,
            packet_size_low,
            packet_size_high,
            interval,
        ],
    )
}

fn high_speed_isochronous_configuration(endpoint_address: u8, maximum_packet_size: u16) -> Vec<u8> {
    high_speed_isochronous_configuration_with_interval(endpoint_address, maximum_packet_size, 1)
}

fn high_speed_isochronous_configuration_with_transactions(
    endpoint_address: u8,
    maximum_packet_size: u16,
    transactions: u16,
) -> Vec<u8> {
    high_speed_isochronous_configuration_with_interval_and_transactions(
        endpoint_address,
        maximum_packet_size | ((transactions - 1) << 11),
        1,
    )
}

fn high_speed_isochronous_configuration_with_interval_and_transactions(
    endpoint_address: u8,
    encoded_packet_size: u16,
    interval: u8,
) -> Vec<u8> {
    let [packet_size_low, packet_size_high] = encoded_packet_size.to_le_bytes();
    configuration_with_descriptors(
        1,
        &[
            9,
            4,
            0,
            0,
            1,
            0xff,
            0,
            0,
            0,
            7,
            5,
            endpoint_address,
            1,
            packet_size_low,
            packet_size_high,
            interval,
        ],
    )
}

fn high_speed_isochronous_configuration_with_interval(
    endpoint_address: u8,
    maximum_packet_size: u16,
    interval: u8,
) -> Vec<u8> {
    let [packet_size_low, packet_size_high] = maximum_packet_size.to_le_bytes();
    configuration_with_descriptors(
        1,
        &[
            9,
            4,
            0,
            0,
            1,
            0xff,
            0,
            0,
            0,
            7,
            5,
            endpoint_address,
            1,
            packet_size_low,
            packet_size_high,
            interval,
        ],
    )
}

struct OversizedDataBus;

impl UsbPacketBus for OversizedDataBus {
    type Error = std::convert::Infallible;

    fn exchange(&mut self, _packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        Ok(Some(data(DataPid::Data0, vec![0xF1, 0xF2])))
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

struct FailingPacketBus;

impl UsbPacketBus for FailingPacketBus {
    type Error = std::io::Error;

    fn exchange(&mut self, _packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "test packet transport failure",
        ))
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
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

#[test]
fn host_validates_its_address_and_endpoint() {
    assert_eq!(
        HighSpeedBulkOutHost::new(128, 2).err(),
        Some(HighSpeedBulkOutHostError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        )),
        "the host address must fit the seven-bit token field"
    );
    assert_eq!(
        HighSpeedBulkOutHost::new(7, 16).err(),
        Some(HighSpeedBulkOutHostError::Packet(
            protocol_emulator::usb::PacketError::EndpointOutOfRange(16)
        )),
        "the host endpoint must fit the four-bit token field"
    );
}

#[test]
fn host_sends_zero_length_packets_and_keeps_toggle_between_transfers() {
    let mut host = HighSpeedBulkOutHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(
        host.start_transfer(vec![0x5A]),
        Ok(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data0, vec![0x5A]),
        ]),
        "a new endpoint starts with DATA0"
    );
    assert_eq!(
        host.start_transfer(vec![]),
        Err(HighSpeedBulkOutHostError::TransferInProgress),
        "a second transfer cannot replace a pending transaction"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Complete),
        "ACK completes the one-packet transfer"
    );
    assert_eq!(
        host.start_transfer(vec![]),
        Ok(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data1, vec![]),
        ]),
        "an empty transfer sends a zero-length packet and keeps the endpoint toggle"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Complete),
        "ACK completes a zero-length transfer"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(HighSpeedBulkOutHostError::NoTransferInProgress),
        "responses without an active transfer are rejected"
    );
}

#[test]
fn host_retries_nak_and_waits_for_ping_after_nyet() {
    let mut host = HighSpeedBulkOutHost::new(7, 2).expect("valid host endpoint");
    let payload = vec![0xA5; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1];
    let first_transaction = vec![
        token(TokenPid::Out, 7, 2),
        data(DataPid::Data0, vec![0xA5; HIGH_SPEED_BULK_MAX_PACKET_SIZE]),
    ];
    assert_eq!(
        host.start_transfer(payload),
        Ok(first_transaction.clone()),
        "the host splits a transfer at the 512-byte endpoint limit"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(
            first_transaction.clone()
        )),
        "OUT NAK retries the same DATA PID and payload"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::token(TokenPid::Out, 7, 2).expect("valid token")),
        Err(HighSpeedBulkOutHostError::UnexpectedPacket),
        "a token packet is not a device handshake response"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nyet)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![token(
            TokenPid::Ping,
            7,
            2
        )])),
        "NYET accepts the current packet and requires PING before the next"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nyet)),
        Err(HighSpeedBulkOutHostError::UnexpectedHandshake(
            HandshakePid::Nyet
        )),
        "NYET is not a valid PING response"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![token(
            TokenPid::Ping,
            7,
            2
        )])),
        "PING NAK repeats PING without advancing the transfer"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data1, vec![0xA5]),
        ])),
        "PING ACK permits the next packet with the toggled DATA1 PID"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Complete),
        "the final ACK completes the segmented transfer"
    );
}

#[test]
fn host_stall_ends_the_transfer_without_advancing_the_data_toggle() {
    let mut host = HighSpeedBulkOutHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(
        host.start_transfer(vec![0x11]),
        Ok(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data0, vec![0x11]),
        ])
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Stall)),
        Err(HighSpeedBulkOutHostError::Stalled),
        "STALL terminates the active transfer"
    );
    assert_eq!(
        host.start_transfer(vec![0x22]),
        Ok(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data0, vec![0x22]),
        ]),
        "a stalled transaction does not advance the DATA toggle"
    );
}

#[test]
fn host_and_device_complete_a_ping_throttled_multi_packet_transfer() {
    let mut host = HighSpeedBulkOutHost::new(7, 2).expect("valid host endpoint");
    let mut device = HighSpeedBulkOutDevice::new(7, 2, 1).expect("valid device endpoint");
    let initial_packets = host
        .start_transfer(vec![0x3C; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1])
        .expect("the host starts a transfer");
    assert_eq!(
        device.handle_packet(&initial_packets[0]),
        Ok(None),
        "the device receives the OUT token"
    );
    let first_response = device
        .handle_packet(&initial_packets[1])
        .expect("the device processes DATA0");
    assert_eq!(
        first_response,
        Some(UsbPacket::handshake(HandshakePid::Nyet)),
        "the full one-packet buffer accepts data and requests PING flow control"
    );
    assert_eq!(
        host.handle_response(&first_response.expect("the endpoint responds to DATA")),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![token(
            TokenPid::Ping,
            7,
            2,
        )])),
        "the host polls readiness after NYET"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 2)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nak))),
        "the device is not ready while its only slot is occupied"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![token(
            TokenPid::Ping,
            7,
            2,
        )])),
        "the host retries readiness polling"
    );
    assert_eq!(
        device.pop_received_payload(),
        Some(vec![0x3C; HIGH_SPEED_BULK_MAX_PACKET_SIZE])
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 2)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "the endpoint becomes ready after the application consumes a packet"
    );
    let next_packets = match host
        .handle_response(&UsbPacket::handshake(HandshakePid::Ack))
        .expect("PING ACK permits another transaction")
    {
        HighSpeedBulkOutHostProgress::Transmit(packets) => packets,
        HighSpeedBulkOutHostProgress::Complete => panic!("the transfer still has one byte"),
        _ => panic!("the host returned an unknown progress state"),
    };
    assert_eq!(
        device.handle_packet(&next_packets[0]),
        Ok(None),
        "the device receives the second OUT token"
    );
    assert_eq!(
        device.handle_packet(&next_packets[1]),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nyet))),
        "the endpoint accepts the final DATA1 packet"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nyet)),
        Ok(HighSpeedBulkOutHostProgress::Complete),
        "NYET still completes the transfer when the final packet was accepted"
    );
    assert_eq!(device.pop_received_payload(), Some(vec![0x3C]));
}

#[test]
fn bulk_in_endpoint_bounds_the_queue_and_repeats_data_until_ack() {
    let mut endpoint = HighSpeedBulkInEndpoint::new(1).expect("one transmit slot is valid");
    assert_eq!(
        endpoint.buffer_capacity(),
        1,
        "capacity is measured in packets"
    );
    assert_eq!(
        HighSpeedBulkInEndpoint::new(0).err(),
        Some(HighSpeedBulkInError::InvalidBufferCapacity),
        "the endpoint needs at least one transmit slot"
    );
    assert_eq!(
        endpoint.enqueue_payload(&[0; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1]),
        Err(HighSpeedBulkInError::PayloadTooLarge {
            length: HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1,
            maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
        }),
        "bulk IN payloads cannot exceed 512 bytes"
    );
    assert_eq!(
        endpoint.receive_in_token(&token(TokenPid::Out, 3, 2)),
        Err(HighSpeedBulkInError::NotInToken),
        "only an IN token can request endpoint data"
    );
    assert_eq!(
        endpoint.receive_ack(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(HighSpeedBulkInError::AckWithoutPendingData),
        "an unsolicited ACK cannot advance the DATA toggle"
    );
    assert_eq!(
        endpoint.receive_ack(&token(TokenPid::In, 3, 2)),
        Err(HighSpeedBulkInError::NotHandshake),
        "an IN token is not a host acknowledgement"
    );
    assert_eq!(endpoint.enqueue_payload(&[]), Ok(()));
    assert_eq!(
        endpoint.enqueue_payload(&[1]),
        Err(HighSpeedBulkInError::BufferFull),
        "the bounded queue refuses an additional packet"
    );
    let in_token = token(TokenPid::In, 3, 2);
    assert_eq!(
        endpoint.receive_in_token(&in_token),
        Ok(data(DataPid::Data0, vec![])),
        "the first queued payload is sent as DATA0"
    );
    assert_eq!(
        endpoint.receive_in_token(&in_token),
        Ok(data(DataPid::Data0, vec![])),
        "an unacknowledged packet is retransmitted with the same toggle"
    );
    assert_eq!(
        endpoint.receive_ack(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkInError::UnexpectedHandshake(HandshakePid::Nak)),
        "only ACK can retire the transmitted packet"
    );
    assert_eq!(
        endpoint.receive_ack(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(()),
        "ACK retires the queued packet"
    );
    assert_eq!(endpoint.expected_data_pid(), DataPid::Data1);
    assert_eq!(
        endpoint.receive_in_token(&in_token),
        Ok(UsbPacket::handshake(HandshakePid::Nak)),
        "an empty transmit queue responds with NAK"
    );
    endpoint.set_halted(true);
    assert_eq!(endpoint.enqueue_payload(&[0xA5]), Ok(()));
    assert_eq!(
        endpoint.receive_in_token(&in_token),
        Ok(UsbPacket::handshake(HandshakePid::Stall)),
        "a halted endpoint responds with STALL"
    );
    endpoint.set_halted(false);
    assert_eq!(endpoint.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        endpoint.receive_in_token(&in_token),
        Ok(data(DataPid::Data0, vec![0xA5])),
        "clearing halt resets the DATA toggle and retains queued data"
    );
}

#[test]
fn interrupt_in_endpoint_supports_1024_byte_packets_and_ack_toggles() {
    let mut endpoint = HighSpeedInterruptInEndpoint::new(1).expect("one packet slot is valid");
    assert_eq!(endpoint.buffer_capacity(), 1);
    assert_eq!(endpoint.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        endpoint.enqueue_payload(&vec![0xA5; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE]),
        Ok(())
    );
    assert_eq!(
        endpoint.enqueue_payload(&[0; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1]),
        Err(HighSpeedInEndpointError::PayloadTooLarge {
            length: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1,
            maximum: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
        })
    );

    let in_token = token(TokenPid::In, 3, 2);
    let packet = data(
        DataPid::Data0,
        vec![0xA5; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE],
    );
    assert_eq!(endpoint.receive_in_token(&in_token), Ok(packet.clone()));
    assert_eq!(endpoint.receive_in_token(&in_token), Ok(packet));
    assert_eq!(
        endpoint.receive_ack(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(())
    );
    assert_eq!(endpoint.expected_data_pid(), DataPid::Data1);
    assert_eq!(endpoint.buffered_packet_count(), 0);
}

#[test]
fn interrupt_in_host_schedules_one_poll_and_suppresses_duplicate_payloads() {
    let mut host = HighSpeedInterruptInHost::new(7, 3).expect("valid interrupt endpoint");
    assert_eq!(host.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        host.poll(),
        Ok(token(TokenPid::In, 7, 3)),
        "one polling opportunity emits one IN token"
    );
    assert_eq!(
        host.poll(),
        Err(HighSpeedInterruptInHostError::PollInProgress),
        "a second poll cannot start before the response arrives"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedInterruptInHostProgress::NoData),
        "NAK ends this opportunity instead of causing an immediate retry"
    );

    assert_eq!(host.poll(), Ok(token(TokenPid::In, 7, 3)));
    assert_eq!(
        host.handle_response(&data(DataPid::Data0, vec![0xA5])),
        Ok(HighSpeedInterruptInHostProgress::Data {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
            payload: vec![0xA5],
        })
    );
    assert_eq!(host.expected_data_pid(), DataPid::Data1);

    assert_eq!(host.poll(), Ok(token(TokenPid::In, 7, 3)));
    assert_eq!(
        host.handle_response(&data(DataPid::Data0, vec![0xA5])),
        Ok(HighSpeedInterruptInHostProgress::Duplicate {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
        })
    );
    assert_eq!(host.expected_data_pid(), DataPid::Data1);
    assert_eq!(host.poll(), Ok(token(TokenPid::In, 7, 3)));
    assert_eq!(
        host.handle_response(&data(DataPid::Data1, vec![0x5A])),
        Ok(HighSpeedInterruptInHostProgress::Data {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
            payload: vec![0x5A],
        })
    );
}

#[test]
fn interrupt_in_host_validates_responses_and_can_reset_its_toggle() {
    assert_eq!(
        HighSpeedInterruptInHost::new(128, 3).err(),
        Some(HighSpeedInterruptInHostError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        ))
    );
    assert_eq!(
        HighSpeedInterruptInHost::new(7, 16).err(),
        Some(HighSpeedInterruptInHostError::Packet(
            protocol_emulator::usb::PacketError::EndpointOutOfRange(16)
        ))
    );

    let mut host = HighSpeedInterruptInHost::new(7, 3).expect("valid interrupt endpoint");
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedInterruptInHostError::NoPollInProgress)
    );
    assert_eq!(host.poll(), Ok(token(TokenPid::In, 7, 3)));
    assert_eq!(
        host.handle_response(&token(TokenPid::Out, 7, 3)),
        Err(HighSpeedInterruptInHostError::UnexpectedPacket)
    );
    assert_eq!(
        host.handle_response(&data(DataPid::Data2, vec![])),
        Err(HighSpeedInterruptInHostError::UnsupportedDataPid(
            DataPid::Data2
        ))
    );
    assert_eq!(
        host.handle_response(&data(
            DataPid::Data0,
            vec![0; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1],
        )),
        Err(HighSpeedInterruptInHostError::PayloadTooLarge {
            length: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1,
            maximum: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
        })
    );
    assert_eq!(
        host.handle_response(&data(DataPid::Data0, vec![])),
        Ok(HighSpeedInterruptInHostProgress::Data {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
            payload: vec![],
        })
    );
    assert_eq!(host.expected_data_pid(), DataPid::Data1);

    assert_eq!(host.poll(), Ok(token(TokenPid::In, 7, 3)));
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nyet)),
        Err(HighSpeedInterruptInHostError::UnexpectedHandshake(
            HandshakePid::Nyet
        ))
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Stall)),
        Err(HighSpeedInterruptInHostError::Stalled)
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedInterruptInHostError::NoPollInProgress)
    );

    assert_eq!(host.poll(), Ok(token(TokenPid::In, 7, 3)));
    host.reset_data_toggle();
    assert_eq!(host.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedInterruptInHostError::NoPollInProgress)
    );
}

#[test]
fn interrupt_in_device_routes_packets_and_waits_for_ack_before_retiring_them() {
    assert_eq!(
        HighSpeedInterruptInDevice::new(128, 3, 1).err(),
        Some(HighSpeedInterruptInDeviceError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        ))
    );
    assert_eq!(
        HighSpeedInterruptInDevice::new(7, 16, 1).err(),
        Some(HighSpeedInterruptInDeviceError::Packet(
            protocol_emulator::usb::PacketError::EndpointOutOfRange(16)
        ))
    );
    assert_eq!(
        HighSpeedInterruptInDevice::new(7, 3, 0).err(),
        Some(HighSpeedInterruptInDeviceError::Endpoint(
            HighSpeedInEndpointError::InvalidBufferCapacity
        ))
    );
    let mut device = HighSpeedInterruptInDevice::new(7, 3, 1).expect("valid interrupt endpoint");
    let payload = vec![0x5A; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE];
    assert_eq!(device.enqueue_payload(&payload), Ok(()));
    device.set_halted(true);
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 3)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    device.set_halted(false);
    assert_eq!(
        device.enqueue_payload(&[0; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1]),
        Err(HighSpeedInterruptInDeviceError::Endpoint(
            HighSpeedInEndpointError::PayloadTooLarge {
                length: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1,
                maximum: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
            }
        ))
    );

    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 8, 3)),
        Ok(None),
        "tokens for another address do not reach this endpoint"
    );
    let in_token = token(TokenPid::In, 7, 3);
    let packet = data(DataPid::Data0, payload);
    assert_eq!(device.handle_packet(&in_token), Ok(Some(packet.clone())));
    assert_eq!(device.handle_packet(&in_token), Ok(Some(packet)));
    assert_eq!(device.buffered_packet_count(), 1);
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    assert_eq!(device.buffered_packet_count(), 0);
    assert_eq!(
        device.handle_packet(&in_token),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nak)))
    );
}

#[test]
fn bulk_in_device_routes_one_endpoint_and_retires_data_only_on_host_ack() {
    assert_eq!(
        HighSpeedBulkInDevice::new(128, 2, 1).err(),
        Some(HighSpeedBulkInDeviceError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        )),
        "the device address must fit the token field"
    );
    assert_eq!(
        HighSpeedBulkInDevice::new(7, 16, 1).err(),
        Some(HighSpeedBulkInDeviceError::Packet(
            protocol_emulator::usb::PacketError::EndpointOutOfRange(16)
        )),
        "the endpoint number must fit the token field"
    );
    assert_eq!(
        HighSpeedBulkInDevice::new(7, 2, 0).err(),
        Some(HighSpeedBulkInDeviceError::Endpoint(
            HighSpeedBulkInError::InvalidBufferCapacity
        )),
        "the device requires at least one transmit slot"
    );
    let mut device = HighSpeedBulkInDevice::new(7, 2, 1).expect("valid device endpoint");
    assert_eq!(
        device.enqueue_payload(&[0x5A; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1]),
        Err(HighSpeedBulkInDeviceError::Endpoint(
            HighSpeedBulkInError::PayloadTooLarge {
                length: HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1,
                maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
            }
        )),
        "the device exposes endpoint payload validation"
    );
    assert_eq!(device.enqueue_payload(&[0x11]), Ok(()));
    assert_eq!(
        device.enqueue_payload(&[0x22]),
        Err(HighSpeedBulkInDeviceError::Endpoint(
            HighSpeedBulkInError::BufferFull
        )),
        "the device exposes bounded transmit buffering"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 8, 2)),
        Ok(None),
        "the device ignores a token for another address"
    );
    let in_token = token(TokenPid::In, 7, 2);
    assert_eq!(
        device.handle_packet(&in_token),
        Ok(Some(data(DataPid::Data0, vec![0x11]))),
        "the addressed IN token receives the queued DATA0"
    );
    assert_eq!(
        device.handle_packet(&in_token),
        Ok(Some(data(DataPid::Data0, vec![0x11]))),
        "a lost ACK causes the device to return the same DATA0 again"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "host ACK retires the queued packet without a device reply"
    );
    assert_eq!(device.buffered_packet_count(), 0);
    assert_eq!(
        device.handle_packet(&in_token),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nak))),
        "the endpoint NAKs when no payload is queued"
    );
    device.set_halted(true);
    assert_eq!(
        device.handle_packet(&in_token),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "a halted device endpoint stalls IN requests"
    );
    device.set_halted(false);
    assert_eq!(device.enqueue_payload(&[0x33]), Ok(()));
    assert_eq!(
        device.handle_packet(&in_token),
        Ok(Some(data(DataPid::Data0, vec![0x33]))),
        "clearing halt restarts the endpoint at DATA0"
    );
}

#[test]
fn host_ack_segments_three_packets_and_toggles_each_accepted_packet() {
    let mut host = HighSpeedBulkOutHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(
        host.start_transfer(vec![0xC3; 2 * HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1]),
        Ok(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data0, vec![0xC3; HIGH_SPEED_BULK_MAX_PACKET_SIZE]),
        ]),
        "the first packet holds 512 bytes"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data1, vec![0xC3; HIGH_SPEED_BULK_MAX_PACKET_SIZE]),
        ])),
        "ACK advances to the second DATA1 packet"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data0, vec![0xC3]),
        ])),
        "ACK advances to the final DATA0 packet"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Complete),
        "the final ACK completes the transfer"
    );
}

#[test]
fn host_stall_during_ping_wait_ends_transfer_after_advancing_toggle() {
    let mut host = HighSpeedBulkOutHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(
        host.start_transfer(vec![0xA5; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1])
            .map(|_| ()),
        Ok(()),
        "the host starts a transfer"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nyet)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![token(
            TokenPid::Ping,
            7,
            2,
        )])),
        "NYET enters the PING wait phase"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Stall)),
        Err(HighSpeedBulkOutHostError::Stalled),
        "STALL while waiting for PING ends the transfer"
    );
    assert_eq!(
        host.start_transfer(vec![0x11]),
        Ok(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data1, vec![0x11]),
        ]),
        "the accepted packet advances the toggle even when the next PING stalls"
    );
}

#[test]
fn bulk_in_device_ignores_non_in_packets_for_its_endpoint() {
    let mut device = HighSpeedBulkInDevice::new(7, 2, 1).expect("valid device endpoint");
    assert_eq!(device.enqueue_payload(&[0x44]), Ok(()));
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 2)),
        Ok(None),
        "an IN-only endpoint ignores an addressed OUT token"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::sof(1).expect("valid frame")),
        Ok(None),
        "an SOF packet does not consume queued IN data"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0x55])),
        Ok(None),
        "a DATA packet from the host does not consume queued IN data"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "an ACK without a preceding IN response is ignored"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 2)),
        Ok(Some(data(DataPid::Data0, vec![0x44]))),
        "the queued payload remains available after unrelated packets"
    );
}

#[test]
fn bulk_in_host_validates_response_order_and_retries_nak() {
    assert_eq!(
        HighSpeedBulkInHost::new(128, 2).err(),
        Some(HighSpeedBulkInHostError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        )),
        "the host address must fit the token field"
    );
    assert_eq!(
        HighSpeedBulkInHost::new(7, 16).err(),
        Some(HighSpeedBulkInHostError::Packet(
            protocol_emulator::usb::PacketError::EndpointOutOfRange(16)
        )),
        "the host endpoint must fit the token field"
    );
    let mut host = HighSpeedBulkInHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(HighSpeedBulkInHostError::NoTransferInProgress),
        "a response without an active IN request is rejected"
    );
    let in_token = token(TokenPid::In, 7, 2);
    assert_eq!(
        host.start_transfer(transfer_length(8)),
        Ok(vec![in_token.clone()]),
        "the first read sends an IN token"
    );
    assert_eq!(
        host.start_transfer(transfer_length(1)),
        Err(HighSpeedBulkInHostError::TransferInProgress),
        "an active read cannot be replaced"
    );
    assert_eq!(
        host.handle_response(&token(TokenPid::Out, 7, 2)),
        Err(HighSpeedBulkInHostError::UnexpectedPacket),
        "a token is not a valid device response"
    );
    assert_eq!(
        host.handle_response(&data(DataPid::Data2, vec![])),
        Err(HighSpeedBulkInHostError::UnsupportedDataPid(DataPid::Data2)),
        "bulk IN accepts only DATA0 and DATA1"
    );
    assert_eq!(
        host.handle_response(&data(
            DataPid::Data0,
            vec![0; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1],
        )),
        Err(HighSpeedBulkInHostError::PayloadTooLarge {
            length: HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1,
            maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
        }),
        "oversized device packets are rejected"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(HighSpeedBulkInHostError::UnexpectedHandshake(
            HandshakePid::Ack
        )),
        "ACK is not a valid response to an IN token"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedBulkInHostProgress::Transmit(vec![in_token])),
        "NAK retries the same IN token"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Stall)),
        Err(HighSpeedBulkInHostError::Stalled),
        "STALL terminates the active read"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkInHostError::NoTransferInProgress),
        "responses after STALL are rejected"
    );
}

#[test]
fn bulk_in_host_receives_full_then_short_packet_and_acks_each() {
    let mut host = HighSpeedBulkInHost::new(7, 2).expect("valid host endpoint");
    let mut device = HighSpeedBulkInDevice::new(7, 2, 2).expect("valid device endpoint");
    assert_eq!(
        device.enqueue_payload(&[0xA1; HIGH_SPEED_BULK_MAX_PACKET_SIZE]),
        Ok(())
    );
    assert_eq!(device.enqueue_payload(&[0xB2]), Ok(()));
    assert_eq!(
        host.start_transfer(transfer_length(HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1)),
        Ok(vec![token(TokenPid::In, 7, 2)]),
        "the host starts a 513-byte read with an IN token"
    );
    let first_response = device
        .handle_packet(&token(TokenPid::In, 7, 2))
        .expect("the device handles the first IN")
        .expect("the endpoint has data");
    assert_eq!(
        first_response,
        data(DataPid::Data0, vec![0xA1; HIGH_SPEED_BULK_MAX_PACKET_SIZE]),
        "the endpoint begins with DATA0 and sends one full packet"
    );
    assert_eq!(
        host.handle_response(&first_response),
        Ok(HighSpeedBulkInHostProgress::Transmit(vec![
            UsbPacket::handshake(HandshakePid::Ack),
            token(TokenPid::In, 7, 2),
        ])),
        "the host ACKs the full packet and immediately requests the next"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the device retires DATA0 after host ACK"
    );
    let second_response = device
        .handle_packet(&token(TokenPid::In, 7, 2))
        .expect("the device handles the second IN")
        .expect("the endpoint has its final byte");
    assert_eq!(
        second_response,
        data(DataPid::Data1, vec![0xB2]),
        "the next packet toggles to DATA1"
    );
    let mut expected_payload = vec![0xA1; HIGH_SPEED_BULK_MAX_PACKET_SIZE];
    expected_payload.push(0xB2);
    assert_eq!(
        host.handle_response(&second_response),
        Ok(HighSpeedBulkInHostProgress::Complete {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
            payload: expected_payload,
            overflow: false,
        }),
        "the short final packet completes the read and is ACKed"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the device retires the final DATA1 packet after ACK"
    );
    assert_eq!(device.buffered_packet_count(), 0);
}

#[test]
fn bulk_in_host_acknowledges_duplicates_without_delivering_them_twice() {
    let mut host = HighSpeedBulkInHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(
        host.start_transfer(transfer_length(600)),
        Ok(vec![token(TokenPid::In, 7, 2)])
    );
    assert_eq!(
        host.handle_response(&data(
            DataPid::Data0,
            vec![0x11; HIGH_SPEED_BULK_MAX_PACKET_SIZE],
        )),
        Ok(HighSpeedBulkInHostProgress::Transmit(vec![
            UsbPacket::handshake(HandshakePid::Ack),
            token(TokenPid::In, 7, 2),
        ])),
        "the first full DATA0 is retained and acknowledged"
    );
    assert_eq!(
        host.handle_response(&data(
            DataPid::Data0,
            vec![0x11; HIGH_SPEED_BULK_MAX_PACKET_SIZE],
        )),
        Ok(HighSpeedBulkInHostProgress::Transmit(vec![
            UsbPacket::handshake(HandshakePid::Ack),
            token(TokenPid::In, 7, 2),
        ])),
        "a repeated DATA0 is ACKed but does not extend the receive buffer"
    );
    let mut expected_payload = vec![0x11; HIGH_SPEED_BULK_MAX_PACKET_SIZE];
    expected_payload.extend_from_slice(&[0x22; 200]);
    assert_eq!(
        host.handle_response(&data(DataPid::Data1, vec![0x22; 200])),
        Ok(HighSpeedBulkInHostProgress::Complete {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
            payload: expected_payload,
            overflow: true,
        }),
        "the short DATA1 completes and reports packet-boundary overflow"
    );
}

#[test]
fn bulk_in_host_completes_and_acks_a_zero_length_packet() {
    let mut host = HighSpeedBulkInHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(
        host.start_transfer(transfer_length(32)),
        Ok(vec![token(TokenPid::In, 7, 2)])
    );
    assert_eq!(
        host.handle_response(&data(DataPid::Data0, vec![])),
        Ok(HighSpeedBulkInHostProgress::Complete {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
            payload: vec![],
            overflow: false,
        }),
        "a zero-length packet terminates a bulk IN read"
    );
}

#[test]
fn bulk_out_host_stops_after_the_configured_nak_retries() {
    let mut host = HighSpeedBulkOutHost::with_retry_limit(7, 2, 1)
        .expect("valid host endpoint and retry limit");
    let initial = host
        .start_transfer(vec![0xA5; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1])
        .expect("host starts the segmented transfer");
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(initial.clone())),
        "one configured retransmission is allowed for the first packet"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data1, vec![0xA5]),
        ])),
        "accepting a packet advances the toggle and resets its retry budget"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![
            token(TokenPid::Out, 7, 2),
            data(DataPid::Data1, vec![0xA5]),
        ])),
        "the next packet receives a fresh retry budget"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkOutHostError::RetryLimitExceeded { limit: 1 }),
        "a second NAK exceeds the configured retry limit"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkOutHostError::NoTransferInProgress),
        "retry-limit failure terminates the active transfer"
    );
}

#[test]
fn bulk_out_host_limits_ping_retries_after_nyet() {
    let mut host = HighSpeedBulkOutHost::with_retry_limit(7, 2, 0)
        .expect("valid host endpoint and retry limit");
    assert_eq!(
        host.start_transfer(vec![0xA5; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1])
            .map(|_| ()),
        Ok(()),
        "host starts the segmented transfer"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nyet)),
        Ok(HighSpeedBulkOutHostProgress::Transmit(vec![token(
            TokenPid::Ping,
            7,
            2,
        )])),
        "NYET enters the PING readiness phase"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkOutHostError::RetryLimitExceeded { limit: 0 }),
        "a zero retry limit stops after the first PING NAK"
    );
}

#[test]
fn bulk_in_host_stops_after_the_configured_nak_retries() {
    let mut host = HighSpeedBulkInHost::with_retry_limit(7, 2, 1)
        .expect("valid host endpoint and retry limit");
    let in_token = token(TokenPid::In, 7, 2);
    assert_eq!(
        host.start_transfer(transfer_length(32)),
        Ok(vec![in_token.clone()]),
        "host starts the IN transfer"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedBulkInHostProgress::Transmit(vec![in_token])),
        "one configured NAK retry is allowed"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkInHostError::RetryLimitExceeded { limit: 1 }),
        "a second NAK exceeds the retry limit"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkInHostError::NoTransferInProgress),
        "retry-limit failure terminates the active read"
    );
}

#[test]
fn bulk_in_host_does_not_finish_on_a_short_duplicate_packet() {
    let mut host = HighSpeedBulkInHost::new(7, 2).expect("valid host endpoint");
    assert_eq!(host.start_transfer(transfer_length(1)).map(|_| ()), Ok(()));
    assert!(matches!(
        host.handle_response(&data(DataPid::Data0, vec![0x11])),
        Ok(HighSpeedBulkInHostProgress::Complete { .. })
    ));
    assert_eq!(host.start_transfer(transfer_length(1)).map(|_| ()), Ok(()));
    assert_eq!(
        host.handle_response(&data(DataPid::Data0, vec![0x22])),
        Ok(HighSpeedBulkInHostProgress::Transmit(vec![
            UsbPacket::handshake(HandshakePid::Ack),
            token(TokenPid::In, 7, 2),
        ])),
        "a duplicate short packet is acknowledged but cannot complete the next read"
    );
    assert_eq!(
        host.handle_response(&data(DataPid::Data1, vec![0x33])),
        Ok(HighSpeedBulkInHostProgress::Complete {
            acknowledgement: UsbPacket::handshake(HandshakePid::Ack),
            payload: vec![0x33],
            overflow: false,
        }),
        "only the next expected DATA PID contributes to completion"
    );
}

#[test]
fn composite_bulk_device_routes_multiple_endpoint_directions() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_bulk_out_endpoint(1, 1)
        .expect("configure OUT endpoint 1");
    device
        .configure_bulk_out_endpoint(2, 1)
        .expect("configure OUT endpoint 2");
    device
        .configure_bulk_in_endpoint(1, 1)
        .expect("IN endpoint 1 can share a number with OUT endpoint 1");
    device
        .configure_bulk_in_endpoint(3, 1)
        .expect("configure IN endpoint 3");
    assert_eq!(
        device.endpoint_count(),
        4,
        "all four directions are configured"
    );
    device
        .enqueue_in_payload(1, &[0xA1])
        .expect("queue endpoint 1 IN payload");
    device
        .enqueue_in_payload(3, &[0xA3])
        .expect("queue endpoint 3 IN payload");

    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None),
        "OUT endpoint 1 accepts its token without responding yet"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xB1])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nyet))),
        "OUT endpoint 1 applies its own one-packet buffer flow control"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 2)),
        Ok(None),
        "OUT endpoint 2 accepts its independent token"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xB2])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nyet))),
        "OUT endpoint 2 maintains an independent DATA0 toggle and buffer"
    );
    assert_eq!(
        device.pop_received_payload(1),
        Ok(Some(vec![0xB1])),
        "endpoint 1 receives only its payload"
    );
    assert_eq!(
        device.pop_received_payload(2),
        Ok(Some(vec![0xB2])),
        "endpoint 2 receives only its payload"
    );

    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA1]))),
        "IN endpoint 1 returns its queued payload"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the host ACK retires endpoint 1 data"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 3)),
        Ok(Some(data(DataPid::Data0, vec![0xA3]))),
        "IN endpoint 3 has a separate initial DATA0 packet"
    );
}

#[test]
fn composite_bulk_device_rejects_invalid_or_duplicate_configuration() {
    assert_eq!(
        HighSpeedBulkDevice::new(128).err(),
        Some(HighSpeedBulkDeviceError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        )),
        "device addresses must fit the token field"
    );
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    assert_eq!(
        device.configure_bulk_in_endpoint(0, 1),
        Err(HighSpeedBulkDeviceError::EndpointZero),
        "endpoint zero remains reserved for control transfers"
    );
    assert_eq!(
        device.configure_bulk_out_endpoint(16, 1),
        Err(HighSpeedBulkDeviceError::Packet(
            protocol_emulator::usb::PacketError::EndpointOutOfRange(16)
        )),
        "endpoint numbers must fit the token field"
    );
    assert_eq!(
        device.configure_bulk_out_endpoint(1, 0),
        Err(HighSpeedBulkDeviceError::OutEndpoint(
            HighSpeedBulkOutDeviceError::Endpoint(HighSpeedBulkOutError::InvalidBufferCapacity)
        )),
        "an OUT endpoint requires a receive slot"
    );
    device
        .configure_bulk_out_endpoint(1, 1)
        .expect("configure OUT endpoint 1");
    assert_eq!(
        device.configure_bulk_out_endpoint(1, 1),
        Err(HighSpeedBulkDeviceError::EndpointAlreadyConfigured {
            endpoint: 1,
            direction: EndpointDirection::Out,
        }),
        "a direction cannot be configured twice for one endpoint number"
    );
    assert_eq!(
        device.configure_bulk_in_endpoint(2, 0),
        Err(HighSpeedBulkDeviceError::InEndpoint(
            HighSpeedBulkInDeviceError::Endpoint(HighSpeedBulkInError::InvalidBufferCapacity)
        )),
        "an IN endpoint requires a transmit slot"
    );
    device
        .configure_bulk_in_endpoint(2, 1)
        .expect("configure IN endpoint 2");
    assert_eq!(
        device.enqueue_in_payload(2, &[0; HIGH_SPEED_BULK_MAX_PACKET_SIZE]),
        Ok(()),
        "an endpoint accepts one maximum-sized packet"
    );
    assert_eq!(
        device.enqueue_in_payload(2, &[0x44]),
        Err(HighSpeedBulkDeviceError::InEndpoint(
            HighSpeedBulkInDeviceError::Endpoint(HighSpeedBulkInError::BufferFull)
        )),
        "a full IN queue rejects another payload"
    );
    assert_eq!(
        device.enqueue_in_payload(2, &[0; HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1]),
        Err(HighSpeedBulkDeviceError::InEndpoint(
            HighSpeedBulkInDeviceError::Endpoint(HighSpeedBulkInError::PayloadTooLarge {
                length: HIGH_SPEED_BULK_MAX_PACKET_SIZE + 1,
                maximum: HIGH_SPEED_BULK_MAX_PACKET_SIZE,
            })
        )),
        "the composite device propagates oversized IN payload errors"
    );
    assert_eq!(
        device.enqueue_in_payload(3, &[0x44]),
        Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
            endpoint: 3,
            direction: EndpointDirection::In,
        }),
        "payloads cannot be queued to an unconfigured direction"
    );
    assert_eq!(
        device.set_halted(2, EndpointDirection::Out, true),
        Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
            endpoint: 2,
            direction: EndpointDirection::Out,
        }),
        "halt state cannot be changed for an unconfigured endpoint"
    );
}

#[test]
fn composite_bulk_device_acknowledges_only_the_matching_in_endpoint() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_bulk_in_endpoint(1, 1)
        .expect("configure IN endpoint 1");
    device
        .configure_bulk_in_endpoint(2, 1)
        .expect("configure IN endpoint 2");
    device
        .enqueue_in_payload(1, &[0x11])
        .expect("queue endpoint 1 payload");
    device
        .enqueue_in_payload(2, &[0x22])
        .expect("queue endpoint 2 payload");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0x11]))),
        "endpoint 1 starts its IN transaction"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 2)),
        Ok(Some(data(DataPid::Data0, vec![0x22]))),
        "a new endpoint token is routed independently"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the ACK belongs to endpoint 2, the current IN transaction"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0x11]))),
        "endpoint 1 retains its payload when endpoint 2 is acknowledged"
    );
}

#[test]
fn composite_bulk_device_clears_pending_ack_when_an_endpoint_is_halted() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_bulk_in_endpoint(1, 1)
        .expect("configure IN endpoint 1");
    device
        .enqueue_in_payload(1, &[0x11])
        .expect("queue endpoint payload");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0x11]))),
        "the endpoint begins an IN transaction"
    );
    assert_eq!(
        device.set_halted(1, EndpointDirection::Out, true),
        Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
            endpoint: 1,
            direction: EndpointDirection::Out,
        }),
        "an invalid direction cannot mutate an IN transaction"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the still-pending IN transaction accepts its ACK"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nak))),
        "the acknowledged payload was retired despite the invalid halt request"
    );
    device
        .enqueue_in_payload(1, &[0x22])
        .expect("queue a second endpoint payload");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data1, vec![0x22]))),
        "the next accepted packet uses DATA1"
    );
    assert_eq!(
        device.set_halted(1, EndpointDirection::In, true),
        Ok(()),
        "halting an endpoint cancels its pending acknowledgement state"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "an ACK after halt is not routed to a cleared transaction"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "a halted endpoint responds with STALL"
    );
    assert_eq!(
        device.set_halted(1, EndpointDirection::In, false),
        Ok(()),
        "clearing halt restarts the endpoint"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0x22]))),
        "the retained payload is retransmitted from DATA0"
    );
}

#[test]
fn composite_device_configures_default_bulk_endpoints_from_high_speed_descriptors() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_from_configuration_descriptor(&high_speed_bulk_configuration(), 1)
        .expect("valid High-Speed bulk descriptors");
    assert_eq!(
        device.endpoint_count(),
        2,
        "alternate setting zero is active"
    );

    device
        .enqueue_in_payload(1, &[0xA1])
        .expect("the descriptor declared bulk IN endpoint 1");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA1]))),
        "the configured endpoint can transmit"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 2)),
        Ok(None),
        "the endpoint declared only by alternate setting one remains inactive"
    );

    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None),
        "the descriptor declared bulk OUT endpoint 1"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xB1])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nyet))),
        "the configured OUT endpoint accepts the packet"
    );
    assert_eq!(
        device.pop_received_payload(1),
        Ok(Some(vec![0xB1])),
        "the configured OUT endpoint exposes its received data"
    );
}

#[test]
fn composite_device_configures_the_selected_alternate_setting_atomically() {
    let descriptor = high_speed_bulk_configuration();
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_from_configuration_descriptor_with_alternates(&descriptor, 1, &[(0, 1)])
        .expect("alternate setting one is declared");
    assert_eq!(device.endpoint_count(), 1);
    assert_eq!(
        device.enqueue_in_payload(1, &[0xA1]),
        Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
            endpoint: 1,
            direction: EndpointDirection::In,
        }),
        "endpoints from alternate setting zero are inactive"
    );
    device
        .enqueue_in_payload(2, &[0xB2])
        .expect("the selected alternate setting declares IN endpoint 2");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 2)),
        Ok(Some(data(DataPid::Data0, vec![0xB2]))),
        "the selected alternate setting's IN endpoint is active"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );

    assert_eq!(
        device.configure_from_configuration_descriptor_with_alternates(&descriptor, 1, &[(0, 2)]),
        Err(HighSpeedBulkDeviceError::InvalidConfigurationDescriptor),
        "an undeclared alternate setting is rejected"
    );
    assert_eq!(
        device.endpoint_count(),
        1,
        "rejection preserves active endpoints"
    );
    assert_eq!(
        device.enqueue_in_payload(2, &[0xB3]),
        Ok(()),
        "the endpoint remains usable after rejection"
    );
}

#[test]
fn composite_device_rejects_invalid_high_speed_descriptor_configuration_atomically() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_bulk_in_endpoint(3, 1)
        .expect("initial endpoint configuration");
    assert_eq!(
        device.configure_from_configuration_descriptor(&high_speed_bulk_configuration(), 0),
        Err(HighSpeedBulkDeviceError::InvalidBufferCapacity),
        "every parsed endpoint needs at least one queue slot"
    );

    let invalid_bulk_size =
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0xff, 0, 0, 0, 7, 5, 0x81, 2, 64, 0, 0]);
    assert_eq!(
        device.configure_from_configuration_descriptor(&invalid_bulk_size, 1),
        Err(HighSpeedBulkDeviceError::InvalidConfigurationDescriptor),
        "High-Speed bulk endpoints must advertise 512-byte packets"
    );
    assert_eq!(
        device.endpoint_count(),
        1,
        "a rejected descriptor does not partially replace endpoint state"
    );
    assert_eq!(
        device.enqueue_in_payload(3, &[0x33]),
        Ok(()),
        "the old endpoint remains usable after a rejected reconfiguration"
    );
}

#[test]
fn composite_device_configures_high_bandwidth_interrupt_packets() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_from_configuration_descriptor(
            &high_speed_interrupt_configuration(0x81, 0x0840),
            1,
        )
        .expect("two 64-byte interrupt IN transactions per microframe are supported");
    assert_eq!(device.endpoint_count(), 1);
    assert_eq!(device.enqueue_in_payload(1, &[0x5A; 64]), Ok(()));
    assert_eq!(
        device.enqueue_in_payload(1, &[0xA5; 65]),
        Err(HighSpeedBulkDeviceError::InEndpoint(
            protocol_emulator::usb::high_speed::HighSpeedBulkInDeviceError::Endpoint(
                HighSpeedInEndpointError::PayloadTooLarge {
                    length: 65,
                    maximum: 64,
                }
            )
        )),
        "the low 11 descriptor bits bound each packet independently"
    );

    let mut out_device = HighSpeedBulkDevice::new(7).expect("valid device address");
    out_device
        .configure_from_configuration_descriptor(
            &high_speed_interrupt_configuration(0x01, 0x0840),
            1,
        )
        .expect("two 64-byte interrupt OUT transactions per microframe are supported");
    assert_eq!(
        out_device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None)
    );
    assert_eq!(
        out_device.handle_packet(&data(DataPid::Data0, vec![0xA5; 64])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "the OUT runtime accepts one full-size transaction"
    );
}

#[test]
fn interrupt_out_endpoint_and_host_follow_single_packet_scheduling_opportunities() {
    let mut device =
        HighSpeedInterruptOutDevice::new(7, 3, 1).expect("valid interrupt OUT device endpoint");
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 3)),
        Ok(None),
        "interrupt OUT ignores bulk PING flow control"
    );
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 3)), Ok(None));
    assert_eq!(
        device.handle_packet(&data(
            DataPid::Data0,
            vec![0xA5; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE],
        )),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.pop_received_payload(),
        Some(vec![0xA5; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE])
    );

    let mut endpoint = HighSpeedInterruptOutEndpoint::new(1).expect("one receive slot is valid");
    assert_eq!(endpoint.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        endpoint.receive_data_packet(&data(
            DataPid::Data0,
            vec![0xA5; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE],
        )),
        Ok(HandshakePid::Ack),
        "interrupt OUT ACKs an accepted packet even when it fills the queue"
    );
    assert_eq!(
        endpoint.receive_data_packet(&data(DataPid::Data1, vec![0x5A])),
        Ok(HandshakePid::Nak),
        "a full receive queue NAKs the next scheduled packet"
    );
    assert_eq!(endpoint.expected_data_pid(), DataPid::Data1);
    assert_eq!(endpoint.buffered_packet_count(), 1);
    assert_eq!(
        endpoint.pop_received_payload(),
        Some(vec![0xA5; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE])
    );
    assert_eq!(
        endpoint.receive_data_packet(&data(
            DataPid::Data1,
            vec![0; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1],
        )),
        Err(HighSpeedInterruptOutError::PayloadTooLarge {
            length: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1,
            maximum: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
        })
    );

    let mut host = HighSpeedInterruptOutHost::new(7, 3).expect("valid interrupt endpoint");
    assert_eq!(host.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        host.start_transfer(vec![0; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1]),
        Err(HighSpeedInterruptOutHostError::PayloadTooLarge {
            length: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1,
            maximum: HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE,
        })
    );
    assert_eq!(
        host.start_transfer(vec![0x11; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE]),
        Ok(vec![
            token(TokenPid::Out, 7, 3),
            data(
                DataPid::Data0,
                vec![0x11; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE]
            ),
        ])
    );
    assert_eq!(
        host.start_transfer(vec![]),
        Err(HighSpeedInterruptOutHostError::TransferInProgress)
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Nak)),
        Ok(HighSpeedInterruptOutHostProgress::NoBuffer)
    );
    assert_eq!(host.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        host.start_transfer(vec![]),
        Ok(vec![
            token(TokenPid::Out, 7, 3),
            data(DataPid::Data0, vec![]),
        ]),
        "a later scheduled attempt retries the same DATA toggle"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(HighSpeedInterruptOutHostProgress::Accepted)
    );
    assert_eq!(host.expected_data_pid(), DataPid::Data1);
    assert_eq!(
        host.start_transfer(vec![0x22]),
        Ok(vec![
            token(TokenPid::Out, 7, 3),
            data(DataPid::Data1, vec![0x22]),
        ])
    );
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Stall)),
        Err(HighSpeedInterruptOutHostError::Stalled)
    );
    host.reset_data_toggle();
    assert_eq!(host.expected_data_pid(), DataPid::Data0);
    assert_eq!(
        host.handle_response(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(HighSpeedInterruptOutHostError::NoTransferInProgress)
    );
}

#[test]
fn high_speed_device_enumerates_routes_and_halts_interrupt_out_endpoint() {
    let mut device = HighSpeedDevice::new(0, 1).expect("valid address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration(0x01, 1024),
        )
        .expect("valid High-Speed interrupt OUT descriptors");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    assert_eq!(device.endpoint_count(), 1);

    let mut interrupt_host = HighSpeedInterruptOutHost::new(7, 1)
        .expect("valid interrupt OUT endpoint on the enumerated device");
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 1)),
        Ok(None),
        "interrupt OUT does not use bulk PING flow control"
    );
    let packets = interrupt_host
        .start_transfer(vec![0x5A; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE])
        .expect("the host starts one periodic transaction");
    assert_eq!(device.handle_packet(&packets[0]), Ok(None));
    let response = device
        .handle_packet(&packets[1])
        .expect("interrupt OUT payload is routed")
        .expect("the device responds to DATA");
    assert_eq!(response, UsbPacket::handshake(HandshakePid::Ack));
    assert_eq!(
        interrupt_host.handle_response(&response),
        Ok(HighSpeedInterruptOutHostProgress::Accepted)
    );
    assert_eq!(
        device.pop_received_payload(1),
        Ok(Some(vec![0x5A; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE]))
    );

    let endpoint = Endpoint::new(1).expect("endpoint number fits");
    host.set_endpoint_halt(&mut device, address, endpoint, EndpointDirection::Out)
        .expect("control request halts the interrupt endpoint");
    let packets = interrupt_host
        .start_transfer(vec![0xA5])
        .expect("the next scheduling opportunity starts");
    assert_eq!(device.handle_packet(&packets[0]), Ok(None));
    assert_eq!(
        device.handle_packet(&packets[1]),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    assert_eq!(
        interrupt_host.handle_response(&UsbPacket::handshake(HandshakePid::Stall)),
        Err(HighSpeedInterruptOutHostError::Stalled)
    );

    host.clear_endpoint_halt(&mut device, address, endpoint, EndpointDirection::Out)
        .expect("control request clears the interrupt endpoint halt");
    interrupt_host.reset_data_toggle();
    let packets = interrupt_host
        .start_transfer(vec![0xA5])
        .expect("the cleared endpoint accepts another transaction");
    assert_eq!(packets[1], data(DataPid::Data0, vec![0xA5]));
    assert_eq!(device.handle_packet(&packets[0]), Ok(None));
    assert_eq!(
        device.handle_packet(&packets[1]),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
}

#[test]
fn high_speed_device_enumerates_routes_and_halts_interrupt_in_endpoint() {
    let mut device = HighSpeedDevice::new(0, 1).expect("valid address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration(0x81, 1024),
        )
        .expect("valid High-Speed interrupt descriptors");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    assert_eq!(device.endpoint_count(), 1);

    device
        .enqueue_in_payload(1, &[0x5A; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE])
        .expect("the active endpoint accepts its 1024-byte maximum");
    assert!(matches!(
        device.enqueue_in_payload(1, &[0xA5; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1]),
        Err(HighSpeedDeviceError::Bulk(
            HighSpeedBulkDeviceError::InEndpoint(
                protocol_emulator::usb::high_speed::HighSpeedBulkInDeviceError::Endpoint(
                    HighSpeedInEndpointError::PayloadTooLarge { length, maximum }
                )
            )
        )) if length == HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE + 1
            && maximum == HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE
    ));

    let mut interrupt_host = HighSpeedInterruptInHost::new(7, 1)
        .expect("valid interrupt endpoint on the enumerated device");
    let poll = interrupt_host.poll().expect("first interrupt poll starts");
    let response = device
        .handle_packet(&poll)
        .expect("interrupt IN token is routed")
        .expect("queued interrupt payload gets a data response");
    assert_eq!(
        response,
        data(
            DataPid::Data0,
            vec![0x5A; HIGH_SPEED_INTERRUPT_MAX_PACKET_SIZE]
        )
    );
    let progress = interrupt_host
        .handle_response(&response)
        .expect("the host accepts DATA0");
    let acknowledgement = match progress {
        HighSpeedInterruptInHostProgress::Data {
            acknowledgement, ..
        } => acknowledgement,
        other => panic!("expected interrupt payload, got {other:?}"),
    };
    assert_eq!(device.handle_packet(&acknowledgement), Ok(None));

    let endpoint = Endpoint::new(1).expect("endpoint number fits");
    host.set_endpoint_halt(&mut device, address, endpoint, EndpointDirection::In)
        .expect("control request halts the interrupt endpoint");
    let poll = interrupt_host.poll().expect("poll starts after halt");
    assert_eq!(
        device.handle_packet(&poll),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    assert_eq!(
        interrupt_host.handle_response(&UsbPacket::handshake(HandshakePid::Stall)),
        Err(HighSpeedInterruptInHostError::Stalled)
    );

    host.clear_endpoint_halt(&mut device, address, endpoint, EndpointDirection::In)
        .expect("control request clears the interrupt endpoint halt");
    interrupt_host.reset_data_toggle();
    device
        .enqueue_in_payload(1, &[0xA5])
        .expect("cleared interrupt endpoint accepts another packet");
    let poll = interrupt_host.poll().expect("poll starts after clear halt");
    assert_eq!(
        device.handle_packet(&poll),
        Ok(Some(data(DataPid::Data0, vec![0xA5])))
    );
}

#[test]
fn high_speed_host_enumerates_and_parses_high_speed_bulk_endpoints() {
    let mut device = HighSpeedControlDevice::new(0).expect("default address is valid");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_bulk_configuration(),
        )
        .expect("valid High-Speed descriptors");
    let mut host = HighSpeedHost::new();
    let assigned_address = Address::new(7).expect("assigned address fits");

    let enumerated = host
        .enumerate(&mut device, assigned_address)
        .expect("High-Speed device enumerates");

    assert_eq!(enumerated.address(), assigned_address);
    assert_eq!(device.address(), assigned_address);
    assert_eq!(
        enumerated.device_descriptor()[7],
        64,
        "enumeration retains the 64-byte High-Speed control packet size"
    );
    let interfaces = enumerated.interfaces(0).expect("configuration parsed");
    let endpoints = interfaces[0].endpoints();
    assert_eq!(
        endpoints.len(),
        2,
        "both default-setting bulk directions parsed"
    );
    assert!(
        endpoints.iter().all(|endpoint| {
            endpoint.transfer_type() == EndpointTransferType::Bulk
                && endpoint.maximum_packet_size() == 512
        }),
        "High-Speed bulk descriptors retain their 512-byte packet sizes"
    );
}

#[test]
fn high_speed_host_runs_standard_configuration_and_interface_requests() {
    let mut configuration = high_speed_bulk_configuration();
    configuration[7] |= 0x20;
    let mut device = HighSpeedControlDevice::new(0).expect("default address is valid");
    device
        .configure_descriptors(high_speed_device_descriptor(), configuration)
        .expect("valid High-Speed descriptors");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");

    assert_eq!(host.get_configuration(&mut device, address), Ok(1));
    assert_eq!(host.get_device_status(&mut device, address), Ok(0));
    assert_eq!(host.get_interface_status(&mut device, address, 0), Ok(0));
    assert_eq!(host.get_interface(&mut device, address, 0), Ok(0));

    host.set_remote_wakeup(&mut device, address, true)
        .expect("remote wakeup is advertised");
    assert_eq!(host.get_device_status(&mut device, address), Ok(2));
    host.set_remote_wakeup(&mut device, address, false)
        .expect("remote wakeup can be disabled");

    host.set_interface(&mut device, address, 0, 1)
        .expect("alternate setting one is declared");
    assert_eq!(host.get_interface(&mut device, address, 0), Ok(1));
    host.set_interface(&mut device, address, 0, 0)
        .expect("alternate setting zero is declared");
    assert_eq!(host.get_interface(&mut device, address, 0), Ok(0));

    host.set_configuration(&mut device, address, 0)
        .expect("configuration zero unconfigures the device");
    assert_eq!(host.get_configuration(&mut device, address), Ok(0));
    host.set_configuration(&mut device, address, 1)
        .expect("the first configuration can be selected again");
    assert_eq!(host.get_configuration(&mut device, address), Ok(1));
}

#[test]
fn high_speed_control_state_activates_and_deactivates_bulk_endpoints() {
    let mut device = HighSpeedDevice::new(0, 2).expect("valid address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_bulk_configuration(),
        )
        .expect("valid High-Speed descriptors");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    assert_eq!(
        device.endpoint_count(),
        2,
        "configuration activates alternate zero"
    );

    device
        .enqueue_in_payload(1, &[0xA1])
        .expect("alternate zero declares IN endpoint 1");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA1]))),
        "active descriptor endpoints route bulk packets"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );

    host.set_interface(&mut device, address, 0, 1)
        .expect("alternate setting one is declared");
    assert_eq!(
        device.endpoint_count(),
        1,
        "the selected alternate is activated"
    );
    assert_eq!(
        device.enqueue_in_payload(1, &[0xA2]),
        Err(HighSpeedDeviceError::Bulk(
            HighSpeedBulkDeviceError::EndpointNotConfigured {
                endpoint: 1,
                direction: EndpointDirection::In,
            }
        )),
        "the previous alternate's endpoints are inactive"
    );
    device
        .enqueue_in_payload(2, &[0xB2])
        .expect("alternate one declares IN endpoint 2");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 2)),
        Ok(Some(data(DataPid::Data0, vec![0xB2])))
    );

    host.set_configuration(&mut device, address, 0)
        .expect("configuration zero unconfigures the device");
    assert_eq!(
        device.endpoint_count(),
        0,
        "unconfiguration disables bulk endpoints"
    );
    host.set_configuration(&mut device, address, 1)
        .expect("the first configuration can be selected again");
    assert_eq!(
        device.endpoint_count(),
        2,
        "reconfiguration activates alternate zero"
    );
}

#[test]
fn high_speed_control_halt_requests_update_bulk_runtime_and_status() {
    let mut device = HighSpeedDevice::new(0, 2).expect("valid address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_bulk_configuration(),
        )
        .expect("valid High-Speed descriptors");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    let endpoint = Endpoint::new(1).expect("endpoint number fits");

    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::In),
        Ok(0),
        "a configured IN endpoint starts unhalted"
    );
    device
        .enqueue_in_payload(1, &[0xA1])
        .expect("queue an IN payload");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA1]))),
        "the initial IN transaction uses DATA0"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the host acknowledges the first IN packet"
    );

    host.set_endpoint_halt(&mut device, address, endpoint, EndpointDirection::In)
        .expect("the host can halt the configured IN endpoint");
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::In),
        Ok(1),
        "GET_STATUS reports the control-requested IN halt"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "the bulk runtime stalls after SET_FEATURE is acknowledged"
    );
    host.clear_endpoint_halt(&mut device, address, endpoint, EndpointDirection::In)
        .expect("the host can clear the IN endpoint halt");
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::In),
        Ok(0),
        "GET_STATUS reports the cleared IN halt"
    );
    device
        .enqueue_in_payload(1, &[0xA2])
        .expect("queue a second IN payload");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA2]))),
        "clearing halt restarts the IN data toggle at DATA0"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the restarted IN packet is acknowledged"
    );

    host.set_endpoint_halt(&mut device, address, endpoint, EndpointDirection::Out)
        .expect("the host can halt the configured OUT endpoint");
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::Out),
        Ok(1),
        "GET_STATUS reports the control-requested OUT halt"
    );
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 1)), Ok(None));
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xB1])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "the bulk runtime stalls OUT data after SET_FEATURE is acknowledged"
    );
    host.clear_endpoint_halt(&mut device, address, endpoint, EndpointDirection::Out)
        .expect("the host can clear the OUT endpoint halt");
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::Out),
        Ok(0),
        "GET_STATUS reports the cleared OUT halt"
    );
    assert_eq!(device.handle_packet(&token(TokenPid::Out, 7, 1)), Ok(None));
    assert_eq!(
        device.handle_packet(&data(DataPid::Data0, vec![0xB2])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "clearing halt restarts the OUT data toggle and accepts DATA0"
    );
}

#[test]
fn high_speed_isochronous_endpoints_deliver_data0_without_duplicate_suppression() {
    let mut out = HighSpeedIsochronousOutEndpoint::new(2, 4)
        .expect("valid isochronous OUT endpoint capacity and packet size");
    let packet = data(DataPid::Data0, vec![0xA1]);
    assert_eq!(out.receive_data_packet(&packet), Ok(true));
    out.begin_microframe();
    assert_eq!(out.receive_data_packet(&packet), Ok(true));
    out.begin_microframe();
    assert_eq!(out.buffered_packet_count(), 2);
    assert_eq!(out.pop_received_payload(), Some(vec![0xA1]));
    assert_eq!(out.pop_received_payload(), Some(vec![0xA1]));

    out.begin_microframe();
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Data1, vec![0xA2])),
        Err(HighSpeedIsochronousEndpointError::UnsupportedDataPid(
            DataPid::Data1
        ))
    );
    assert_eq!(
        out.receive_data_packet(&token(TokenPid::Out, 7, 1)),
        Err(HighSpeedIsochronousEndpointError::NotDataPacket)
    );
    out.begin_microframe();
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Data0, vec![0; 5])),
        Err(HighSpeedIsochronousEndpointError::PayloadTooLarge {
            length: 5,
            maximum: 4,
        })
    );

    out.begin_microframe();
    assert_eq!(out.receive_data_packet(&packet), Ok(true));
    out.begin_microframe();
    assert_eq!(out.receive_data_packet(&packet), Ok(true));
    out.begin_microframe();
    assert_eq!(out.receive_data_packet(&packet), Ok(false));
    assert_eq!(out.buffered_packet_count(), 2);
}

#[test]
fn high_speed_isochronous_in_endpoints_bound_packets_and_emit_data0() {
    assert_eq!(
        HighSpeedIsochronousInEndpoint::new(0, 64).err(),
        Some(HighSpeedIsochronousEndpointError::InvalidBufferCapacity)
    );
    assert_eq!(
        HighSpeedIsochronousInEndpoint::new(1, HIGH_SPEED_ISOCHRONOUS_MAX_PACKET_SIZE + 1).err(),
        Some(HighSpeedIsochronousEndpointError::InvalidMaximumPacketSize(
            HIGH_SPEED_ISOCHRONOUS_MAX_PACKET_SIZE + 1
        ))
    );

    let mut endpoint = HighSpeedIsochronousInEndpoint::new_with_transactions(2, 4, 2)
        .expect("valid isochronous IN endpoint capacity and packet size");
    assert_eq!(endpoint.next_packet(), None);
    endpoint
        .enqueue_payload(vec![0xA1])
        .expect("first packet fits");
    endpoint
        .enqueue_payload(vec![0xA2])
        .expect("second packet fits");
    assert_eq!(
        endpoint.enqueue_payload(vec![0xA3]),
        Err(HighSpeedIsochronousEndpointError::BufferFull)
    );
    assert_eq!(
        endpoint.enqueue_payload(vec![0; 5]),
        Err(HighSpeedIsochronousEndpointError::PayloadTooLarge {
            length: 5,
            maximum: 4,
        })
    );
    assert_eq!(
        endpoint.next_packet(),
        None,
        "an empty initial poll consumes the microframe"
    );
    endpoint.begin_microframe();
    assert_eq!(
        endpoint.next_packet(),
        Some(data(DataPid::Data0, vec![0xA1])),
        "a short queued packet needs only one transaction"
    );
    assert_eq!(
        endpoint.next_packet(),
        None,
        "short packet terminates this microframe"
    );
    endpoint.begin_microframe();
    assert_eq!(
        endpoint.next_packet(),
        Some(data(DataPid::Data0, vec![0xA2]))
    );
    assert_eq!(endpoint.next_packet(), None);
}

#[test]
fn high_speed_composite_device_routes_isochronous_packets_without_handshakes() {
    let mut in_device = HighSpeedBulkDevice::new(7).expect("valid device address");
    in_device
        .configure_from_configuration_descriptor(
            &high_speed_isochronous_configuration(0x81, 1024),
            2,
        )
        .expect("valid one-transaction isochronous IN endpoint");
    in_device
        .enqueue_in_payload(1, &[0xA1])
        .expect("queue first isochronous payload");
    in_device
        .enqueue_in_payload(1, &[0xA2])
        .expect("queue second isochronous payload");
    assert_eq!(
        in_device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA1])))
    );
    assert_eq!(
        in_device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "an ACK is not part of an isochronous IN transaction"
    );
    in_device.begin_microframe(2);
    assert_eq!(
        in_device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA2])))
    );

    let mut out_device = HighSpeedBulkDevice::new(7).expect("valid device address");
    out_device
        .configure_from_configuration_descriptor(&high_speed_isochronous_configuration(0x01, 64), 1)
        .expect("valid one-transaction isochronous OUT endpoint");
    assert_eq!(
        out_device.set_halted(1, EndpointDirection::Out, true),
        Err(HighSpeedBulkDeviceError::IsochronousEndpointCannotHalt {
            endpoint: 1,
            direction: EndpointDirection::Out,
        })
    );
    assert_eq!(
        out_device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None)
    );
    assert_eq!(
        out_device.handle_packet(&data(DataPid::Data0, vec![0xB1])),
        Ok(None),
        "isochronous OUT does not return an ACK"
    );
    assert_eq!(out_device.pop_received_payload(1), Ok(None));
    out_device.begin_microframe(1);
    assert_eq!(out_device.pop_received_payload(1), Ok(Some(vec![0xB1])));
}

#[test]
fn high_speed_isochronous_device_enumerates_and_rejects_endpoint_halt() {
    let mut device = HighSpeedDevice::new(0, 1).expect("valid address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration(0x81, 1024),
        )
        .expect("valid isochronous descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed isochronous device enumerates");
    assert_eq!(device.endpoint_count(), 1);

    device
        .enqueue_in_payload(1, &[0xA1])
        .expect("enumeration activated the isochronous IN endpoint");
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(data(DataPid::Data0, vec![0xA1]))),
        "configuration activation does not attempt to synchronize an isochronous halt state"
    );
    assert!(
        host.set_endpoint_halt(
            &mut device,
            address,
            Endpoint::new(1).expect("endpoint number fits"),
            EndpointDirection::In,
        )
        .is_err(),
        "the standard endpoint halt request is rejected for isochronous endpoints"
    );
}

#[test]
fn high_speed_isochronous_descriptor_rejects_high_bandwidth_transactions() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    device
        .configure_from_configuration_descriptor(&high_speed_isochronous_configuration(0x81, 64), 1)
        .expect("initial single-transaction configuration");
    assert_eq!(
        device.configure_from_configuration_descriptor(
            &high_speed_isochronous_configuration_with_interval_and_transactions(0x81, 0x0840, 3),
            1,
        ),
        Err(HighSpeedBulkDeviceError::InvalidConfigurationDescriptor)
    );
    assert_eq!(device.endpoint_count(), 1);
    assert_eq!(device.enqueue_in_payload(1, &[0xA1]), Ok(()));

    let mut out_device = HighSpeedBulkDevice::new(7).expect("valid device address");
    assert_eq!(
        out_device.configure_from_configuration_descriptor(
            &high_speed_isochronous_configuration_with_interval_and_transactions(0x01, 0x0840, 3),
            1,
        ),
        Err(HighSpeedBulkDeviceError::InvalidConfigurationDescriptor)
    );
}

#[test]
fn high_speed_isochronous_endpoints_follow_high_bandwidth_pid_sequences() {
    let mut out = HighSpeedIsochronousOutEndpoint::new_with_transactions(4, 8, 3)
        .expect("valid three-transaction OUT endpoint");
    out.begin_microframe();
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Mdata, vec![0x01])),
        Ok(true),
        "the first of three OUT transactions uses MDATA"
    );
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Mdata, vec![0x02])),
        Ok(true),
        "the second of three OUT transactions uses MDATA"
    );
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Data2, vec![0x03])),
        Ok(true),
        "the third of three OUT transactions uses DATA2"
    );
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Data0, vec![0x04])),
        Err(HighSpeedIsochronousEndpointError::TooManyTransactions),
        "a fourth transaction in one microframe is rejected"
    );
    out.begin_microframe();
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Mdata, vec![0x05])),
        Ok(true),
        "the PID sequence restarts at the next microframe"
    );
    assert_eq!(
        out.receive_data_packet(&data(DataPid::Data0, vec![0x06])),
        Err(HighSpeedIsochronousEndpointError::UnsupportedDataPid(
            DataPid::Data0
        )),
        "an out-of-sequence PID is rejected"
    );
    out.begin_microframe();
    assert_eq!(
        out.pop_received_payload(),
        None,
        "neither the burst with an extra fourth transaction nor the wrong-PID burst may publish"
    );

    let mut two_transaction_out = HighSpeedIsochronousOutEndpoint::new_with_transactions(2, 8, 2)
        .expect("valid two-transaction OUT endpoint");
    two_transaction_out.begin_microframe();
    assert_eq!(
        two_transaction_out.receive_data_packet(&data(DataPid::Mdata, vec![0x11])),
        Ok(true),
        "the first of two OUT transactions uses MDATA"
    );
    assert_eq!(
        two_transaction_out.receive_data_packet(&data(DataPid::Data1, vec![0x12])),
        Ok(true),
        "the second of two OUT transactions uses DATA1"
    );

    let mut one_transaction_out =
        HighSpeedIsochronousOutEndpoint::new(2, 8).expect("valid one-transaction OUT endpoint");
    one_transaction_out.begin_microframe();
    assert_eq!(
        one_transaction_out.receive_data_packet(&data(DataPid::Data0, vec![0x21])),
        Ok(true),
        "a single-transaction endpoint still uses DATA0"
    );

    let mut input = HighSpeedIsochronousInEndpoint::new_with_transactions(4, 8, 3)
        .expect("valid three-transaction IN endpoint");
    input.begin_microframe();
    assert_eq!(
        input.enqueue_payload(vec![0x31; 8]),
        Ok(()),
        "the first payload fits"
    );
    assert_eq!(
        input.enqueue_payload(vec![0x32; 8]),
        Ok(()),
        "the second payload fits"
    );
    assert_eq!(
        input.enqueue_payload(vec![0x33]),
        Ok(()),
        "the third payload fits"
    );
    assert_eq!(
        input.next_packet(),
        Some(data(DataPid::Data2, vec![0x31; 8])),
        "the first of three IN transactions uses DATA2"
    );
    assert_eq!(
        input.next_packet(),
        Some(data(DataPid::Data1, vec![0x32; 8])),
        "the second of three IN transactions uses DATA1"
    );
    assert_eq!(
        input.next_packet(),
        Some(data(DataPid::Data0, vec![0x33])),
        "the third of three IN transactions uses DATA0"
    );
    assert_eq!(
        input.next_packet(),
        None,
        "a fourth IN transaction in one microframe is not produced"
    );
    input.begin_microframe();
    assert_eq!(
        input.enqueue_payload(vec![0x34]),
        Ok(()),
        "the next microframe accepts a payload"
    );
    assert_eq!(
        input.next_packet(),
        Some(data(DataPid::Data0, vec![0x34])),
        "a single queued packet in the next microframe announces DATA0"
    );

    assert_eq!(
        HighSpeedIsochronousOutEndpoint::new_with_transactions(1, 8, 0).err(),
        Some(HighSpeedIsochronousEndpointError::InvalidTransactionsPerMicroframe(0)),
        "zero transactions per microframe is rejected"
    );
    assert_eq!(
        HighSpeedIsochronousInEndpoint::new_with_transactions(1, 8, 4).err(),
        Some(HighSpeedIsochronousEndpointError::InvalidTransactionsPerMicroframe(4)),
        "four transactions per microframe is rejected"
    );
}

#[test]
fn high_speed_host_schedules_high_bandwidth_isochronous_in_sequences() {
    let mut device = HighSpeedDevice::new(0, 4).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration_with_transactions(0x81, 8, 3),
        )
        .expect("valid three-transaction isochronous IN descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    device
        .enqueue_in_payload(1, &[0xA1; 8])
        .expect("first full-size isochronous payload fits");
    device
        .enqueue_in_payload(1, &[0xA2; 8])
        .expect("second full-size isochronous payload fits");
    device
        .enqueue_in_payload(1, &[0xA3])
        .expect("short isochronous payload fits");
    device
        .enqueue_in_payload(1, &[0xA4])
        .expect("next-microframe isochronous payload fits");

    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(10)),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![
            0xA1;
            8
        ]))),
        "the first of three IN transactions uses DATA2"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(10)),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![
            0xA2;
            8
        ]))),
        "the second of three IN transactions uses DATA1"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(10)),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0xA3]))),
        "the third of three IN transactions uses DATA0 and is short, ending the microframe"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(10)),
        Ok(None),
        "a fourth IN transaction in one microframe is not scheduled"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(11)),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0xA4]))),
        "the PID sequence restarts at the next microframe"
    );
}

#[test]
fn high_speed_host_ends_isochronous_in_transactions_on_short_packets() {
    let mut device = HighSpeedDevice::new(0, 3).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration_with_transactions(0x81, 8, 3),
        )
        .expect("valid three-transaction isochronous IN descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    device
        .enqueue_in_payload(1, &[0xB1])
        .expect("the short payload fits");

    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(5)),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0xB1]))),
        "the short packet is delivered"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(5)),
        Ok(None),
        "a short IN packet ends the transactions for that microframe"
    );
    device
        .enqueue_in_payload(1, &[0xB2])
        .expect("the next payload fits");
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(6)),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0xB2]))),
        "the sequence restarts at the next microframe"
    );
}

#[test]
fn high_speed_host_sends_high_bandwidth_isochronous_out_sequences() {
    let mut device = HighSpeedDevice::new(0, 4).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration_with_transactions(0x01, 8, 3),
        )
        .expect("valid three-transaction isochronous OUT descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");

    assert_eq!(
        host.send_isochronous_out(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(3),
            vec![0xC1],
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "the first of three OUT transactions completes"
    );
    assert_eq!(
        host.send_isochronous_out(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(3),
            vec![0xC2],
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "the second of three OUT transactions completes"
    );
    assert_eq!(
        host.send_isochronous_out(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(3),
            vec![0xC3],
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "the third of three OUT transactions completes"
    );
    assert_eq!(
        host.send_isochronous_out(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(3),
            vec![0xC4],
        ),
        Ok(None),
        "a fourth OUT transaction in one microframe is not scheduled"
    );
    assert_eq!(
        device.pop_received_payload(1),
        Ok(None),
        "terminal DATA2 is not observable before the boundary"
    );
    device.set_high_speed_microframe(4);
    assert_eq!(device.pop_received_payload(1), Ok(Some(vec![0xC1])));
    assert_eq!(device.pop_received_payload(1), Ok(Some(vec![0xC2])));
    assert_eq!(device.pop_received_payload(1), Ok(Some(vec![0xC3])));
    assert_eq!(
        host.send_isochronous_out(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(4),
            vec![0xC5],
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "the OUT PID sequence restarts at the next microframe"
    );
    assert_eq!(
        device.pop_received_payload(1),
        Ok(None),
        "MDATA alone does not complete a burst"
    );
}

#[test]
fn high_speed_isochronous_device_rejects_out_of_sequence_out_pids() {
    let mut device = HighSpeedDevice::new(0, 2).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration_with_transactions(0x01, 8, 2),
        )
        .expect("valid two-transaction isochronous OUT descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    device.set_high_speed_microframe(9);
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None),
        "the OUT token is accepted"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Data1, vec![0xD1])),
        Err(HighSpeedDeviceError::Bulk(
            HighSpeedBulkDeviceError::IsochronousEndpoint(
                HighSpeedIsochronousEndpointError::UnsupportedDataPid(DataPid::Data1),
            )
        )),
        "the first of two OUT transactions must be MDATA"
    );
    device.set_high_speed_microframe(10);
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None),
        "the next microframe's OUT token is accepted"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Mdata, vec![0xD2])),
        Ok(None),
        "the correctly sequenced MDATA packet is staged"
    );
    assert_eq!(
        device.pop_received_payload(1),
        Ok(None),
        "incomplete bursts are not published"
    );
    device.set_high_speed_microframe(11);
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None),
        "the next microframe's OUT token is accepted"
    );
    assert_eq!(
        device.handle_packet(&data(DataPid::Mdata, vec![0xD3])),
        Ok(None),
        "the sequence restarts at the next microframe"
    );
    assert_eq!(
        device.pop_received_payload(1),
        Ok(None),
        "the incomplete previous burst was discarded"
    );
    device
        .handle_packet(&token(TokenPid::Out, 7, 1))
        .expect("terminal OUT token");
    device
        .handle_packet(&data(DataPid::Data1, vec![0xD4]))
        .expect("terminal DATA1");
    assert_eq!(device.pop_received_payload(1), Ok(None));
    device.set_high_speed_microframe(12);
    assert_eq!(device.pop_received_payload(1), Ok(Some(vec![0xD3])));
    assert_eq!(device.pop_received_payload(1), Ok(Some(vec![0xD4])));
}

#[test]
fn high_speed_isochronous_descriptor_requires_interval_one_for_high_bandwidth() {
    let mut device = HighSpeedBulkDevice::new(7).expect("valid device address");
    assert_eq!(
        device.configure_from_configuration_descriptor(
            &high_speed_isochronous_configuration_with_interval_and_transactions(0x81, 0x0808, 2),
            1,
        ),
        Err(HighSpeedBulkDeviceError::InvalidConfigurationDescriptor),
        "a two-transaction endpoint with bInterval 2 is rejected"
    );
    device
        .configure_from_configuration_descriptor(
            &high_speed_isochronous_configuration_with_interval_and_transactions(0x81, 0x0808, 1),
            1,
        )
        .expect("a two-transaction endpoint with bInterval 1 is accepted");
    assert_eq!(device.endpoint_count(), 1);
}

#[test]
fn high_speed_enumeration_rejects_invalid_device_setup_before_bus_traffic() {
    assert_eq!(
        HighSpeedControlDevice::new(128).err(),
        Some(HighSpeedControlDeviceError::Packet(
            protocol_emulator::usb::PacketError::AddressOutOfRange(128)
        )),
        "control devices use a seven-bit address"
    );

    let mut device = HighSpeedControlDevice::new(0).expect("default address is valid");
    let mut invalid_descriptor = high_speed_device_descriptor();
    invalid_descriptor[7] = 8;
    assert_eq!(
        device.configure_descriptors(invalid_descriptor, high_speed_bulk_configuration()),
        Err(HighSpeedControlDeviceError::InvalidDeviceDescriptor),
        "High-Speed endpoint zero must advertise 64 bytes"
    );

    let mut host = HighSpeedHost::new();
    assert_eq!(
        host.enumerate(
            &mut device,
            Address::new(0).expect("zero is a valid USB address")
        ),
        Err(EnumerationError::AssignedAddressIsZero),
        "enumeration requires a nonzero address for the completed device"
    );
}

#[test]
fn high_speed_interrupt_in_schedules_bandwidth_transactions_and_intervals() {
    let mut device = HighSpeedDevice::new(0, 3).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration_with_interval(0x81, 0x0820, 3),
        )
        .expect("valid two-transaction interrupt IN descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    device
        .enqueue_in_payload(1, &[0xA1])
        .expect("first interrupt payload fits");
    device
        .enqueue_in_payload(1, &[0xA2])
        .expect("second interrupt payload fits");
    device
        .enqueue_in_payload(1, &[0xA3])
        .expect("third interrupt payload fits");

    assert_eq!(
        host.poll_interrupt_in(
            &mut device,
            address,
            Endpoint::new(1).expect("endpoint fits"),
            HighSpeedMicroframe::new(100)
        ),
        Ok(Some(HostTransactionResponse::Data(vec![0xA1]))),
        "the first interrupt poll is immediately due"
    );
    assert_eq!(
        host.poll_interrupt_in(
            &mut device,
            address,
            Endpoint::new(1).expect("endpoint fits"),
            HighSpeedMicroframe::new(100)
        ),
        Ok(Some(HostTransactionResponse::Data(vec![0xA2]))),
        "the second high-bandwidth transaction uses the same microframe ordinal"
    );
    assert_eq!(
        host.poll_interrupt_in(
            &mut device,
            address,
            Endpoint::new(1).expect("endpoint fits"),
            HighSpeedMicroframe::new(100)
        ),
        Ok(None),
        "the descriptor permits two transactions, not a third"
    );
    assert_eq!(
        host.poll_interrupt_in(
            &mut device,
            address,
            Endpoint::new(1).expect("endpoint fits"),
            HighSpeedMicroframe::new(103)
        ),
        Ok(None),
        "bInterval 3 suppresses polls until four microframes have elapsed"
    );
    assert_eq!(
        host.poll_interrupt_in(
            &mut device,
            address,
            Endpoint::new(1).expect("endpoint fits"),
            HighSpeedMicroframe::new(104)
        ),
        Ok(Some(HostTransactionResponse::Data(vec![0xA3]))),
        "the next interrupt poll is due on the fourth microframe"
    );
}

#[test]
fn high_speed_interrupt_in_honors_three_transactions_per_microframe() {
    let mut device = HighSpeedDevice::new(0, 4).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration_with_interval(0x81, 0x1020, 1),
        )
        .expect("valid three-transaction interrupt IN descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    for payload in [[0xA1], [0xA2], [0xA3], [0xA4]] {
        device
            .enqueue_in_payload(1, &payload)
            .expect("interrupt payload fits");
    }

    for payload in [[0xA1], [0xA2], [0xA3]] {
        assert_eq!(
            host.poll_interrupt_in(&mut device, address, endpoint, HighSpeedMicroframe::new(50)),
            Ok(Some(HostTransactionResponse::Data(payload.to_vec()))),
            "each declared transaction is available in the same microframe"
        );
    }
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, HighSpeedMicroframe::new(50)),
        Ok(None),
        "the host stops after three transactions"
    );
}

#[test]
fn high_speed_interrupt_out_and_isochronous_out_are_microframe_scheduled() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut interrupt_device =
        HighSpeedDevice::new(0, 2).expect("valid device address and queue capacity");
    interrupt_device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration_with_interval(0x01, 0x0808, 2),
        )
        .expect("valid interrupt OUT descriptor");
    let mut interrupt_host = HighSpeedHost::new();
    interrupt_host
        .enumerate(&mut interrupt_device, address)
        .expect("High-Speed device enumerates");

    assert_eq!(
        interrupt_host.send_interrupt_out(
            &mut interrupt_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(7),
            vec![0xB1],
        ),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "the first interrupt OUT transaction is immediately due"
    );
    assert_eq!(
        interrupt_host.send_interrupt_out(
            &mut interrupt_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(7),
            vec![0xB2],
        ),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "the second high-bandwidth OUT transaction shares the microframe ordinal"
    );
    assert_eq!(
        interrupt_host.send_interrupt_out(
            &mut interrupt_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(8),
            vec![0xB3],
        ),
        Ok(None),
        "the next microframe is still before the descriptor interval"
    );
    assert_eq!(
        interrupt_device.pop_received_payload(1),
        Ok(Some(vec![0xB1])),
        "the first transaction is delivered"
    );
    assert_eq!(
        interrupt_device.pop_received_payload(1),
        Ok(Some(vec![0xB2])),
        "the second transaction is delivered"
    );
    assert_eq!(
        interrupt_host.send_interrupt_out(
            &mut interrupt_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(9),
            vec![0xB3],
        ),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "the next interrupt OUT opportunity is due after two microframes"
    );

    let mut isochronous_device =
        HighSpeedDevice::new(0, 2).expect("valid device address and queue capacity");
    isochronous_device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration_with_interval(0x01, 8, 2),
        )
        .expect("valid isochronous OUT descriptor");
    let mut isochronous_host = HighSpeedHost::new();
    isochronous_host
        .enumerate(&mut isochronous_device, address)
        .expect("High-Speed device enumerates");

    assert_eq!(
        isochronous_host.send_isochronous_out(
            &mut isochronous_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(20),
            vec![0xC1],
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "the first isochronous OUT transaction completes without a handshake"
    );
    assert_eq!(
        isochronous_host.send_isochronous_out(
            &mut isochronous_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(21),
            vec![0xC2],
        ),
        Ok(None),
        "an isochronous OUT transaction is suppressed before its interval"
    );
    assert_eq!(
        isochronous_device.pop_received_payload(1),
        Ok(None),
        "a suppressed isochronous transaction does not advance the device boundary"
    );
    isochronous_device.set_high_speed_microframe(21);
    assert_eq!(
        isochronous_device.pop_received_payload(1),
        Ok(Some(vec![0xC1])),
        "the caller's explicit boundary publishes the valid previous microframe"
    );
    assert_eq!(
        isochronous_host.send_isochronous_out(
            &mut isochronous_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(22),
            vec![0xC2],
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "the next isochronous OUT transaction is due after two microframes"
    );
}

#[test]
fn high_speed_isochronous_in_uses_large_monotonic_microframe_ordinals() {
    let mut device = HighSpeedDevice::new(0, 2).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration_with_interval(0x81, 32, 16),
        )
        .expect("valid maximum-interval isochronous IN descriptor");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    device
        .enqueue_in_payload(1, &[0xD1])
        .expect("first isochronous payload fits");
    device
        .enqueue_in_payload(1, &[0xD2])
        .expect("second isochronous payload fits");
    let first_microframe = u64::MAX - 32_768;

    assert_eq!(
        host.poll_isochronous_in(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(first_microframe),
        ),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0xD1]))),
        "the first isochronous poll is immediately due"
    );
    assert_eq!(
        host.poll_isochronous_in(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(first_microframe + 32_767),
        ),
        Ok(None),
        "bInterval 16 waits for all 32768 microframes without wrapping"
    );
    assert_eq!(
        host.poll_isochronous_in(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(u64::MAX),
        ),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0xD2]))),
        "the interval becomes due at the maximum representable ordinal"
    );
    assert_eq!(
        host.poll_isochronous_in(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(u64::MAX - 1),
        ),
        Err(HighSpeedPeriodicTransferError::NonMonotonicMicroframe {
            previous: u64::MAX,
            current: u64::MAX - 1,
        }),
        "the host rejects a timepoint that moves backwards"
    );
}

#[test]
fn high_speed_periodic_host_validates_endpoint_type_and_payload_size() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = HighSpeedDevice::new(0, 1).expect("valid device address and queue capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration_with_interval(0x01, 1, 1),
        )
        .expect("valid interrupt OUT descriptor");
    let mut host = HighSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");

    assert_eq!(
        host.send_interrupt_out(
            &mut device,
            address,
            endpoint,
            HighSpeedMicroframe::new(0),
            vec![0xE1, 0xE2],
        ),
        Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
            length: 2,
            maximum: 1,
        }),
        "interrupt OUT rejects a payload above wMaxPacketSize"
    );
    assert_eq!(
        host.poll_interrupt_in(
            &mut device,
            address,
            Endpoint::new(2).expect("endpoint fits"),
            HighSpeedMicroframe::new(0),
        ),
        Err(HighSpeedPeriodicTransferError::EndpointNotActive {
            endpoint: Endpoint::new(2).expect("endpoint fits"),
            direction: EndpointDirection::In,
        }),
        "the host rejects an inactive periodic endpoint"
    );
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, HighSpeedMicroframe::new(0),),
        Err(HighSpeedPeriodicTransferError::EndpointNotActive {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "endpoint direction is part of the active endpoint identity"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, HighSpeedMicroframe::new(0),),
        Err(HighSpeedPeriodicTransferError::EndpointNotActive {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "the host rejects an isochronous direction that is not configured"
    );

    let mut bulk_device = HighSpeedDevice::new(0, 1).expect("valid device address and capacity");
    bulk_device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_bulk_configuration(),
        )
        .expect("valid bulk endpoints");
    let mut bulk_host = HighSpeedHost::new();
    bulk_host
        .enumerate(&mut bulk_device, address)
        .expect("High-Speed device enumerates");
    assert_eq!(
        bulk_host.poll_interrupt_in(
            &mut bulk_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(0),
        ),
        Err(HighSpeedPeriodicTransferError::NotInterruptEndpoint {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "the host rejects an active bulk endpoint as an interrupt endpoint"
    );
    assert_eq!(
        bulk_host.poll_isochronous_in(
            &mut bulk_device,
            address,
            endpoint,
            HighSpeedMicroframe::new(0),
        ),
        Err(HighSpeedPeriodicTransferError::NotIsochronousEndpoint {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "the host rejects an active bulk endpoint as an isochronous endpoint"
    );

    let mut isochronous_device =
        HighSpeedDevice::new(0, 1).expect("valid device address and capacity");
    isochronous_device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_isochronous_configuration_with_interval(0x81, 1, 1),
        )
        .expect("valid isochronous IN endpoint");
    let mut isochronous_host = HighSpeedHost::new();
    isochronous_host
        .enumerate(&mut isochronous_device, address)
        .expect("High-Speed device enumerates");
    assert_eq!(
        isochronous_host.poll_isochronous_in(
            &mut OversizedDataBus,
            address,
            endpoint,
            HighSpeedMicroframe::new(1),
        ),
        Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
            length: 2,
            maximum: 1,
        }),
        "isochronous IN rejects data larger than the descriptor maximum"
    );

    let mut interrupt_device =
        HighSpeedDevice::new(0, 1).expect("valid device address and capacity");
    interrupt_device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration_with_interval(0x81, 1, 1),
        )
        .expect("valid interrupt IN endpoint");
    let mut interrupt_host = HighSpeedHost::new();
    interrupt_host
        .enumerate(&mut interrupt_device, address)
        .expect("High-Speed device enumerates");
    let transfer = interrupt_host.poll_interrupt_in(
        &mut FailingPacketBus,
        address,
        endpoint,
        HighSpeedMicroframe::new(1),
    );
    assert!(
        matches!(transfer, Err(HighSpeedPeriodicTransferError::Bus(error)) if error.kind() == std::io::ErrorKind::BrokenPipe),
        "periodic transfers preserve packet transport failures"
    );
}

#[test]
fn high_speed_host_resets_periodic_schedule_on_configuration_and_bus_reset() {
    let mut device = HighSpeedDevice::new(0, 2).expect("valid device address and capacity");
    device
        .configure_descriptors(
            high_speed_device_descriptor(),
            high_speed_interrupt_configuration_with_interval(0x81, 8, 3),
        )
        .expect("valid interrupt IN endpoint");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    host.enumerate(&mut device, address)
        .expect("High-Speed device enumerates");
    device
        .enqueue_in_payload(1, &[0x91])
        .expect("initial packet fits");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, HighSpeedMicroframe::new(40),),
        Ok(Some(HostTransactionResponse::Data(vec![0x91]))),
        "the initial periodic transaction is due"
    );

    host.set_configuration(&mut device, address, 0)
        .expect("the device can be unconfigured");
    host.set_configuration(&mut device, address, 1)
        .expect("the active configuration can be selected again");
    device
        .enqueue_in_payload(1, &[0x92])
        .expect("configuration selection recreated the endpoint");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, HighSpeedMicroframe::new(41),),
        Ok(Some(HostTransactionResponse::Data(vec![0x92]))),
        "configuration changes reset endpoint schedule state"
    );

    host.bus_reset(&mut device)
        .expect("the packet bus accepts reset");
    host.enumerate(&mut device, address)
        .expect("the device can enumerate after reset");
    device
        .enqueue_in_payload(1, &[0x93])
        .expect("the endpoint is active again after enumeration");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, HighSpeedMicroframe::new(42),),
        Ok(Some(HostTransactionResponse::Data(vec![0x93]))),
        "bus reset clears endpoint schedules while preserving monotonic time"
    );
}
