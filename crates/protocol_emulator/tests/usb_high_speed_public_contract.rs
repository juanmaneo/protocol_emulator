// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-contract regressions for gaps in the integrated High-Speed coverage report.

// Fixture failures are descriptive test assertions, including outside #[test] bodies.
#![allow(clippy::expect_used)]

use std::collections::VecDeque;

use protocol_emulator::usb::high_speed::{
    HighSpeedBulkDevice, HighSpeedBulkDeviceError, HighSpeedBulkInEndpoint,
    HighSpeedBulkOutDeviceError, HighSpeedBulkOutError, HighSpeedBulkOutHost,
    HighSpeedBulkOutHostError, HighSpeedBulkOutHostProgress, HighSpeedControlDevice,
    HighSpeedControlDeviceError, HighSpeedDevice, HighSpeedDeviceError, HighSpeedHost,
    HighSpeedInEndpointError, HighSpeedInterruptInEndpoint, HighSpeedInterruptOutDevice,
    HighSpeedInterruptOutEndpoint, HighSpeedInterruptOutHost, HighSpeedInterruptOutHostError,
    HighSpeedInterruptOutHostProgress, HighSpeedIsochronousEndpointError,
    HighSpeedIsochronousInEndpoint, HighSpeedIsochronousOutEndpoint, HighSpeedMicroframe,
    HighSpeedPeriodicTransferError,
};
use protocol_emulator::usb::{
    Address, DataPid, DeviceError, Endpoint, EndpointDirection, FullSpeedHost, HandshakePid,
    HostTransactionResponse, PacketError, SetupPacket, StandardRequestError, TokenPid, UsbPacket,
    UsbPacketBus,
};

fn token(pid: TokenPid, address: u8, endpoint: u8) -> UsbPacket {
    UsbPacket::token(pid, address, endpoint).expect("fixture token fields must fit USB widths")
}

const fn handshake(pid: HandshakePid) -> UsbPacket {
    UsbPacket::handshake(pid)
}

fn configuration(endpoints: &[(u8, u8, u16, u8)]) -> Vec<u8> {
    let length = u16::try_from(18 + 7 * endpoints.len()).expect("fixture descriptor fits u16");
    let [low, high] = length.to_le_bytes();
    let count = u8::try_from(endpoints.len()).expect("fixture endpoint count fits u8");
    let mut descriptor = vec![
        9, 2, low, high, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, count, 0xff, 0, 0, 0,
    ];
    for &(address, attributes, size, interval) in endpoints {
        let [size_low, size_high] = size.to_le_bytes();
        descriptor.extend_from_slice(&[7, 5, address, attributes, size_low, size_high, interval]);
    }
    descriptor
}

const fn device_descriptor() -> [u8; 18] {
    [
        18, 1, 0, 2, 0, 0, 0, 64, 0x34, 0x12, 0x78, 0x56, 0, 1, 0, 0, 0, 1,
    ]
}

fn mixed_configuration() -> Vec<u8> {
    configuration(&[
        (1, 2, 512, 0),
        (0x81, 2, 512, 0),
        (2, 3, 8, 1),
        (0x82, 3, 8, 1),
        (3, 1, 8, 1),
        (0x83, 1, 8, 1),
    ])
}

fn runtime() -> HighSpeedBulkDevice {
    let mut device = HighSpeedBulkDevice::new(7).expect("runtime address must be valid");
    device
        .configure_from_configuration_descriptor(&mixed_configuration(), 1)
        .expect("mixed endpoint fixture must be valid");
    device
}

fn enumerated_device() -> (HighSpeedHost, HighSpeedDevice, Address) {
    let mut device = HighSpeedDevice::new(0, 2).expect("device fixture has two queue slots");
    device
        .configure_descriptors(device_descriptor(), mixed_configuration())
        .expect("mixed device descriptors must configure");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address must fit seven bits");
    host.enumerate(&mut device, address)
        .expect("mixed device must enumerate");
    (host, device, address)
}

#[test]
fn interrupt_endpoint_constructors_reject_empty_queues() {
    assert_eq!(
        HighSpeedInterruptOutEndpoint::new(0).expect_err("OUT needs a receive slot"),
        HighSpeedBulkOutError::InvalidBufferCapacity,
        "OUT wrapper must preserve the capacity error"
    );
    assert_eq!(
        HighSpeedInterruptInEndpoint::new(0).expect_err("IN needs a transmit slot"),
        HighSpeedInEndpointError::InvalidBufferCapacity,
        "IN wrapper must preserve the capacity error"
    );
}

#[test]
fn interrupt_out_accessors_and_halt_preserve_queued_data() {
    let mut endpoint = HighSpeedInterruptOutEndpoint::new(2).expect("two receive slots are valid");
    assert_eq!(
        endpoint.buffer_capacity(),
        2,
        "capacity reports packet slots"
    );
    assert_eq!(
        endpoint.receive_data_packet(&UsbPacket::data(DataPid::Data0, vec![1])),
        Ok(HandshakePid::Ack),
        "the first packet is accepted"
    );
    endpoint.set_halted(true);
    assert_eq!(
        endpoint.receive_data_packet(&UsbPacket::data(DataPid::Data1, vec![2])),
        Ok(HandshakePid::Stall),
        "halt blocks subsequent delivery"
    );
    assert_eq!(
        endpoint.buffered_packet_count(),
        1,
        "halt must not queue a rejected packet"
    );
    endpoint.set_halted(false);
    assert_eq!(
        endpoint.expected_data_pid(),
        DataPid::Data0,
        "clear halt resets the toggle"
    );
    assert_eq!(
        endpoint.pop_received_payload(),
        Some(vec![1]),
        "clear halt retains accepted data"
    );
}

#[test]
fn interrupt_in_halt_cancels_pending_ack_and_restarts_at_data0() {
    let mut endpoint = HighSpeedInterruptInEndpoint::new(2).expect("two transmit slots are valid");
    endpoint.enqueue_payload(&[1]).expect("first payload fits");
    assert_eq!(
        endpoint.receive_in_token(&token(TokenPid::In, 7, 1)),
        Ok(UsbPacket::data(DataPid::Data0, vec![1])),
        "initial IN uses DATA0"
    );
    endpoint
        .receive_ack(&handshake(HandshakePid::Ack))
        .expect("ACK retires the first packet");
    endpoint.enqueue_payload(&[2]).expect("second payload fits");
    assert_eq!(
        endpoint.expected_data_pid(),
        DataPid::Data1,
        "ACK advances the toggle"
    );
    assert_eq!(
        endpoint.receive_in_token(&token(TokenPid::In, 7, 1)),
        Ok(UsbPacket::data(DataPid::Data1, vec![2])),
        "second payload awaits ACK before halt is asserted"
    );
    endpoint.set_halted(true);
    assert_eq!(
        endpoint.receive_in_token(&token(TokenPid::In, 7, 1)),
        Ok(handshake(HandshakePid::Stall)),
        "halted IN returns STALL"
    );
    endpoint.set_halted(false);
    assert_eq!(
        endpoint.receive_ack(&handshake(HandshakePid::Ack)),
        Err(HighSpeedInEndpointError::AckWithoutPendingData),
        "clear halt cancels stale ACK context"
    );
    assert_eq!(
        endpoint.receive_in_token(&token(TokenPid::In, 7, 1)),
        Ok(UsbPacket::data(DataPid::Data0, vec![2])),
        "queued data survives and restarts at DATA0"
    );
    assert_eq!(
        HighSpeedBulkInEndpoint::new(1)
            .expect("one bulk slot is valid")
            .maximum_packet_size(),
        512,
        "bulk IN advertises its actual packet limit"
    );
}

#[test]
fn interrupt_out_device_reports_constructor_and_packet_errors() {
    for (address, endpoint, capacity, expected) in [
        (
            128,
            1,
            1,
            HighSpeedBulkOutDeviceError::Packet(PacketError::AddressOutOfRange(128)),
        ),
        (
            7,
            16,
            1,
            HighSpeedBulkOutDeviceError::Packet(PacketError::EndpointOutOfRange(16)),
        ),
        (
            7,
            1,
            0,
            HighSpeedBulkOutDeviceError::Endpoint(HighSpeedBulkOutError::InvalidBufferCapacity),
        ),
    ] {
        assert_eq!(
            HighSpeedInterruptOutDevice::new(address, endpoint, capacity)
                .expect_err("invalid device fixture must fail"),
            expected,
            "wrapper must retain constructor context"
        );
    }
    let mut device = HighSpeedInterruptOutDevice::new(7, 1, 1).expect("one OUT slot is valid");
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![1])),
        Err(HighSpeedBulkOutDeviceError::DataWithoutOutToken),
        "orphan data must retain its typed error"
    );
    assert_eq!(
        device.buffered_packet_count(),
        0,
        "orphan data must not be queued"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::Out, 7, 1)),
        Ok(None),
        "OUT opens a transaction"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![1])),
        Ok(Some(handshake(HandshakePid::Ack))),
        "interrupt OUT maps a full-buffer NYET to ACK"
    );
    assert_eq!(
        device.buffered_packet_count(),
        1,
        "accepted data occupies one slot"
    );
}

#[test]
fn isochronous_out_validation_and_in_queue_accounting_are_public() {
    for (capacity, maximum, expected) in [
        (
            0,
            8,
            HighSpeedIsochronousEndpointError::InvalidBufferCapacity,
        ),
        (
            1,
            0,
            HighSpeedIsochronousEndpointError::InvalidMaximumPacketSize(0),
        ),
        (
            1,
            1025,
            HighSpeedIsochronousEndpointError::InvalidMaximumPacketSize(1025),
        ),
    ] {
        assert_eq!(
            HighSpeedIsochronousOutEndpoint::new_with_transactions(capacity, maximum, 1)
                .expect_err("invalid isochronous dimensions must fail"),
            expected,
            "OUT constructor must report the rejected dimension"
        );
    }
    let mut endpoint =
        HighSpeedIsochronousInEndpoint::new(2, 8).expect("bounded IN fixture is valid");
    assert_eq!(endpoint.buffered_packet_count(), 0, "new queue is empty");
    endpoint
        .enqueue_payload(vec![1, 2])
        .expect("short payload fits");
    assert_eq!(
        endpoint.buffered_packet_count(),
        1,
        "enqueue occupies one packet slot"
    );
    assert_eq!(
        endpoint.next_packet(),
        Some(UsbPacket::data(DataPid::Data0, vec![1, 2])),
        "single-transaction IN emits DATA0"
    );
    assert_eq!(
        endpoint.buffered_packet_count(),
        0,
        "isochronous IN retires without an ACK"
    );
}

#[test]
fn interrupt_out_invalid_responses_preserve_the_pending_transaction() {
    for (address, endpoint, expected) in [
        (128, 1, PacketError::AddressOutOfRange(128)),
        (7, 16, PacketError::EndpointOutOfRange(16)),
    ] {
        assert_eq!(
            HighSpeedInterruptOutHost::new(address, endpoint)
                .expect_err("invalid token fields must fail"),
            HighSpeedInterruptOutHostError::Packet(expected),
            "host constructor must preserve token validation"
        );
    }
    let mut host = HighSpeedInterruptOutHost::new(7, 1).expect("valid interrupt host");
    host.start_transfer(vec![1])
        .expect("start the pending OUT transaction");
    assert_eq!(
        host.handle_response(&handshake(HandshakePid::Nyet)),
        Err(HighSpeedInterruptOutHostError::UnexpectedHandshake(
            HandshakePid::Nyet
        )),
        "interrupt OUT does not use bulk NYET flow control"
    );
    assert_eq!(
        host.handle_response(&UsbPacket::data(DataPid::Data0, vec![])),
        Err(HighSpeedInterruptOutHostError::UnexpectedPacket),
        "data is not an OUT handshake"
    );
    assert_eq!(
        host.expected_data_pid(),
        DataPid::Data0,
        "invalid responses must not advance toggle"
    );
    assert_eq!(
        host.handle_response(&handshake(HandshakePid::Ack)),
        Ok(HighSpeedInterruptOutHostProgress::Accepted),
        "a later valid ACK completes the original packet"
    );
}

#[test]
fn bulk_ping_retries_allow_the_configured_first_retry() {
    let mut host = HighSpeedBulkOutHost::with_retry_limit(7, 1, 1).expect("one retry is valid");
    host.start_transfer(vec![1; 513])
        .expect("two-packet transfer must start");
    let ping = HighSpeedBulkOutHostProgress::Transmit(vec![token(TokenPid::Ping, 7, 1)]);
    assert_eq!(
        host.handle_response(&handshake(HandshakePid::Nyet)),
        Ok(ping.clone()),
        "accepted first packet with NYET starts PING"
    );
    assert_eq!(
        host.handle_response(&handshake(HandshakePid::Nak)),
        Ok(ping),
        "the first PING NAK is within the configured retry budget"
    );
    assert_eq!(
        host.handle_response(&handshake(HandshakePid::Nak)),
        Err(HighSpeedBulkOutHostError::RetryLimitExceeded { limit: 1 }),
        "the second NAK exhausts the budget"
    );
}

#[test]
fn runtime_rejects_invalid_endpoint_operations_without_replacing_existing_state() {
    let mut device = runtime();
    let invalid_number = HighSpeedBulkDeviceError::Packet(PacketError::EndpointOutOfRange(16));
    assert_eq!(
        device.configure_bulk_out_endpoint(0, 1),
        Err(HighSpeedBulkDeviceError::EndpointZero),
        "OUT endpoint zero belongs to control transfers"
    );
    assert_eq!(
        device.configure_bulk_in_endpoint(16, 1),
        Err(invalid_number),
        "IN endpoint width is checked"
    );
    assert_eq!(
        device.configure_bulk_in_endpoint(1, 1),
        Err(HighSpeedBulkDeviceError::EndpointAlreadyConfigured {
            endpoint: 1,
            direction: EndpointDirection::In
        }),
        "duplicate IN direction must not replace its queue"
    );
    assert_eq!(
        device.enqueue_in_payload(16, &[]),
        Err(invalid_number),
        "enqueue validates endpoint width"
    );
    assert_eq!(
        device.pop_received_payload(16),
        Err(invalid_number),
        "dequeue validates endpoint width"
    );
    assert_eq!(
        device.set_halted(16, EndpointDirection::Out, true),
        Err(invalid_number),
        "halt validates endpoint width"
    );
    assert_eq!(
        device.pop_received_payload(4),
        Err(HighSpeedBulkDeviceError::EndpointNotConfigured {
            endpoint: 4,
            direction: EndpointDirection::Out
        }),
        "absent OUT endpoint must not silently look like an empty queue"
    );
    assert_eq!(
        device.endpoint_count(),
        6,
        "rejected operations leave the endpoint set intact"
    );
}

#[test]
fn duplicate_alternate_selection_is_rejected_before_runtime_replacement() {
    let mut device = runtime();
    device
        .enqueue_in_payload(1, &[9])
        .expect("existing queue accepts a payload");
    assert_eq!(
        device.configure_from_configuration_descriptor_with_alternates(
            &mixed_configuration(),
            1,
            &[(0, 0), (0, 0)]
        ),
        Err(HighSpeedBulkDeviceError::InvalidConfigurationDescriptor),
        "an interface may be selected only once"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 1)),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![9]))),
        "rejected selection retains queued data"
    );
}

#[test]
fn runtime_routes_ping_and_cancels_out_context_on_unrelated_packets() {
    let mut device = runtime();
    assert_eq!(
        device.handle_packet(&token(TokenPid::Ping, 7, 1)),
        Ok(Some(handshake(HandshakePid::Ack))),
        "bulk OUT PING reports capacity"
    );
    for packet in [
        token(TokenPid::Out, 6, 1),
        token(TokenPid::Out, 7, 4),
        token(TokenPid::Setup, 7, 1),
    ] {
        assert_eq!(
            device.handle_packet(&packet),
            Ok(None),
            "unaddressed, absent and control traffic is ignored"
        );
    }
    for interruption in [
        UsbPacket::sof(1).expect("valid SOF number"),
        handshake(HandshakePid::Nak),
    ] {
        assert_eq!(
            device.handle_packet(&token(TokenPid::Out, 7, 1)),
            Ok(None),
            "open OUT context"
        );
        assert_eq!(
            device.handle_packet(&interruption),
            Ok(None),
            "unrelated packet cancels context"
        );
        assert_eq!(
            device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![9])),
            Ok(None),
            "a DATA packet after cancellation must not reach the endpoint"
        );
    }
    assert_eq!(
        device.pop_received_payload(1),
        Ok(None),
        "canceled transactions never deliver data"
    );
}

#[test]
fn runtime_isochronous_enqueue_errors_preserve_the_queued_packet() {
    let mut device = runtime();
    assert_eq!(
        device.enqueue_in_payload(3, &[1; 9]),
        Err(HighSpeedBulkDeviceError::IsochronousEndpoint(
            HighSpeedIsochronousEndpointError::PayloadTooLarge {
                length: 9,
                maximum: 8,
            }
        )),
        "descriptor packet limit is applied before enqueue"
    );
    device
        .enqueue_in_payload(3, &[2])
        .expect("first payload fits the single slot");
    assert_eq!(
        device.enqueue_in_payload(3, &[3]),
        Err(HighSpeedBulkDeviceError::IsochronousEndpoint(
            HighSpeedIsochronousEndpointError::BufferFull
        )),
        "full isochronous queue returns its typed error"
    );
    assert_eq!(
        device.handle_packet(&token(TokenPid::In, 7, 3)),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![2]))),
        "enqueue errors retain the accepted payload"
    );
}

#[test]
fn control_debug_and_packet_bus_reset_report_current_address() {
    let mut device = HighSpeedControlDevice::new(0).expect("default control address is valid");
    device
        .configure_descriptors(device_descriptor(), mixed_configuration())
        .expect("valid descriptors");
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("control-only model must enumerate");
    assert_eq!(
        format!("{device:?}"),
        format!("HighSpeedControlDevice {{ address: {address:?}, .. }}"),
        "Debug reports current address without exposing internal endpoint storage"
    );
    UsbPacketBus::bus_reset(&mut device).expect("packet-level control reset succeeds");
    assert_eq!(
        device.address().get(),
        0,
        "trait reset returns to the default address"
    );
    assert_eq!(
        device.selected_configuration(),
        0,
        "trait reset clears configuration"
    );
}

#[test]
fn control_descriptor_validation_preserves_inner_errors() {
    let mut control = HighSpeedControlDevice::new(0).expect("valid control address");
    let mut malformed = device_descriptor();
    malformed[0] = 17;
    assert_eq!(
        control.configure_descriptors(malformed, mixed_configuration()),
        Err(HighSpeedControlDeviceError::Device(
            DeviceError::InvalidDeviceDescriptor
        )),
        "high-speed fields do not bypass base descriptor validation"
    );
    assert_eq!(
        HighSpeedDevice::new(0, 0).expect_err("non-control queues require capacity"),
        HighSpeedDeviceError::Bulk(HighSpeedBulkDeviceError::InvalidBufferCapacity),
        "complete device rejects zero capacity"
    );
    assert_eq!(
        HighSpeedDevice::new(128, 1).expect_err("device address must fit"),
        HighSpeedDeviceError::Control(HighSpeedControlDeviceError::Packet(
            PacketError::AddressOutOfRange(128)
        )),
        "complete device preserves control constructor context"
    );
    let mut device = HighSpeedDevice::new(0, 1).expect("valid complete device");
    assert_eq!(
        device.configure_descriptors(device_descriptor(), configuration(&[(1, 2, 64, 0)])),
        Err(HighSpeedDeviceError::Bulk(
            HighSpeedBulkDeviceError::InvalidConfigurationDescriptor
        )),
        "runtime descriptor validation rejects undersized high-speed bulk packets"
    );
    assert_eq!(
        device.configure_descriptors(malformed, mixed_configuration()),
        Err(HighSpeedDeviceError::Control(
            HighSpeedControlDeviceError::Device(DeviceError::InvalidDeviceDescriptor)
        )),
        "complete device also preserves the base descriptor error"
    );
}

#[test]
fn string_language_wrappers_serve_valid_tables_and_preserve_validation_errors() {
    let mut control = HighSpeedControlDevice::new(0).expect("valid control address");
    let mut device = HighSpeedDevice::new(0, 1).expect("valid complete device");
    for (languages, expected) in [
        (vec![(0, vec![])], DeviceError::InvalidStringLanguageId),
        (
            vec![(0x0409, vec![]), (0x0409, vec![])],
            DeviceError::DuplicateStringLanguageId(0x0409),
        ),
        (
            vec![(0x0409, vec![]); 127],
            DeviceError::TooManyStringLanguages { count: 127 },
        ),
        (
            vec![(0x0409, vec![String::new(); 256])],
            DeviceError::TooManyStringDescriptors { count: 256 },
        ),
        (
            vec![(0x0409, vec!["a".repeat(127)])],
            DeviceError::StringDescriptorTooLong { utf16_units: 127 },
        ),
    ] {
        assert_eq!(
            control.configure_string_descriptor_languages(languages.clone()),
            Err(expected),
            "control wrapper must preserve the language validation error"
        );
        assert_eq!(
            device.configure_string_descriptor_languages(languages),
            Err(HighSpeedDeviceError::Device(expected)),
            "complete device must retain the language error variant"
        );
    }
    control
        .configure_string_descriptor_languages(vec![(0x0409, vec!["Hi".into()])])
        .expect("valid English string table");
    device
        .configure_string_descriptor_languages(vec![(0x0409, vec!["OK".into()])])
        .expect("valid second string table");
    let address = Address::new(0).expect("default address fits");
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.read_string_descriptor(&mut control, address, 1, 0x0409),
        Ok(vec![6, 3, b'H', 0, b'i', 0]),
        "control wrapper serves UTF-16LE strings"
    );
    assert_eq!(
        host.read_string_descriptor(&mut device, address, 1, 0x0409),
        Ok(vec![6, 3, b'O', 0, b'K', 0]),
        "complete device serves its configured string table"
    );
}

#[test]
fn direct_device_halts_stay_synchronized_with_control_status() {
    let (mut host, mut device, address) = enumerated_device();
    for number in [1, 2] {
        for direction in [EndpointDirection::Out, EndpointDirection::In] {
            let endpoint = Endpoint::new(number).expect("configured endpoint number fits");
            device
                .set_halted(number, direction, true)
                .expect("bulk and interrupt endpoints can halt");
            assert_eq!(
                host.get_endpoint_status(&mut device, address, endpoint, direction),
                Ok(1),
                "direct halt must also set the control-plane ENDPOINT_HALT bit"
            );
            device
                .set_halted(number, direction, false)
                .expect("clear a configured halt");
            assert_eq!(
                host.get_endpoint_status(&mut device, address, endpoint, direction),
                Ok(0),
                "direct clear must also clear the control-plane ENDPOINT_HALT bit"
            );
        }
    }
    assert_eq!(
        device.set_halted(16, EndpointDirection::In, true),
        Err(HighSpeedDeviceError::Bulk(
            HighSpeedBulkDeviceError::Packet(PacketError::EndpointOutOfRange(16))
        )),
        "invalid halt endpoint must preserve width error"
    );
    assert_eq!(
        device.set_halted(4, EndpointDirection::In, true),
        Err(HighSpeedDeviceError::Bulk(
            HighSpeedBulkDeviceError::EndpointNotConfigured {
                endpoint: 4,
                direction: EndpointDirection::In,
            }
        )),
        "absent endpoint cannot acquire halt state"
    );
    assert_eq!(
        device.set_halted(3, EndpointDirection::Out, true),
        Err(HighSpeedDeviceError::Bulk(
            HighSpeedBulkDeviceError::IsochronousEndpointCannotHalt {
                endpoint: 3,
                direction: EndpointDirection::Out,
            }
        )),
        "isochronous endpoints cannot acquire halt state"
    );
}

#[test]
fn complete_device_ignores_orphan_packets_and_reports_malformed_setup() {
    let (_, mut device, _) = enumerated_device();
    for packet in [
        token(TokenPid::Out, 6, 1),
        UsbPacket::data(DataPid::Data0, vec![]),
        handshake(HandshakePid::Ack),
        UsbPacket::sof(1).expect("valid SOF"),
        handshake(HandshakePid::Nak),
    ] {
        assert_eq!(
            device.handle_packet(&packet),
            Ok(None),
            "unaddressed or orphan packets must not respond"
        );
    }
    assert_eq!(
        device.handle_packet(&token(TokenPid::Setup, 7, 0)),
        Ok(None),
        "SETUP opens control context"
    );
    let request = SetupPacket::new(0x80, 6, 0x0100, 0, 18);
    assert_eq!(
        device.handle_packet(&UsbPacket::data(
            DataPid::Data1,
            request.to_bytes().to_vec()
        )),
        Err(HighSpeedDeviceError::Device(
            DeviceError::InvalidSetupDataPid(DataPid::Data1)
        )),
        "SETUP data requires DATA0 and retains the underlying typed error"
    );
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum WireError {
    #[error(transparent)]
    Device(#[from] HighSpeedDeviceError),
    #[error("injected packet transport failure")]
    Injected,
}

struct ScriptedBus {
    device: HighSpeedDevice,
    responses: VecDeque<Result<Option<UsbPacket>, WireError>>,
    sent: Vec<UsbPacket>,
    reset_error: Option<WireError>,
}

impl UsbPacketBus for ScriptedBus {
    type Error = WireError;

    fn set_high_speed_microframe(&mut self, ordinal: u64) {
        self.device.set_high_speed_microframe(ordinal);
    }

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.sent.push(packet.clone());
        match self.responses.pop_front() {
            Some(response) => response,
            None => self.device.handle_packet(packet).map_err(Into::into),
        }
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        if let Some(error) = self.reset_error.take() {
            return Err(error);
        }
        self.device.bus_reset().map_err(Into::into)
    }
}

fn periodic_fixture(
    input: bool,
    isochronous: bool,
    transactions: u8,
) -> (HighSpeedHost, ScriptedBus, Address, Endpoint) {
    let mut device = HighSpeedDevice::new(0, 3).expect("three packet slots are valid");
    device
        .configure_descriptors(
            device_descriptor(),
            configuration(&[(
                if input { 0x81 } else { 1 },
                if isochronous { 1 } else { 3 },
                8 | (u16::from(transactions - 1) << 11),
                1,
            )]),
        )
        .expect("single periodic endpoint descriptor is valid");
    let mut bus = ScriptedBus {
        device,
        responses: VecDeque::new(),
        sent: Vec::new(),
        reset_error: None,
    };
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("periodic endpoint fits");
    host.enumerate(&mut bus, address)
        .expect("scripted bus delegates enumeration to the real device");
    bus.sent.clear();
    (host, bus, address, endpoint)
}

#[test]
fn periodic_in_reports_silence_and_wrong_packet_kinds_without_retry() {
    let (mut host, mut bus, address, endpoint) = periodic_fixture(true, true, 1);
    bus.responses.push_back(Ok(None));
    assert_eq!(
        host.poll_isochronous_in(&mut bus, address, endpoint, HighSpeedMicroframe::new(0)),
        Ok(Some(HostTransactionResponse::NoResponse)),
        "silence is a completed isochronous opportunity"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut bus, address, endpoint, HighSpeedMicroframe::new(0)),
        Ok(None),
        "same microframe must not retry a silent IN"
    );
    bus.responses
        .push_back(Ok(Some(handshake(HandshakePid::Ack))));
    assert_eq!(
        host.poll_isochronous_in(&mut bus, address, endpoint, HighSpeedMicroframe::new(1)),
        Ok(Some(HostTransactionResponse::Unexpected(handshake(
            HandshakePid::Ack
        )))),
        "isochronous IN cannot accept a handshake as payload"
    );
    assert_eq!(
        bus.sent.len(),
        2,
        "each service opportunity emits exactly one IN token"
    );
}

#[test]
fn periodic_interrupt_transport_errors_propagate_from_in_and_out() {
    let (mut input_host, mut input_bus, address, endpoint) = periodic_fixture(true, false, 1);
    input_bus.responses.push_back(Err(WireError::Injected));
    assert_eq!(
        input_host.poll_interrupt_in(
            &mut input_bus,
            address,
            endpoint,
            HighSpeedMicroframe::new(0)
        ),
        Err(HighSpeedPeriodicTransferError::Bus(WireError::Injected)),
        "IN transport error must not become silence"
    );
    assert_eq!(
        input_host.poll_interrupt_in(
            &mut input_bus,
            address,
            endpoint,
            HighSpeedMicroframe::new(0)
        ),
        Ok(Some(HostTransactionResponse::Nak)),
        "a failed interrupt exchange does not consume its scheduling opportunity"
    );
    let (mut output_host, mut output_bus, output_address, output_endpoint) =
        periodic_fixture(false, false, 1);
    output_bus
        .responses
        .extend([Ok(None), Err(WireError::Injected)]);
    assert_eq!(
        output_host.send_interrupt_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            HighSpeedMicroframe::new(0),
            vec![1]
        ),
        Err(HighSpeedPeriodicTransferError::Bus(WireError::Injected)),
        "OUT data-stage transport failure must retain its cause"
    );
    assert_eq!(
        output_host.send_interrupt_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            HighSpeedMicroframe::new(0),
            vec![2]
        ),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "interrupt OUT may retry after transport failure"
    );
}

#[test]
fn failed_reset_preserves_host_periodic_schedule_and_device_configuration() {
    let (mut host, mut bus, address, endpoint) = periodic_fixture(true, false, 1);
    let now = HighSpeedMicroframe::new(4);
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, endpoint, now),
        Ok(Some(HostTransactionResponse::Nak)),
        "initial poll consumes the service opportunity"
    );
    bus.reset_error = Some(WireError::Injected);
    assert_eq!(
        host.bus_reset(&mut bus),
        Err(WireError::Injected),
        "failed reset must preserve the transport error"
    );
    assert_eq!(
        bus.device.address(),
        address,
        "failed reset does not reach the device"
    );
    let sent_before = bus.sent.len();
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, endpoint, now),
        Ok(None),
        "failed reset must not clear the consumed host schedule"
    );
    assert_eq!(bus.sent.len(), sent_before, "not-due poll emits no packet");
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, endpoint, HighSpeedMicroframe::new(5)),
        Ok(Some(HostTransactionResponse::Nak)),
        "host and device remain usable after failed reset"
    );
    host.bus_reset(&mut bus)
        .expect("a later bus reset must recover");
    assert_eq!(
        bus.device.address().get(),
        0,
        "successful reset restores address zero"
    );
    assert_eq!(
        bus.device.endpoint_count(),
        0,
        "successful reset deactivates endpoints"
    );
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, endpoint, HighSpeedMicroframe::new(6)),
        Err(HighSpeedPeriodicTransferError::EndpointNotActive {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "successful reset also removes the host's active endpoint descriptors"
    );
}

#[test]
fn failed_configuration_and_interface_requests_preserve_consumed_schedule() {
    for set_interface in [false, true] {
        let (mut host, mut bus, address, endpoint) = periodic_fixture(true, false, 1);
        let now = HighSpeedMicroframe::new(4);
        assert_eq!(
            host.poll_interrupt_in(&mut bus, address, endpoint, now),
            Ok(Some(HostTransactionResponse::Nak)),
            "initial poll consumes the service opportunity"
        );
        bus.responses.push_back(Err(WireError::Injected));
        let result = if set_interface {
            host.set_interface(&mut bus, address, 0, 0)
        } else {
            host.set_configuration(&mut bus, address, 1)
        };
        assert_eq!(
            result,
            Err(StandardRequestError::Bus(WireError::Injected)),
            "failed standard request must retain the original transport error"
        );
        let sent_before = bus.sent.len();
        assert_eq!(
            host.poll_interrupt_in(&mut bus, address, endpoint, now),
            Ok(None),
            "failed request must not clear the periodic schedule"
        );
        assert_eq!(bus.sent.len(), sent_before, "not-due poll emits no packet");
        if set_interface {
            host.set_interface(&mut bus, address, 0, 0)
                .expect("a subsequent SET_INTERFACE must recover");
        } else {
            host.set_configuration(&mut bus, address, 1)
                .expect("a subsequent SET_CONFIGURATION must recover");
        }
        assert_eq!(
            host.poll_interrupt_in(&mut bus, address, endpoint, now),
            Ok(Some(HostTransactionResponse::Nak)),
            "successful request resets the schedule and retains an active endpoint"
        );
    }
}

#[test]
fn periodic_validation_errors_do_not_emit_packets_or_consume_time() {
    let (mut host, mut bus, address, endpoint) = periodic_fixture(true, false, 1);
    let now = HighSpeedMicroframe::new(0);
    let absent = Endpoint::new(2).expect("absent endpoint number fits");
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, absent, now),
        Err(HighSpeedPeriodicTransferError::EndpointNotActive {
            endpoint: absent,
            direction: EndpointDirection::In,
        }),
        "an inactive endpoint cannot acquire a schedule"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut bus, address, endpoint, now),
        Err(HighSpeedPeriodicTransferError::NotIsochronousEndpoint {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "isochronous API rejects interrupt endpoints"
    );
    assert!(
        bus.sent.is_empty(),
        "validation must precede transport calls"
    );
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, endpoint, HighSpeedMicroframe::new(2)),
        Ok(Some(HostTransactionResponse::Nak)),
        "first valid call remains due"
    );
    let sent_before = bus.sent.len();
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, endpoint, HighSpeedMicroframe::new(1)),
        Err(HighSpeedPeriodicTransferError::NonMonotonicMicroframe {
            previous: 2,
            current: 1,
        }),
        "a past microframe must retain both timepoints in its error"
    );
    assert_eq!(
        bus.sent.len(),
        sent_before,
        "time regression emits no traffic"
    );

    let (mut output_host, mut output_bus, output_address, output_endpoint) =
        periodic_fixture(false, true, 1);
    assert_eq!(
        output_host.send_interrupt_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            now,
            vec![1]
        ),
        Err(HighSpeedPeriodicTransferError::NotInterruptEndpoint {
            endpoint: output_endpoint,
            direction: EndpointDirection::Out,
        }),
        "interrupt API rejects isochronous endpoints"
    );
    assert_eq!(
        output_host.send_isochronous_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            HighSpeedMicroframe::new(9),
            vec![1; 9]
        ),
        Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
            length: 9,
            maximum: 8
        }),
        "oversized OUT data is rejected before scheduling or transport"
    );
    assert!(
        output_bus.sent.is_empty(),
        "invalid OUT calls emit no traffic"
    );
    assert_eq!(
        output_host.send_isochronous_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            now,
            vec![1]
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "invalid future request must not advance the host clock"
    );
}

#[test]
fn periodic_isochronous_bursts_use_descriptor_pid_sequences_without_acks() {
    for transactions in 1..=3 {
        let (mut input_host, mut input_bus, input_address, input_endpoint) =
            periodic_fixture(true, true, transactions);
        let (mut output_host, mut output_bus, output_address, output_endpoint) =
            periodic_fixture(false, true, transactions);
        let now = HighSpeedMicroframe::new(0);
        for index in 0..transactions {
            input_bus
                .device
                .enqueue_in_payload(1, &[index; 8])
                .expect("the declared burst fits the three-slot IN queue");
        }
        for index in 0..transactions {
            assert_eq!(
                input_host.poll_isochronous_in(&mut input_bus, input_address, input_endpoint, now),
                Ok(Some(HostTransactionResponse::IsochronousData(vec![
                    index;
                    8
                ]))),
                "IN burst returns each queued payload in order"
            );
            assert_eq!(
                output_host.send_isochronous_out(
                    &mut output_bus,
                    output_address,
                    output_endpoint,
                    now,
                    vec![index; 8]
                ),
                Ok(Some(HostTransactionResponse::IsochronousOut)),
                "OUT burst uses the next declared transaction slot"
            );
        }
        assert_eq!(
            input_host.poll_isochronous_in(&mut input_bus, input_address, input_endpoint, now),
            Ok(None),
            "IN descriptor ceiling prevents a fourth transaction"
        );
        assert_eq!(
            output_host.send_isochronous_out(
                &mut output_bus,
                output_address,
                output_endpoint,
                now,
                vec![]
            ),
            Ok(None),
            "OUT descriptor ceiling prevents an extra transaction"
        );
        assert_eq!(
            input_bus.sent,
            vec![token(TokenPid::In, 7, 1); usize::from(transactions)],
            "isochronous IN sends tokens without ACKs"
        );
        let expected_pids: &[DataPid] = match transactions {
            1 => &[DataPid::Data0],
            2 => &[DataPid::Mdata, DataPid::Data1],
            _ => &[DataPid::Mdata, DataPid::Mdata, DataPid::Data2],
        };
        let expected_out: Vec<UsbPacket> = expected_pids
            .iter()
            .enumerate()
            .flat_map(|(index, pid)| {
                let byte = u8::try_from(index).expect("burst index fits u8");
                [
                    token(TokenPid::Out, 7, 1),
                    UsbPacket::data(*pid, vec![byte; 8]),
                ]
            })
            .collect();
        assert_eq!(
            output_bus.sent, expected_out,
            "OUT PIDs match the high-bandwidth burst shape"
        );
        output_bus.set_high_speed_microframe(1);
        for index in 0..transactions {
            assert_eq!(
                output_bus.device.pop_received_payload(1),
                Ok(Some(vec![index; 8])),
                "completed OUT burst publishes in order at the microframe boundary"
            );
        }
        assert_eq!(
            output_bus.device.pop_received_payload(1),
            Ok(None),
            "no extra OUT payload was queued by the not-due call"
        );
    }
}

#[test]
fn periodic_isochronous_transport_errors_consume_only_the_failed_microframe() {
    let (mut input_host, mut input_bus, input_address, input_endpoint) =
        periodic_fixture(true, true, 1);
    input_bus.responses.push_back(Err(WireError::Injected));
    assert_eq!(
        input_host.poll_isochronous_in(
            &mut input_bus,
            input_address,
            input_endpoint,
            HighSpeedMicroframe::new(0)
        ),
        Err(HighSpeedPeriodicTransferError::Bus(WireError::Injected)),
        "IN transport failure must retain its cause"
    );
    assert_eq!(
        input_host.poll_isochronous_in(
            &mut input_bus,
            input_address,
            input_endpoint,
            HighSpeedMicroframe::new(0)
        ),
        Ok(None),
        "isochronous IN transport failure must not allow an implicit retry"
    );
    input_bus
        .device
        .enqueue_in_payload(1, &[7])
        .expect("recovery payload fits");
    assert_eq!(
        input_host.poll_isochronous_in(
            &mut input_bus,
            input_address,
            input_endpoint,
            HighSpeedMicroframe::new(1)
        ),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![7]))),
        "a later microframe can recover without resetting the host"
    );
    let (mut output_host, mut output_bus, output_address, output_endpoint) =
        periodic_fixture(false, true, 1);
    output_bus
        .responses
        .extend([Ok(None), Err(WireError::Injected)]);
    assert_eq!(
        output_host.send_isochronous_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            HighSpeedMicroframe::new(0),
            vec![1]
        ),
        Err(HighSpeedPeriodicTransferError::Bus(WireError::Injected)),
        "OUT data-stage transport failure must retain its cause"
    );
    assert_eq!(
        output_host.send_isochronous_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            HighSpeedMicroframe::new(0),
            vec![1]
        ),
        Ok(None),
        "isochronous OUT transport failure must not allow an implicit retry"
    );
    assert_eq!(
        output_host.send_isochronous_out(
            &mut output_bus,
            output_address,
            output_endpoint,
            HighSpeedMicroframe::new(1),
            vec![2]
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "later OUT opportunities remain usable"
    );
    assert_eq!(
        output_bus.sent.len(),
        4,
        "failed microframe is not retransmitted"
    );
}

#[test]
fn periodic_oversized_in_responses_retain_limits_and_consume_the_opportunity() {
    for isochronous in [false, true] {
        let (mut host, mut bus, address, endpoint) = periodic_fixture(true, isochronous, 1);
        bus.responses
            .push_back(Ok(Some(UsbPacket::data(DataPid::Data0, vec![0; 9]))));
        if !isochronous {
            bus.responses.push_back(Ok(None));
        }
        let now = HighSpeedMicroframe::new(0);
        let result = if isochronous {
            host.poll_isochronous_in(&mut bus, address, endpoint, now)
        } else {
            host.poll_interrupt_in(&mut bus, address, endpoint, now)
        };
        assert_eq!(
            result,
            Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
                length: 9,
                maximum: 8
            }),
            "oversized IN data retains the received and advertised lengths"
        );
        let sent_before = bus.sent.len();
        let repeated = if isochronous {
            host.poll_isochronous_in(&mut bus, address, endpoint, now)
        } else {
            host.poll_interrupt_in(&mut bus, address, endpoint, now)
        };
        assert_eq!(
            repeated,
            Ok(None),
            "oversized response consumed its scheduling opportunity"
        );
        assert_eq!(bus.sent.len(), sent_before, "not-due call sends no traffic");
    }
}
