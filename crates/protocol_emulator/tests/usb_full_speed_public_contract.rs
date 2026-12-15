// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public packet-bus contracts for full-/low-speed USB and the shared packet codec.

use std::collections::VecDeque;
use std::num::NonZeroUsize;

use anyhow::Result;
use protocol_emulator::usb::{
    Address, BulkTransferError, ControlRequestError, DataPid, DeviceError, Endpoint,
    EndpointDirection, EndpointError, EnumerationError, FullSpeedDevice, FullSpeedHost,
    HandshakePid, HostTransactionResponse, LineState, PacketError, SetupPacket,
    StandardRequestError, TokenPid, UsbPacket, UsbPacketBus,
};

const DEVICE_DESCRIPTOR: [u8; 18] = [
    18, 1, 0, 2, 0, 0, 0, 8, 0x34, 0x12, 0x78, 0x56, 0, 1, 0, 0, 0, 1,
];

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum PeerError {
    #[error("transport failed at exchange {0}")]
    Transport(usize),
    #[error("peer script exhausted")]
    Exhausted,
}

#[derive(Default)]
struct Peer {
    replies: VecDeque<Result<Option<UsbPacket>, PeerError>>,
    sent: Vec<UsbPacket>,
}

impl Peer {
    fn reply(&mut self, response: Option<UsbPacket>) {
        self.replies.push_back(Ok(response));
    }

    fn setup(&mut self) {
        self.reply(None);
        self.reply(Some(UsbPacket::handshake(HandshakePid::Ack)));
    }

    fn data_in(&mut self, pid: DataPid, payload: &[u8]) {
        self.reply(Some(UsbPacket::data(pid, payload.to_vec())));
        self.reply(None);
    }

    fn status_out(&mut self) {
        self.reply(None);
        self.reply(Some(UsbPacket::handshake(HandshakePid::Ack)));
    }

    fn status_request(&mut self) {
        self.setup();
        self.data_in(DataPid::Data1, &[]);
    }

    fn control_read(&mut self, payload: &[u8]) {
        self.setup();
        for (index, chunk) in payload.chunks(8).enumerate() {
            self.data_in(
                if index % 2 == 0 {
                    DataPid::Data1
                } else {
                    DataPid::Data0
                },
                chunk,
            );
        }
        self.status_out();
    }

    fn enumeration(&mut self, configuration: &[u8]) {
        self.control_read(&DEVICE_DESCRIPTOR);
        self.status_request();
        self.control_read(&configuration[..9]);
        if configuration.len() > 9 {
            self.control_read(configuration);
        }
        self.status_request();
    }

    fn assert_consumed(&self) {
        assert!(
            self.replies.is_empty(),
            "host must consume exactly the scripted transaction stages"
        );
    }
}

impl UsbPacketBus for Peer {
    type Error = PeerError;

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.sent.push(packet.clone());
        self.replies.pop_front().ok_or(PeerError::Exhausted)?
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn configuration(interface_count: u8, descriptors: &[u8]) -> Result<Vec<u8>> {
    let total_length = u16::try_from(9 + descriptors.len())?;
    let mut bytes = vec![9, 2, 0, 0, interface_count, 1, 0, 0x80, 50];
    bytes[2..4].copy_from_slice(&total_length.to_le_bytes());
    bytes.extend_from_slice(descriptors);
    Ok(bytes)
}

fn alternates(endpoint_type: u8, second_address: u8) -> Result<Vec<u8>> {
    configuration(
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
            0x81,
            endpoint_type,
            8,
            0,
            10,
            9,
            4,
            0,
            1,
            1,
            0xff,
            0,
            0,
            0,
            7,
            5,
            second_address,
            endpoint_type,
            8,
            0,
            10,
        ],
    )
}

fn control_device() -> Result<FullSpeedDevice> {
    let mut device = FullSpeedDevice::new(Address::new(0)?);
    for direction in [EndpointDirection::Out, EndpointDirection::In] {
        device.configure_endpoint(Endpoint::new(0)?, direction, 8)?;
    }
    Ok(device)
}

fn configured_device(descriptor: Vec<u8>) -> Result<FullSpeedDevice> {
    let mut device = control_device()?;
    device.configure_descriptors(DEVICE_DESCRIPTOR, descriptor)?;
    Ok(device)
}

fn raw_setup(device: &mut FullSpeedDevice, request: SetupPacket) -> Result<()> {
    assert_eq!(
        device.handle_packet(&UsbPacket::token(
            TokenPid::Setup,
            device.address().get(),
            0
        )?)?,
        None,
        "SETUP token must arm endpoint zero without replying"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(
            DataPid::Data0,
            request.to_bytes().to_vec()
        ))?,
        Some(UsbPacket::handshake(HandshakePid::Ack)),
        "valid SETUP framing must be acknowledged even when its request will stall"
    );
    Ok(())
}

fn raw_out(
    device: &mut FullSpeedDevice,
    pid: DataPid,
    payload: &[u8],
) -> Result<Option<UsbPacket>> {
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::Out, device.address().get(), 0)?)?,
        None,
        "OUT token must wait for its data packet"
    );
    Ok(device.handle_packet(&UsbPacket::data(pid, payload.to_vec()))?)
}

fn status_in(device: &mut FullSpeedDevice) -> Result<()> {
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::In, device.address().get(), 0)?)?,
        Some(UsbPacket::data(DataPid::Data1, Vec::new())),
        "status stage must return empty DATA1"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack))?,
        None,
        "status ACK must complete the pending action without a response"
    );
    Ok(())
}

#[test]
fn shared_high_speed_decoder_rejects_short_or_non_idle_framing() {
    for length in 0..50 {
        assert_eq!(
            UsbPacket::decode_high_speed_line_states(&vec![LineState::J; length]),
            Err(PacketError::InvalidFraming),
            "short input of length {length} must fail framing"
        );
    }
    let mut trace = UsbPacket::handshake(HandshakePid::Ack).high_speed_line_states();
    trace[0] = LineState::K;
    assert_eq!(
        UsbPacket::decode_high_speed_line_states(&trace),
        Err(PacketError::InvalidFraming),
        "a complete packet must still start at idle J"
    );
}

#[test]
fn configuration_parser_rejects_bad_nested_lengths_and_interface_count() -> Result<()> {
    for nested in [vec![0, 0x24], vec![1, 0x24], vec![3, 0x24]] {
        let mut device = control_device()?;
        assert_eq!(
            device.configure_descriptors(DEVICE_DESCRIPTOR, configuration(0, &nested)?),
            Err(DeviceError::InvalidConfigurationDescriptor),
            "nested descriptor length must fit its bounds"
        );
    }
    let duplicate = [
        9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 0x81, 2, 8, 0, 0, 7, 5, 0x81, 2, 8, 0, 0,
    ];
    let mut device = control_device()?;
    assert_eq!(
        device.configure_descriptors(DEVICE_DESCRIPTOR, configuration(1, &duplicate)?),
        Err(DeviceError::InvalidConfigurationDescriptor),
        "one alternate cannot repeat an endpoint address"
    );
    assert_eq!(
        device.configure_descriptors(
            DEVICE_DESCRIPTOR,
            configuration(2, &[9, 4, 0, 0, 0, 0xff, 0, 0, 0])?
        ),
        Err(DeviceError::InvalidConfigurationDescriptor),
        "declared interface count must match unique interfaces"
    );
    Ok(())
}

#[test]
fn enumeration_rejects_configuration_length_changed_after_header_read() -> Result<()> {
    let original = configuration(1, &[9, 4, 0, 0, 0, 0xff, 0, 0, 0])?;
    let mut changed = original.clone();
    changed[2] = 17;
    let mut peer = Peer::default();
    peer.control_read(&DEVICE_DESCRIPTOR);
    peer.status_request();
    peer.control_read(&original[..9]);
    peer.control_read(&changed);
    assert_eq!(
        FullSpeedHost::new().enumerate(&mut peer, Address::new(7)?),
        Err(EnumerationError::InvalidConfigurationDescriptor(0)),
        "full descriptor must agree with its own embedded total length"
    );
    peer.assert_consumed();
    Ok(())
}

#[test]
fn replacing_class_in_registration_changes_the_public_response() -> Result<()> {
    let mut device = control_device()?;
    let request = SetupPacket::new(0xc0, 0x41, 0, 0, 4);
    device.configure_class_control_in(request, vec![1, 2, 3, 4])?;
    device.configure_class_control_in(request, vec![9, 8])?;
    assert_eq!(
        FullSpeedHost::new().class_control_in(&mut device, Address::new(0)?, request, 8)?,
        vec![9, 8],
        "replacement must supersede the old response and retain short-packet semantics"
    );
    Ok(())
}

#[test]
fn repeated_class_out_registration_preserves_completed_history() -> Result<()> {
    let mut device = control_device()?;
    let request = SetupPacket::new(0x40, 0x42, 0, 0, 2);
    device.configure_class_control_out(request)?;
    let mut host = FullSpeedHost::new();
    host.class_control_out(&mut device, Address::new(0)?, request, &[1, 2], 8)?;
    device.configure_class_control_out(request)?;
    host.class_control_out(&mut device, Address::new(0)?, request, &[3, 4], 8)?;
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some([vec![1, 2], vec![3, 4]].as_slice()),
        "idempotent registration must not discard previously completed transfers"
    );
    Ok(())
}

#[test]
fn extra_class_out_data_cannot_replace_payload_waiting_for_status_ack() -> Result<()> {
    let mut device = control_device()?;
    let request = SetupPacket::new(0x40, 0x43, 0, 0, 2);
    device.configure_class_control_out(request)?;
    raw_setup(&mut device, request)?;
    assert_eq!(
        raw_out(&mut device, DataPid::Data1, &[1, 2])?,
        Some(UsbPacket::handshake(HandshakePid::Ack)),
        "the exact requested data must be accepted"
    );
    assert_eq!(
        raw_out(&mut device, DataPid::Data0, &[9, 9])?,
        Some(UsbPacket::handshake(HandshakePid::Stall)),
        "a new packet after wLength is complete must stall, not append"
    );
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some([].as_slice()),
        "payload must not publish before status ACK"
    );
    status_in(&mut device)?;
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some([vec![1, 2]].as_slice()),
        "status ACK must publish only the originally accepted bytes"
    );
    Ok(())
}

#[test]
fn halted_class_out_can_retry_the_same_data_after_unhalt() -> Result<()> {
    let mut device = control_device()?;
    let request = SetupPacket::new(0x40, 0x44, 0, 0, 2);
    device.configure_class_control_out(request)?;
    raw_setup(&mut device, request)?;
    device.set_endpoint_halted(Endpoint::new(0)?, EndpointDirection::Out, true)?;
    assert_eq!(
        raw_out(&mut device, DataPid::Data1, &[1, 2])?,
        Some(UsbPacket::handshake(HandshakePid::Stall)),
        "a halted endpoint must not advance the data stage"
    );
    device.set_endpoint_halted(Endpoint::new(0)?, EndpointDirection::Out, false)?;
    assert_eq!(
        raw_out(&mut device, DataPid::Data1, &[1, 2])?,
        Some(UsbPacket::handshake(HandshakePid::Ack)),
        "unhalting must permit the original data PID to complete"
    );
    status_in(&mut device)?;
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some([vec![1, 2]].as_slice()),
        "the halted attempt must not duplicate payload bytes"
    );
    Ok(())
}

#[test]
fn class_in_checks_cumulative_length_not_only_individual_packets() -> Result<()> {
    let mut peer = Peer::default();
    peer.setup();
    peer.data_in(DataPid::Data1, &[1; 8]);
    peer.data_in(DataPid::Data0, &[2; 2]);
    assert_eq!(
        FullSpeedHost::new().class_control_in(
            &mut peer,
            Address::new(0)?,
            SetupPacket::new(0xc0, 1, 0, 0, 9),
            8
        ),
        Err(ControlRequestError::ResponseTooLong {
            expected: 9,
            actual: 10
        }),
        "legal individual packet sizes must still obey total wLength"
    );
    peer.assert_consumed();
    Ok(())
}

#[test]
fn class_in_acknowledges_duplicate_data_without_appending_it() -> Result<()> {
    let mut peer = Peer::default();
    peer.setup();
    peer.data_in(DataPid::Data1, &[1; 8]);
    peer.data_in(DataPid::Data1, &[1; 8]);
    peer.data_in(DataPid::Data0, &[2]);
    peer.status_out();
    assert_eq!(
        FullSpeedHost::new().class_control_in(
            &mut peer,
            Address::new(0)?,
            SetupPacket::new(0xc0, 1, 0, 0, 9),
            8
        )?,
        [vec![1; 8], vec![2]].concat(),
        "a repeated DATA PID must be ACKed but not delivered twice"
    );
    assert_eq!(
        peer.sent
            .iter()
            .filter(|packet| **packet == UsbPacket::handshake(HandshakePid::Ack))
            .count(),
        3,
        "all three IN packets, including the duplicate, need ACKs"
    );
    peer.assert_consumed();
    Ok(())
}

#[test]
fn class_out_rejects_nonempty_or_nak_status() -> Result<()> {
    let address = Address::new(0)?;
    let request = SetupPacket::new(0x40, 1, 0, 0, 0);
    let mut nonempty = Peer::default();
    nonempty.setup();
    nonempty.data_in(DataPid::Data1, &[1]);
    assert_eq!(
        FullSpeedHost::new().class_control_out(&mut nonempty, address, request, &[], 8),
        Err(ControlRequestError::ResponseTooLong {
            expected: 0,
            actual: 1
        }),
        "status payload must be empty"
    );
    nonempty.assert_consumed();
    let mut nak = Peer::default();
    nak.setup();
    nak.reply(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        FullSpeedHost::new().class_control_out(&mut nak, address, request, &[], 8),
        Err(ControlRequestError::UnexpectedResponse(
            HostTransactionResponse::Nak
        )),
        "status NAK must remain a typed response failure"
    );
    nak.assert_consumed();
    Ok(())
}

#[test]
fn malformed_standard_setup_requests_stall_at_the_data_stage() -> Result<()> {
    let requests = [
        SetupPacket::new(0x81, 0, 0, 0x100, 2),
        SetupPacket::new(0x81, 0, 1, 0, 2),
        SetupPacket::new(0x81, 0, 0, 0, 1),
        SetupPacket::new(0x81, 0, 0, 1, 2),
        SetupPacket::new(0x81, 10, 0, 0x100, 1),
        SetupPacket::new(0x80, 6, 0x9900, 0, 2),
        SetupPacket::new(0x80, 6, 0x0101, 0, 2),
        SetupPacket::new(0x80, 6, 0x0300, 0x0409, 4),
        SetupPacket::new(0x80, 0xff, 0, 0, 0),
    ];
    let mut device = configured_device(configuration(1, &[9, 4, 0, 0, 0, 0xff, 0, 0, 0])?)?;
    device.configure_string_descriptors(0x0409, vec![String::new()])?;
    FullSpeedHost::new().set_configuration(&mut device, Address::new(0)?, 1)?;
    for request in requests {
        raw_setup(&mut device, request)?;
        assert_eq!(
            device.handle_packet(&UsbPacket::token(TokenPid::In, 0, 0)?)?,
            Some(UsbPacket::handshake(HandshakePid::Stall)),
            "malformed standard request {request:?} must stall"
        );
    }
    Ok(())
}

#[test]
fn endpoint_status_without_descriptors_stalls_for_missing_endpoint() -> Result<()> {
    let mut device = control_device()?;
    assert_eq!(
        FullSpeedHost::new().get_endpoint_status(
            &mut device,
            Address::new(0)?,
            Endpoint::new(1)?,
            EndpointDirection::In
        ),
        Err(StandardRequestError::UnexpectedResponse(
            HostTransactionResponse::Stall
        )),
        "descriptor-less operation must still require a configured endpoint for halt status"
    );
    Ok(())
}

#[test]
fn low_speed_shared_alternate_endpoint_clears_descriptor_only_halt() -> Result<()> {
    let mut device = control_device()?;
    device.configure_low_speed_descriptors(DEVICE_DESCRIPTOR, alternates(3, 0x81)?)?;
    let mut host = FullSpeedHost::new();
    let address = Address::new(5)?;
    host.enumerate_low_speed(&mut device, address)?;
    host.set_endpoint_halt(
        &mut device,
        address,
        Endpoint::new(1)?,
        EndpointDirection::In,
    )?;
    assert_eq!(
        host.get_endpoint_status(
            &mut device,
            address,
            Endpoint::new(1)?,
            EndpointDirection::In
        )?,
        1,
        "descriptor-only endpoints must expose their halt state"
    );
    host.set_interface(&mut device, address, 0, 1)?;
    assert_eq!(
        host.get_endpoint_status(
            &mut device,
            address,
            Endpoint::new(1)?,
            EndpointDirection::In
        )?,
        0,
        "selecting an alternate must reset even a shared descriptor-only endpoint"
    );
    Ok(())
}

#[test]
fn pending_set_interface_survives_descriptor_replacement_until_status_ack() -> Result<()> {
    let descriptor = alternates(2, 0x82)?;
    let mut device = configured_device(descriptor.clone())?;
    let address = Address::new(0)?;
    let mut host = FullSpeedHost::new();
    host.set_configuration(&mut device, address, 1)?;
    raw_setup(&mut device, SetupPacket::new(0x01, 11, 1, 0, 0))?;
    device.configure_descriptors(DEVICE_DESCRIPTOR, descriptor)?;
    status_in(&mut device)?;
    assert_eq!(
        host.get_configuration(&mut device, address)?,
        0,
        "descriptor replacement unconfigures the device"
    );
    assert_eq!(
        host.get_interface(&mut device, address, 0)?,
        1,
        "an already queued interface action is committed by its status ACK, even after replacement"
    );
    Ok(())
}

#[test]
fn pending_clear_halt_reports_endpoint_removed_before_status_ack() -> Result<()> {
    let mut device = control_device()?;
    device.configure_low_speed_descriptors(DEVICE_DESCRIPTOR, alternates(3, 0x81)?)?;
    FullSpeedHost::new().set_configuration(&mut device, Address::new(0)?, 1)?;
    raw_setup(&mut device, SetupPacket::new(0x02, 1, 0, 0x81, 0))?;
    device.configure_low_speed_descriptors(DEVICE_DESCRIPTOR, configuration(0, &[])?)?;
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::In, 0, 0)?)?,
        Some(UsbPacket::data(DataPid::Data1, vec![])),
        "pending status data remains available after descriptor replacement"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(DeviceError::EndpointNotConfigured {
            endpoint: Endpoint::new(1)?,
            direction: EndpointDirection::In
        }),
        "status commit must report that its target endpoint disappeared"
    );
    Ok(())
}

#[test]
fn configuration_read_resynchronizes_cached_endpoint_activity() -> Result<()> {
    let mut device = configured_device(alternates(2, 0x82)?)?;
    device.configure_endpoint(Endpoint::new(1)?, EndpointDirection::In, 8)?;
    let mut host = FullSpeedHost::new();
    let address = Address::new(6)?;
    host.enumerate(&mut device, address)?;
    FullSpeedHost::new().set_configuration(&mut device, address, 0)?;
    assert_eq!(
        host.get_configuration(&mut device, address)?,
        0,
        "host must observe external unconfiguration"
    );
    assert_eq!(
        host.receive_bulk_in(
            &mut device,
            address,
            Endpoint::new(1)?,
            1,
            NonZeroUsize::MIN
        ),
        Err(BulkTransferError::EndpointNotActive {
            endpoint: Endpoint::new(1)?,
            direction: EndpointDirection::In
        }),
        "cached endpoints must become inactive after GET_CONFIGURATION detects a change"
    );
    FullSpeedHost::new().set_configuration(&mut device, address, 1)?;
    assert_eq!(
        host.get_configuration(&mut device, address)?,
        1,
        "host must also observe external reconfiguration"
    );
    Ok(())
}

#[test]
fn interface_read_resynchronizes_cached_endpoint_activity() -> Result<()> {
    let descriptor = configuration(
        1,
        &[
            9, 4, 0, 0, 1, 0xff, 0, 0, 0, 7, 5, 1, 2, 8, 0, 0, 9, 4, 0, 1, 1, 0xff, 0, 0, 0, 7, 5,
            2, 2, 8, 0, 0,
        ],
    )?;
    let mut device = configured_device(descriptor)?;
    for number in [1, 2] {
        device.configure_endpoint(Endpoint::new(number)?, EndpointDirection::Out, 8)?;
    }
    let address = Address::new(8)?;
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)?;
    host.send_bulk_out(
        &mut device,
        address,
        Endpoint::new(1)?,
        &[1],
        NonZeroUsize::MIN,
    )?;
    FullSpeedHost::new().set_interface(&mut device, address, 0, 1)?;
    assert_eq!(
        host.get_interface(&mut device, address, 0)?,
        1,
        "host must observe externally selected alternate"
    );
    host.send_bulk_out(
        &mut device,
        address,
        Endpoint::new(2)?,
        &[2],
        NonZeroUsize::MIN,
    )?;
    assert_eq!(
        host.send_bulk_out(
            &mut device,
            address,
            Endpoint::new(1)?,
            &[3],
            NonZeroUsize::MIN
        ),
        Err(BulkTransferError::EndpointNotActive {
            endpoint: Endpoint::new(1)?,
            direction: EndpointDirection::Out
        }),
        "old alternate endpoint must no longer be available"
    );
    Ok(())
}

#[test]
fn peer_configuration_missing_from_cache_uses_safe_toggle_reset_fallback() -> Result<()> {
    let mut peer = Peer::default();
    peer.enumeration(&alternates(2, 0x82)?);
    let mut host = FullSpeedHost::new();
    let address = Address::new(9)?;
    host.enumerate(&mut peer, address)?;
    peer.status_request();
    host.set_configuration(&mut peer, address, 2)?;
    peer.status_request();
    host.set_interface(&mut peer, address, 0, 0)?;
    peer.reply(None);
    peer.reply(Some(UsbPacket::handshake(HandshakePid::Ack)));
    assert_eq!(
        host.send_out(&mut peer, address, Endpoint::new(3)?, vec![1])?,
        HostTransactionResponse::Acknowledged,
        "raw transfers remain available without a cached configuration"
    );
    peer.control_read(&[1]);
    assert_eq!(
        host.get_interface(&mut peer, address, 0)?,
        1,
        "GET_INTERFACE must resynchronize uncached configuration state"
    );
    peer.reply(None);
    peer.reply(Some(UsbPacket::handshake(HandshakePid::Ack)));
    host.send_out(&mut peer, address, Endpoint::new(3)?, vec![2])?;
    assert_eq!(
        peer.sent.last(),
        Some(&UsbPacket::data(DataPid::Data0, vec![2])),
        "fallback must reset non-control DATA toggles when no interface descriptor is cached"
    );
    peer.assert_consumed();
    Ok(())
}

#[test]
fn configuration_reset_only_releases_that_devices_periodic_schedule() -> Result<()> {
    let mut first = configured_device(alternates(3, 0x81)?)?;
    let mut second = configured_device(alternates(3, 0x81)?)?;
    let endpoint = Endpoint::new(1)?;
    first.configure_endpoint(endpoint, EndpointDirection::In, 8)?;
    second.configure_endpoint(endpoint, EndpointDirection::In, 8)?;
    let mut host = FullSpeedHost::new();
    let first_address = Address::new(10)?;
    let second_address = Address::new(11)?;
    host.enumerate(&mut first, first_address)?;
    host.enumerate(&mut second, second_address)?;
    let frame = host.send_start_of_frame(&mut first)?;
    assert_eq!(
        host.poll_interrupt_in(&mut first, first_address, endpoint, frame)?,
        Some(HostTransactionResponse::Nak),
        "first device is immediately due"
    );
    assert_eq!(
        host.poll_interrupt_in(&mut second, second_address, endpoint, frame)?,
        Some(HostTransactionResponse::Nak),
        "second device has its own schedule"
    );
    host.set_configuration(&mut first, first_address, 1)?;
    assert_eq!(
        host.poll_interrupt_in(&mut first, first_address, endpoint, frame)?,
        Some(HostTransactionResponse::Nak),
        "configuration reset must release this device's periodic deadline"
    );
    assert_eq!(
        host.poll_interrupt_in(&mut second, second_address, endpoint, frame)?,
        None,
        "configuration reset must retain another device's deadline"
    );
    Ok(())
}

#[test]
fn empty_string_descriptor_completes_from_its_header() -> Result<()> {
    let mut device = configured_device(configuration(0, &[])?)?;
    device.configure_string_descriptors(0x0409, vec![String::new()])?;
    assert_eq!(
        FullSpeedHost::new().read_string_descriptor(&mut device, Address::new(0)?, 1, 0x0409)?,
        vec![2, 3],
        "an empty UTF-16 string needs no second descriptor read"
    );
    Ok(())
}

#[test]
fn string_descriptor_must_not_change_type_or_length_between_reads() -> Result<()> {
    for response in [[6, 3, 65, 0], [4, 2, 65, 0]] {
        let mut peer = Peer::default();
        peer.control_read(&[4, 3]);
        peer.control_read(&response);
        assert_eq!(
            FullSpeedHost::new().read_string_descriptor(&mut peer, Address::new(0)?, 1, 0x0409),
            Err(EnumerationError::InvalidStringDescriptor),
            "full string header must match the first read"
        );
        peer.assert_consumed();
    }
    Ok(())
}

#[test]
fn bulk_in_rejects_packet_larger_than_enumerated_maximum() -> Result<()> {
    let mut peer = Peer::default();
    peer.enumeration(&alternates(2, 0x82)?);
    let address = Address::new(12)?;
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut peer, address)?;
    peer.data_in(DataPid::Data0, &[1; 9]);
    assert_eq!(
        host.receive_bulk_in(&mut peer, address, Endpoint::new(1)?, 9, NonZeroUsize::MIN),
        Err(BulkTransferError::PacketTooLarge {
            maximum: 8,
            length: 9
        }),
        "bulk packet size must respect the descriptor, not just requested transfer length"
    );
    peer.assert_consumed();
    Ok(())
}

#[test]
fn bulk_in_duplicate_budget_is_bounded_and_duplicates_are_acknowledged() -> Result<()> {
    let mut peer = Peer::default();
    peer.enumeration(&alternates(2, 0x82)?);
    let address = Address::new(12)?;
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut peer, address)?;
    let before = peer.sent.len();
    for _ in 0..4 {
        peer.data_in(DataPid::Data0, &[1; 8]);
    }
    assert_eq!(
        host.receive_bulk_in(
            &mut peer,
            address,
            Endpoint::new(1)?,
            16,
            NonZeroUsize::new(2).ok_or(PeerError::Exhausted)?
        ),
        Err(BulkTransferError::UnexpectedResponse(
            HostTransactionResponse::DuplicateData
        )),
        "duplicate packets must not create an unbounded bulk transfer"
    );
    assert_eq!(
        peer.sent[before..]
            .iter()
            .filter(|packet| **packet == UsbPacket::handshake(HandshakePid::Ack))
            .count(),
        4,
        "duplicates must be ACKed even when they exhaust the transfer budget"
    );
    peer.assert_consumed();
    Ok(())
}

#[test]
fn standard_control_transport_failures_preserve_error_and_stop_at_each_stage() -> Result<()> {
    for failed in 0..6 {
        let mut peer = Peer::default();
        peer.control_read(&[1]);
        peer.replies[failed] = Err(PeerError::Transport(failed));
        assert_eq!(
            FullSpeedHost::new().get_configuration(&mut peer, Address::new(0)?),
            Err(StandardRequestError::Bus(PeerError::Transport(failed))),
            "read exchange {failed} must retain its transport error"
        );
        assert_eq!(
            peer.sent.len(),
            failed + 1,
            "host must stop immediately after the failed read exchange"
        );
    }
    for failed in 0..4 {
        let mut peer = Peer::default();
        peer.status_request();
        peer.replies[failed] = Err(PeerError::Transport(failed));
        assert_eq!(
            FullSpeedHost::new().set_configuration(&mut peer, Address::new(0)?, 1),
            Err(StandardRequestError::Bus(PeerError::Transport(failed))),
            "status exchange {failed} must retain its transport error"
        );
        assert_eq!(
            peer.sent.len(),
            failed + 1,
            "host must stop immediately after the failed status exchange"
        );
    }
    Ok(())
}

#[test]
fn class_out_transport_failures_preserve_error_and_stop_at_each_stage() -> Result<()> {
    for failed in 0..6 {
        let mut peer = Peer::default();
        peer.setup();
        peer.status_out();
        peer.data_in(DataPid::Data1, &[]);
        peer.replies[failed] = Err(PeerError::Transport(failed));
        assert_eq!(
            FullSpeedHost::new().class_control_out(
                &mut peer,
                Address::new(0)?,
                SetupPacket::new(0x40, 1, 0, 0, 1),
                &[1],
                8
            ),
            Err(ControlRequestError::Bus(PeerError::Transport(failed))),
            "class OUT exchange {failed} must retain its transport error"
        );
        assert_eq!(
            peer.sent.len(),
            failed + 1,
            "host must stop immediately after the failed class OUT exchange"
        );
    }
    Ok(())
}

#[test]
fn standard_status_request_does_not_accept_setup_nak() -> Result<()> {
    let mut peer = Peer::default();
    peer.reply(None);
    peer.reply(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        FullSpeedHost::new().set_configuration(&mut peer, Address::new(0)?, 1),
        Err(StandardRequestError::UnexpectedResponse(
            HostTransactionResponse::Nak
        )),
        "a non-ACK SETUP must not proceed to the status stage"
    );
    peer.assert_consumed();
    Ok(())
}

#[test]
fn incomplete_interface_is_rejected_when_the_next_interface_begins() -> Result<()> {
    let descriptor = configuration(
        2,
        &[9, 4, 0, 0, 1, 0xff, 0, 0, 0, 9, 4, 1, 0, 0, 0xff, 0, 0, 0],
    )?;
    assert_eq!(
        control_device()?.configure_descriptors(DEVICE_DESCRIPTOR, descriptor),
        Err(DeviceError::InvalidConfigurationDescriptor),
        "an interface missing its declared endpoint must fail before parsing the next interface"
    );
    Ok(())
}

#[test]
fn endpoint_payload_and_host_handshake_errors_are_not_lost_by_device_dispatch() -> Result<()> {
    let mut device = control_device()?;
    let endpoint = Endpoint::new(0)?;
    assert_eq!(
        device.queue_in_payload(endpoint, vec![1; 9]),
        Err(DeviceError::Endpoint(EndpointError::PayloadTooLarge {
            length: 9,
            maximum: 8
        })),
        "device dispatch must preserve the endpoint queue size error"
    );
    device.queue_in_payload(endpoint, vec![1])?;
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::In, 0, 0)?)?,
        Some(UsbPacket::data(DataPid::Data0, vec![1])),
        "queued payload must be available before testing its handshake"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Nak)),
        Err(DeviceError::Endpoint(EndpointError::UnexpectedHandshake(
            HandshakePid::Nak
        ))),
        "only ACK may retire the pending IN packet"
    );
    Ok(())
}

#[test]
fn setup_data_obeys_the_physically_configured_endpoint_size() -> Result<()> {
    let mut device = FullSpeedDevice::new(Address::new(0)?);
    device.configure_endpoint(Endpoint::new(0)?, EndpointDirection::Out, 4)?;
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::Setup, 0, 0)?)?,
        None,
        "SETUP token must arm the configured OUT endpoint"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(
            DataPid::Data0,
            SetupPacket::new(0x80, 8, 0, 0, 1).to_bytes().to_vec()
        )),
        Err(DeviceError::Endpoint(EndpointError::PayloadTooLarge {
            length: 8,
            maximum: 4
        })),
        "an undersized endpoint must reject even well-formed SETUP bytes"
    );
    Ok(())
}

#[test]
fn control_requests_report_a_missing_status_or_response_endpoint() -> Result<()> {
    for request in [
        SetupPacket::new(0x80, 8, 0, 0, 1),
        SetupPacket::new(0, 5, 1, 0, 0),
        SetupPacket::new(0x40, 1, 0, 0, 0),
    ] {
        let mut device = FullSpeedDevice::new(Address::new(0)?);
        device.configure_endpoint(Endpoint::new(0)?, EndpointDirection::Out, 8)?;
        device.configure_class_control_out(SetupPacket::new(0x40, 1, 0, 0, 0))?;
        assert_eq!(
            device.handle_packet(&UsbPacket::token(TokenPid::Setup, 0, 0)?)?,
            None,
            "OUT-only device must accept the SETUP token"
        );
        assert_eq!(
            device.handle_packet(&UsbPacket::data(
                DataPid::Data0,
                request.to_bytes().to_vec()
            )),
            Err(DeviceError::EndpointNotConfigured {
                endpoint: Endpoint::new(0)?,
                direction: EndpointDirection::In
            }),
            "a control response needs an IN endpoint, including zero-length status"
        );
    }
    let mut data_device = FullSpeedDevice::new(Address::new(0)?);
    data_device.configure_endpoint(Endpoint::new(0)?, EndpointDirection::Out, 8)?;
    let data_request = SetupPacket::new(0x40, 2, 0, 0, 1);
    data_device.configure_class_control_out(data_request)?;
    raw_setup(&mut data_device, data_request)?;
    assert_eq!(
        data_device.handle_packet(&UsbPacket::token(TokenPid::Out, 0, 0)?)?,
        None,
        "class OUT token must wait for data"
    );
    assert_eq!(
        data_device.handle_packet(&UsbPacket::data(DataPid::Data1, vec![1])),
        Err(DeviceError::EndpointNotConfigured {
            endpoint: Endpoint::new(0)?,
            direction: EndpointDirection::In
        }),
        "completed OUT data needs an IN endpoint for status"
    );
    Ok(())
}

#[test]
fn oversized_retransmitted_class_out_packet_is_rejected() -> Result<()> {
    let mut device = control_device()?;
    let request = SetupPacket::new(0x40, 1, 0, 0, 1);
    device.configure_class_control_out(request)?;
    raw_setup(&mut device, request)?;
    assert_eq!(
        raw_out(&mut device, DataPid::Data1, &[1])?,
        Some(UsbPacket::handshake(HandshakePid::Ack)),
        "original final packet must be accepted"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::Out, 0, 0)?)?,
        None,
        "retry token must arm the OUT endpoint"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, vec![1; 9])),
        Err(DeviceError::Endpoint(EndpointError::PayloadTooLarge {
            length: 9,
            maximum: 8
        })),
        "even a duplicate final PID must obey the endpoint packet-size limit"
    );
    Ok(())
}

#[test]
fn isochronous_out_reports_missing_endpoint_and_oversized_payload() -> Result<()> {
    let descriptor = configuration(1, &[9, 4, 0, 0, 1, 0xff, 0, 0, 0, 7, 5, 1, 1, 8, 0, 1])?;
    let mut device = configured_device(descriptor)?;
    FullSpeedHost::new().set_configuration(&mut device, Address::new(0)?, 1)?;
    let token = UsbPacket::token(TokenPid::Out, 0, 1)?;
    assert_eq!(
        device.handle_packet(&token)?,
        None,
        "isochronous token itself has no reply"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![1])),
        Err(DeviceError::EndpointNotConfigured {
            endpoint: Endpoint::new(1)?,
            direction: EndpointDirection::Out
        }),
        "a descriptor cannot substitute for an actual isochronous endpoint"
    );
    device.configure_endpoint(Endpoint::new(1)?, EndpointDirection::Out, 8)?;
    assert_eq!(
        device.handle_packet(&token)?,
        None,
        "configured endpoint waits for data"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![1; 9])),
        Err(DeviceError::Endpoint(EndpointError::PayloadTooLarge {
            length: 9,
            maximum: 8
        })),
        "isochronous OUT must preserve its endpoint size error"
    );
    Ok(())
}

#[test]
fn pending_set_halt_reports_endpoint_removed_before_status_ack() -> Result<()> {
    let mut device = control_device()?;
    device.configure_low_speed_descriptors(DEVICE_DESCRIPTOR, alternates(3, 0x81)?)?;
    FullSpeedHost::new().set_configuration(&mut device, Address::new(0)?, 1)?;
    raw_setup(&mut device, SetupPacket::new(0x02, 3, 0, 0x81, 0))?;
    device.configure_low_speed_descriptors(DEVICE_DESCRIPTOR, configuration(0, &[])?)?;
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::In, 0, 0)?)?,
        Some(UsbPacket::data(DataPid::Data1, vec![])),
        "pending status data remains available after descriptor replacement"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(DeviceError::EndpointNotConfigured {
            endpoint: Endpoint::new(1)?,
            direction: EndpointDirection::In
        }),
        "setting halt must report a removed endpoint rather than silently commit"
    );
    Ok(())
}

#[test]
fn alternate_reset_does_not_clear_an_unrelated_descriptor_only_halt() -> Result<()> {
    let mut descriptor = alternates(3, 0x81)?;
    descriptor.extend_from_slice(&[9, 4, 1, 0, 1, 0xff, 0, 0, 0, 7, 5, 0x82, 3, 8, 0, 10]);
    let total_length = u16::try_from(descriptor.len())?;
    descriptor[2..4].copy_from_slice(&total_length.to_le_bytes());
    descriptor[4] = 2;
    let mut device = control_device()?;
    device.configure_low_speed_descriptors(DEVICE_DESCRIPTOR, descriptor)?;
    let address = Address::new(0)?;
    let mut host = FullSpeedHost::new();
    host.set_configuration(&mut device, address, 1)?;
    host.set_endpoint_halt(
        &mut device,
        address,
        Endpoint::new(2)?,
        EndpointDirection::In,
    )?;
    host.set_interface(&mut device, address, 0, 1)?;
    assert_eq!(
        host.get_endpoint_status(
            &mut device,
            address,
            Endpoint::new(2)?,
            EndpointDirection::In
        )?,
        1,
        "another interface's descriptor-only halt must survive an alternate reset"
    );
    Ok(())
}

#[test]
fn enumeration_transport_failures_stop_at_every_packet_exchange() -> Result<()> {
    let descriptor = alternates(2, 0x82)?;
    let mut template = Peer::default();
    template.enumeration(&descriptor);
    for failed in 0..template.replies.len() {
        let mut peer = Peer::default();
        peer.enumeration(&descriptor);
        peer.replies[failed] = Err(PeerError::Transport(failed));
        assert_eq!(
            FullSpeedHost::new().enumerate(&mut peer, Address::new(13)?),
            Err(EnumerationError::Bus(PeerError::Transport(failed))),
            "enumeration exchange {failed} must preserve the original transport failure"
        );
        assert_eq!(
            peer.sent.len(),
            failed + 1,
            "enumeration must stop at the failed exchange"
        );
    }
    Ok(())
}

#[test]
fn enumeration_rejects_non_ack_setup_and_nonempty_configuration_status() -> Result<()> {
    let descriptor = alternates(2, 0x82)?;
    let mut template = Peer::default();
    template.control_read(&DEVICE_DESCRIPTOR);
    let address_setup_data = template.replies.len() + 1;
    template.status_request();
    template.control_read(&descriptor[..9]);
    template.control_read(&descriptor);
    let configuration_setup_data = template.replies.len() + 1;
    for rejected in [address_setup_data, configuration_setup_data] {
        let mut peer = Peer::default();
        peer.enumeration(&descriptor);
        peer.replies[rejected] = Ok(Some(UsbPacket::handshake(HandshakePid::Nak)));
        assert_eq!(
            FullSpeedHost::new().enumerate(&mut peer, Address::new(13)?),
            Err(EnumerationError::UnexpectedResponse(
                HostTransactionResponse::Nak
            )),
            "address and configuration SETUP stages both require ACK"
        );
        assert_eq!(
            peer.sent.len(),
            rejected + 1,
            "rejected SETUP must stop enumeration"
        );
    }
    let mut peer = Peer::default();
    peer.enumeration(&descriptor);
    peer.replies[configuration_setup_data + 1] = Ok(Some(UsbPacket::data(DataPid::Data1, vec![1])));
    assert_eq!(
        FullSpeedHost::new().enumerate(&mut peer, Address::new(13)?),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Data(vec![1])
        )),
        "SET_CONFIGURATION status must not carry a data payload"
    );
    Ok(())
}

#[test]
fn string_reads_preserve_transport_errors_at_both_descriptor_reads() -> Result<()> {
    for failed in 0..12 {
        let mut peer = Peer::default();
        peer.control_read(&[4, 3]);
        peer.control_read(&[4, 3, 65, 0]);
        peer.replies[failed] = Err(PeerError::Transport(failed));
        assert_eq!(
            FullSpeedHost::new().read_string_descriptor(&mut peer, Address::new(0)?, 1, 0x0409),
            Err(EnumerationError::Bus(PeerError::Transport(failed))),
            "string exchange {failed} must preserve its transport failure"
        );
        assert_eq!(
            peer.sent.len(),
            failed + 1,
            "string reads must stop after a transport failure"
        );
    }
    Ok(())
}

#[test]
fn class_out_and_standard_reads_require_ack_at_setup_and_status() -> Result<()> {
    let address = Address::new(0)?;
    let mut class_peer = Peer::default();
    class_peer.reply(None);
    class_peer.reply(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        FullSpeedHost::new().class_control_out(
            &mut class_peer,
            address,
            SetupPacket::new(0x40, 1, 0, 0, 0),
            &[],
            8
        ),
        Err(ControlRequestError::UnexpectedResponse(
            HostTransactionResponse::Nak
        )),
        "class OUT must not proceed after setup NAK"
    );
    class_peer.assert_consumed();
    for rejected in [1, 5] {
        let mut peer = Peer::default();
        peer.control_read(&[1]);
        peer.replies[rejected] = Ok(Some(UsbPacket::handshake(HandshakePid::Stall)));
        assert_eq!(
            FullSpeedHost::new().get_configuration(&mut peer, address),
            Err(StandardRequestError::UnexpectedResponse(
                HostTransactionResponse::Stall
            )),
            "standard read SETUP and status OUT must both require ACK"
        );
        assert_eq!(
            peer.sent.len(),
            rejected + 1,
            "rejected control stage must stop the request"
        );
    }
    Ok(())
}

#[test]
fn standard_interface_and_clear_halt_preserve_transport_errors() -> Result<()> {
    let mut interface_peer = Peer::default();
    interface_peer
        .replies
        .push_back(Err(PeerError::Transport(0)));
    assert_eq!(
        FullSpeedHost::new().get_interface(&mut interface_peer, Address::new(0)?, 0),
        Err(StandardRequestError::Bus(PeerError::Transport(0))),
        "GET_INTERFACE must retain read errors"
    );
    interface_peer.assert_consumed();
    let mut halt_peer = Peer::default();
    halt_peer.replies.push_back(Err(PeerError::Transport(0)));
    assert_eq!(
        FullSpeedHost::new().clear_endpoint_halt(
            &mut halt_peer,
            Address::new(0)?,
            Endpoint::new(1)?,
            EndpointDirection::In
        ),
        Err(StandardRequestError::Bus(PeerError::Transport(0))),
        "CLEAR_FEATURE must retain status errors"
    );
    halt_peer.assert_consumed();
    Ok(())
}

#[test]
fn empty_bulk_out_and_bulk_in_preserve_transport_errors() -> Result<()> {
    let descriptor = configuration(
        1,
        &[
            9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 1, 2, 8, 0, 0, 7, 5, 0x81, 2, 8, 0, 0,
        ],
    )?;
    for failed in 0..2 {
        let mut out_peer = Peer::default();
        out_peer.enumeration(&descriptor);
        let mut out_host = FullSpeedHost::new();
        let address = Address::new(14)?;
        out_host.enumerate(&mut out_peer, address)?;
        out_peer.status_out();
        out_peer.replies[failed] = Err(PeerError::Transport(failed));
        assert_eq!(
            out_host.send_bulk_out(
                &mut out_peer,
                address,
                Endpoint::new(1)?,
                &[],
                NonZeroUsize::MIN
            ),
            Err(BulkTransferError::Bus(PeerError::Transport(failed))),
            "zero-length bulk OUT must preserve transport errors"
        );
        let mut in_peer = Peer::default();
        in_peer.enumeration(&descriptor);
        let mut in_host = FullSpeedHost::new();
        in_host.enumerate(&mut in_peer, address)?;
        in_peer.data_in(DataPid::Data0, &[1]);
        in_peer.replies[failed] = Err(PeerError::Transport(failed));
        assert_eq!(
            in_host.receive_bulk_in(
                &mut in_peer,
                address,
                Endpoint::new(1)?,
                1,
                NonZeroUsize::MIN
            ),
            Err(BulkTransferError::Bus(PeerError::Transport(failed))),
            "bulk IN must retain both token and ACK exchange errors"
        );
    }
    Ok(())
}
