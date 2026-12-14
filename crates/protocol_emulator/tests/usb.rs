// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks USB 2.0 packet encoding through the public packet API.

// Test failures use panic assertions; clippy.toml allows them only in test code.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::usb::{
    Address, BulkTransferError, ControlRequestError, DataPid, DeviceError, Endpoint,
    EndpointDirection, EndpointError, EndpointTransferType, EnumerationError,
    FULL_SPEED_CLOCKS_PER_BIT, FrameNumber, FullSpeedDevice, FullSpeedEndpoint, FullSpeedHost,
    FullSpeedPacketBus, FullSpeedReceiveError, FullSpeedReceiver, HandshakePid,
    HostTransactionResponse, InterruptTransferError, IsochronousTransferError,
    LOW_SPEED_CLOCKS_PER_BIT, LineState, PeriodicFrameError, SetupPacket, SetupPacketError,
    StandardRequestError, StartOfFrameError, TokenPid, UsbPacket,
};
use std::collections::VecDeque;
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::num::NonZeroUsize;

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

const fn device_descriptor() -> [u8; 18] {
    [
        18, 1, 0, 2, 0, 0, 0, 8, 0x34, 0x12, 0x78, 0x56, 0, 1, 0, 0, 0, 1,
    ]
}

fn configuration_descriptor() -> Vec<u8> {
    vec![
        9, 2, 32, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 1, 0xff, 0, 0, 0, 7, 0x24, 1, 0, 0, 0, 0, 7, 5,
        0x81, 2, 64, 0, 1,
    ]
}

fn configuration_with_descriptors(interface_count: u8, descriptors: &[u8]) -> Vec<u8> {
    let total_length = u16::try_from(9 + descriptors.len()).expect("configuration length fits");
    let mut configuration = vec![9, 2, 0, 0, interface_count, 1, 0, 0x80, 50];
    configuration[2..4].copy_from_slice(&total_length.to_le_bytes());
    configuration.extend_from_slice(descriptors);
    configuration
}

fn low_speed_configuration_descriptor(
    transfer_type: u8,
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
            0x81,
            transfer_type,
            packet_size_low,
            packet_size_high,
            interval,
        ],
    )
}

fn isochronous_configuration_descriptor() -> Vec<u8> {
    isochronous_configuration_descriptor_with_intervals(2, 3)
}

fn isochronous_configuration_descriptor_with_intervals(
    out_interval: u8,
    in_interval: u8,
) -> Vec<u8> {
    configuration_with_descriptors(
        1,
        &[
            9,
            4,
            0,
            0,
            2,
            0xff,
            0,
            0,
            0,
            7,
            5,
            0x01,
            1,
            64,
            0,
            out_interval,
            7,
            5,
            0x82,
            1,
            64,
            0,
            in_interval,
        ],
    )
}

fn interrupt_configuration_descriptor() -> Vec<u8> {
    configuration_with_descriptors(
        1,
        &[
            9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 0x81, 3, 8, 0, 3, 7, 5, 0x02, 3, 8, 0, 2,
        ],
    )
}

fn interrupt_device() -> FullSpeedDevice {
    let mut device = FullSpeedDevice::new(Address::new(0).expect("default address fits"));
    let control_endpoint = Endpoint::new(0).expect("control endpoint fits");
    device
        .configure_endpoint(control_endpoint, EndpointDirection::Out, 8)
        .expect("OUT control endpoint is valid");
    device
        .configure_endpoint(control_endpoint, EndpointDirection::In, 8)
        .expect("IN control endpoint is valid");
    device
        .configure_configuration_descriptors(
            device_descriptor(),
            vec![interrupt_configuration_descriptor()],
        )
        .expect("interrupt descriptor is valid");
    device
        .configure_endpoint(
            Endpoint::new(1).expect("IN endpoint fits"),
            EndpointDirection::In,
            8,
        )
        .expect("interrupt IN endpoint is valid");
    device
        .configure_endpoint(
            Endpoint::new(2).expect("OUT endpoint fits"),
            EndpointDirection::Out,
            8,
        )
        .expect("interrupt OUT endpoint is valid");
    device
}

fn multi_interface_interrupt_device() -> FullSpeedDevice {
    let configuration = configuration_with_descriptors(
        2,
        &[
            9, 4, 0, 0, 1, 0xff, 0, 0, 0, 7, 5, 0x81, 3, 8, 0, 3, 9, 4, 0, 1, 1, 0xff, 0, 0, 0, 7,
            5, 0x83, 3, 8, 0, 3, 9, 4, 1, 0, 1, 0xff, 0, 0, 0, 7, 5, 0x82, 3, 8, 0, 3, 9, 4, 1, 1,
            1, 0xff, 0, 0, 0, 7, 5, 0x84, 3, 8, 0, 3,
        ],
    );
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("multi-interface interrupt descriptors are valid");
    for number in 1..=4 {
        device
            .configure_endpoint(
                Endpoint::new(number).expect("interrupt endpoint fits"),
                EndpointDirection::In,
                8,
            )
            .expect("interrupt IN endpoint is valid");
    }
    device
}

fn enumerable_device() -> FullSpeedDevice {
    let mut device = FullSpeedDevice::new(Address::new(0).expect("default address fits"));
    let control_endpoint = Endpoint::new(0).expect("control endpoint fits");
    device
        .configure_endpoint(control_endpoint, EndpointDirection::Out, 8)
        .expect("OUT control endpoint is valid");
    device
        .configure_endpoint(control_endpoint, EndpointDirection::In, 8)
        .expect("IN control endpoint is valid");
    device
        .configure_descriptors(device_descriptor(), configuration_descriptor())
        .expect("descriptors match the control endpoint");
    device
}

fn low_speed_device(configuration: Vec<u8>) -> FullSpeedDevice {
    let mut device = enumerable_device();
    device
        .configure_low_speed_descriptors(device_descriptor(), configuration)
        .expect("Low-Speed descriptors satisfy their endpoint limits");
    device
}

fn bulk_duplex_device() -> FullSpeedDevice {
    let configuration = configuration_with_descriptors(
        1,
        &[
            9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 0x81, 2, 8, 0, 0, 7, 5, 0x01, 2, 8, 0, 0,
        ],
    );
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("bulk endpoint descriptors are valid");
    for direction in [EndpointDirection::In, EndpointDirection::Out] {
        device
            .configure_endpoint(Endpoint::new(1).expect("bulk endpoint fits"), direction, 8)
            .expect("bulk endpoint is valid");
    }
    device
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScriptedBusError;

impl Display for ScriptedBusError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("scripted packet bus failure")
    }
}

impl Error for ScriptedBusError {}

#[derive(Default)]
struct ScriptedBus {
    responses: VecDeque<Result<Option<UsbPacket>, ScriptedBusError>>,
    packets: Vec<UsbPacket>,
    fail_reset: bool,
    resets: usize,
}

impl ScriptedBus {
    fn respond(&mut self, response: Option<UsbPacket>) {
        self.responses.push_back(Ok(response));
    }

    fn fail(&mut self) {
        self.responses.push_back(Err(ScriptedBusError));
    }

    const fn fail_reset(&mut self) {
        self.fail_reset = true;
    }

    fn setup_acknowledged(&mut self) {
        self.respond(None);
        self.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    }

    fn in_data_acknowledged(&mut self, pid: DataPid, payload: Vec<u8>) {
        self.respond(Some(UsbPacket::data(pid, payload)));
        self.respond(None);
    }

    fn status_out_acknowledged(&mut self) {
        self.respond(None);
        self.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    }

    fn complete_enumeration(&mut self) {
        self.complete_enumeration_for(configuration_descriptor());
    }

    fn complete_enumeration_for(&mut self, configuration: Vec<u8>) {
        self.complete_enumeration_with_configurations(&[configuration]);
    }

    fn complete_enumeration_with_configurations(&mut self, configurations: &[Vec<u8>]) {
        self.complete_enumeration_with_device_descriptor(device_descriptor(), configurations);
    }

    fn complete_enumeration_with_device_descriptor(
        &mut self,
        mut descriptor: [u8; 18],
        configurations: &[Vec<u8>],
    ) {
        descriptor[17] = u8::try_from(configurations.len()).expect("configuration count fits");
        self.setup_acknowledged();
        self.in_data_acknowledged(DataPid::Data1, descriptor[..8].to_vec());
        self.in_data_acknowledged(DataPid::Data1, descriptor[..8].to_vec());
        self.in_data_acknowledged(DataPid::Data0, descriptor[8..].to_vec());
        self.status_out_acknowledged();

        self.setup_acknowledged();
        self.respond(Some(UsbPacket::data(DataPid::Data1, Vec::new())));
        self.respond(None);

        for configuration in configurations {
            self.setup_acknowledged();
            self.in_data_acknowledged(DataPid::Data1, configuration[..8].to_vec());
            self.in_data_acknowledged(DataPid::Data0, configuration[8..9].to_vec());
            self.status_out_acknowledged();

            if configuration.len() > 9 {
                self.setup_acknowledged();
                for (index, packet) in configuration.chunks(8).enumerate() {
                    let pid = if index % 2 == 0 {
                        DataPid::Data1
                    } else {
                        DataPid::Data0
                    };
                    self.in_data_acknowledged(pid, packet.to_vec());
                }
                self.status_out_acknowledged();
            }
        }

        self.setup_acknowledged();
        self.respond(Some(UsbPacket::data(DataPid::Data1, Vec::new())));
        self.respond(None);
    }
}

impl FullSpeedPacketBus for ScriptedBus {
    type Error = ScriptedBusError;

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.packets.push(packet.clone());
        match self.responses.pop_front() {
            Some(response) => response,
            None => Err(ScriptedBusError),
        }
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        self.resets += 1;
        if self.fail_reset {
            Err(ScriptedBusError)
        } else {
            Ok(())
        }
    }
}

struct DroppingResponseBus {
    device: FullSpeedDevice,
    responses_to_drop: usize,
    exchanges: usize,
}

impl FullSpeedPacketBus for DroppingResponseBus {
    type Error = DeviceError;

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.exchanges += 1;
        let response = self.device.handle_packet(packet)?;
        if response.is_some() && self.responses_to_drop > 0 {
            self.responses_to_drop -= 1;
            Ok(None)
        } else {
            Ok(response)
        }
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        self.device.bus_reset();
        Ok(())
    }
}

struct DroppingSelectedResponseBus {
    device: FullSpeedDevice,
    response_exchanges_to_drop: Vec<usize>,
    exchanges: usize,
}

impl FullSpeedPacketBus for DroppingSelectedResponseBus {
    type Error = DeviceError;

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.exchanges += 1;
        let response = self.device.handle_packet(packet)?;
        let current_exchange = self.exchanges;
        let drop_index = response.as_ref().and_then(|_| {
            self.response_exchanges_to_drop
                .iter()
                .position(|candidate_exchange| *candidate_exchange == current_exchange)
        });
        if let Some(drop_index) = drop_index {
            self.response_exchanges_to_drop.remove(drop_index);
            Ok(None)
        } else {
            Ok(response)
        }
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        self.device.bus_reset();
        Ok(())
    }
}

fn send_setup(
    device: &mut FullSpeedDevice,
    address: u8,
    setup: SetupPacket,
) -> Result<Option<UsbPacket>, DeviceError> {
    let token = UsbPacket::token(TokenPid::Setup, address, 0).expect("SETUP token fields fit");
    assert_eq!(device.handle_packet(&token), Ok(None));
    device.handle_packet(&UsbPacket::data(DataPid::Data0, setup.to_bytes().to_vec()))
}

fn assert_endpoint_status(device: &mut FullSpeedDevice, endpoint_address: u16, halted: bool) {
    assert_eq!(
        send_setup(device, 0, SetupPacket::new(0x82, 0, 0, endpoint_address, 2)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "GET_STATUS setup should be accepted"
    );
    let control_in = UsbPacket::token(TokenPid::In, 0, 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(
            DataPid::Data1,
            vec![u8::from(halted), 0]
        ))),
        "GET_STATUS should report the selected endpoint halt bit"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "host should ACK the endpoint status data"
    );
    let control_out = UsbPacket::token(TokenPid::Out, 0, 0).expect("control OUT token fields fit");
    assert_eq!(device.handle_packet(&control_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "host should complete the GET_STATUS status stage"
    );
}

fn interface_alternate_device() -> FullSpeedDevice {
    let configuration = configuration_with_descriptors(
        1,
        &[9, 4, 0, 0, 0, 0xff, 0, 0, 0, 9, 4, 0, 1, 0, 0xff, 0, 0, 0],
    );
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("interface alternate settings are valid");
    device
}

fn complete_status_in_request(device: &mut FullSpeedDevice, setup: SetupPacket) {
    assert_eq!(
        send_setup(device, 0, setup),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "standard status request should accept its SETUP stage"
    );
    let control_in = UsbPacket::token(TokenPid::In, 0, 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new()))),
        "standard status request should return a zero-length DATA1 packet"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "standard request should apply after the status packet is acknowledged"
    );
}

fn assert_interface_setting(
    device: &mut FullSpeedDevice,
    interface_number: u16,
    alternate_setting: u8,
) {
    assert_eq!(
        send_setup(
            device,
            0,
            SetupPacket::new(0x81, 10, 0, interface_number, 1)
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "GET_INTERFACE should accept the selected interface"
    );
    let control_in = UsbPacket::token(TokenPid::In, 0, 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(
            DataPid::Data1,
            vec![alternate_setting]
        ))),
        "GET_INTERFACE should return the selected alternate setting"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "host should ACK the GET_INTERFACE data packet"
    );
    let control_out = UsbPacket::token(TokenPid::Out, 0, 0).expect("control OUT token fields fit");
    assert_eq!(device.handle_packet(&control_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "host should complete the GET_INTERFACE status stage"
    );
}

fn active_interface_device() -> FullSpeedDevice {
    let mut device = interface_alternate_device();
    complete_status_in_request(&mut device, SetupPacket::new(0, 9, 1, 0, 0));
    device
}

fn duplex_endpoint_device() -> FullSpeedDevice {
    let configuration = configuration_with_descriptors(
        1,
        &[
            9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 0x01, 2, 64, 0, 0, 7, 5, 0x81, 2, 64, 0, 0,
        ],
    );
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("bidirectional endpoint descriptors are valid");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 64)
        .expect("OUT endpoint matches a descriptor");
    device
        .configure_endpoint(endpoint, EndpointDirection::In, 64)
        .expect("IN endpoint matches a descriptor");
    device
}

fn active_duplex_endpoint_device() -> FullSpeedDevice {
    let mut device = duplex_endpoint_device();
    complete_status_in_request(&mut device, SetupPacket::new(0, 9, 1, 0, 0));
    device
}

fn isochronous_endpoint_device() -> FullSpeedDevice {
    isochronous_endpoint_device_with_intervals(2, 3)
}

fn isochronous_endpoint_device_with_intervals(
    out_interval: u8,
    in_interval: u8,
) -> FullSpeedDevice {
    let configuration =
        isochronous_configuration_descriptor_with_intervals(out_interval, in_interval);
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("isochronous endpoint descriptors are valid");
    device
        .configure_endpoint(
            Endpoint::new(1).expect("endpoint fits"),
            EndpointDirection::Out,
            64,
        )
        .expect("isochronous OUT endpoint is valid");
    device
        .configure_endpoint(
            Endpoint::new(2).expect("endpoint fits"),
            EndpointDirection::In,
            64,
        )
        .expect("isochronous IN endpoint is valid");
    device
}

fn active_endpoint_alternate_device() -> FullSpeedDevice {
    let configuration = configuration_with_descriptors(
        1,
        &[
            9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 0x01, 2, 8, 0, 0, 7, 5, 0x82, 2, 8, 0, 0, 9, 4, 0,
            1, 2, 0xff, 0, 0, 0, 7, 5, 0x03, 2, 8, 0, 0, 7, 5, 0x84, 2, 8, 0, 0,
        ],
    );
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("alternate endpoint descriptors are valid");
    for (number, direction) in [
        (1, EndpointDirection::Out),
        (2, EndpointDirection::In),
        (3, EndpointDirection::Out),
        (4, EndpointDirection::In),
    ] {
        device
            .configure_endpoint(Endpoint::new(number).expect("endpoint fits"), direction, 8)
            .expect("endpoint matches a descriptor");
    }
    complete_status_in_request(&mut device, SetupPacket::new(0, 9, 1, 0, 0));
    device
}

fn multi_interface_endpoint_device() -> FullSpeedDevice {
    let configuration = configuration_with_descriptors(
        2,
        &[
            9, 4, 0, 0, 2, 0xff, 0, 0, 0, 7, 5, 0x01, 2, 8, 0, 0, 7, 5, 0x82, 2, 8, 0, 0, 9, 4, 0,
            1, 2, 0xff, 0, 0, 0, 7, 5, 0x03, 2, 8, 0, 0, 7, 5, 0x84, 2, 8, 0, 0, 9, 4, 1, 0, 2,
            0xff, 0, 0, 0, 7, 5, 0x05, 2, 8, 0, 0, 7, 5, 0x81, 2, 8, 0, 0,
        ],
    );
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("two-interface descriptor is valid");
    for (number, direction) in [
        (1, EndpointDirection::Out),
        (2, EndpointDirection::In),
        (3, EndpointDirection::Out),
        (4, EndpointDirection::In),
        (5, EndpointDirection::Out),
        (1, EndpointDirection::In),
    ] {
        device
            .configure_endpoint(Endpoint::new(number).expect("endpoint fits"), direction, 8)
            .expect("endpoint matches a descriptor");
    }
    device
}

fn advance_host_toggles(host: &mut FullSpeedHost, address: Address) {
    for number in [1, 3, 5] {
        assert_eq!(
            host.accept_out_response(
                address,
                Endpoint::new(number).expect("endpoint fits"),
                HandshakePid::Ack,
            ),
            HostTransactionResponse::Acknowledged
        );
    }
    for number in [1, 2, 4] {
        assert_eq!(
            host.accept_in_response(
                address,
                Endpoint::new(number).expect("endpoint fits"),
                UsbPacket::data(DataPid::Data0, Vec::new()),
            ),
            HostTransactionResponse::Data(Vec::new())
        );
    }
}

fn assert_host_out_toggle(host: &mut FullSpeedHost, address: Address, number: u8, toggle: DataPid) {
    let endpoint = Endpoint::new(number).expect("endpoint fits");
    let mut bus = ScriptedBus::default();
    bus.respond(None);
    bus.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    assert_eq!(
        host.send_out(&mut bus, address, endpoint, vec![0x5a]),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        bus.packets.get(1),
        Some(&UsbPacket::data(toggle, vec![0x5a])),
        "host should send the expected DATA PID for OUT endpoint {number}"
    );
}

fn assert_host_in_toggle(host: &mut FullSpeedHost, address: Address, number: u8, toggle: DataPid) {
    let endpoint = Endpoint::new(number).expect("endpoint fits");
    let mut bus = ScriptedBus::default();
    bus.in_data_acknowledged(toggle, vec![0xa5]);
    assert_eq!(
        host.receive_in(&mut bus, address, endpoint),
        Ok(HostTransactionResponse::Data(vec![0xa5])),
        "host should accept the expected DATA PID for IN endpoint {number}"
    );
}

fn complete_endpoint_feature(device: &mut FullSpeedDevice, request: u8, endpoint_address: u16) {
    assert_eq!(
        send_setup(
            device,
            0,
            SetupPacket::new(0x02, request, 0, endpoint_address, 0)
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "endpoint feature setup should be accepted"
    );
    let control_in = UsbPacket::token(TokenPid::In, 0, 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new()))),
        "endpoint feature request should return a zero-length status packet"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "feature change should commit after the status ACK"
    );
}

fn assert_control_request_stalls(device: &mut FullSpeedDevice, setup: SetupPacket) {
    assert_control_request_stalls_at_address(device, 0, setup);
}

fn assert_control_request_stalls_at_address(
    device: &mut FullSpeedDevice,
    address: u8,
    setup: SetupPacket,
) {
    assert_eq!(
        send_setup(device, address, setup),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "device should ACK the SETUP packet before rejecting an unsupported request"
    );
    let control_in =
        UsbPacket::token(TokenPid::In, address, 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "invalid endpoint control request should stall"
    );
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
fn setup_packet_round_trips_all_fields_in_little_endian_order() {
    let setup = SetupPacket::new(0x80, 6, 0x0201, 0x1234, 0x5678);
    assert_eq!(setup.to_bytes(), [0x80, 6, 1, 2, 0x34, 0x12, 0x78, 0x56]);
    assert_eq!(SetupPacket::from_bytes(&setup.to_bytes()), Ok(setup));
    assert_eq!(
        SetupPacket::from_bytes(&[0x80, 6]),
        Err(SetupPacketError::InvalidLength(2))
    );
}

#[test]
fn packet_level_host_reads_descriptors_and_completes_standard_enumeration_requests() {
    let mut device = enumerable_device();
    let mut host = FullSpeedHost::new();
    let address_zero = Address::new(0).expect("default address fits");
    let control_endpoint = Endpoint::new(0).expect("control endpoint fits");
    assert_eq!(
        host.send_setup(
            &mut device,
            address_zero,
            SetupPacket::new(0x80, 6, 0x0100, 0, 18),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );
    for bytes in device_descriptor().chunks(8) {
        assert_eq!(
            host.receive_in(&mut device, address_zero, control_endpoint),
            Ok(HostTransactionResponse::Data(bytes.to_vec()))
        );
    }
    assert_eq!(
        host.send_out(&mut device, address_zero, control_endpoint, Vec::new()),
        Ok(HostTransactionResponse::Acknowledged)
    );

    assert_eq!(
        host.send_setup(&mut device, address_zero, SetupPacket::new(0, 5, 5, 0, 0),),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, address_zero, control_endpoint),
        Ok(HostTransactionResponse::Data(Vec::new()))
    );
    let address = Address::new(5).expect("assigned address fits");
    assert_eq!(device.address(), address);

    assert_eq!(
        host.send_setup(&mut device, address, SetupPacket::new(0, 9, 1, 0, 0),),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, address, control_endpoint),
        Ok(HostTransactionResponse::Data(Vec::new()))
    );
    assert_eq!(
        host.send_setup(&mut device, address, SetupPacket::new(0x80, 8, 0, 0, 1),),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, address, control_endpoint),
        Ok(HostTransactionResponse::Data(vec![1]))
    );
    assert_eq!(
        host.send_out(&mut device, address, control_endpoint, Vec::new()),
        Ok(HostTransactionResponse::Acknowledged)
    );
}

#[test]
fn packet_level_host_tracks_out_toggles_and_device_handshakes() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(2).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    let mut host = FullSpeedHost::new();
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 64)
        .expect("endpoint configuration is valid");
    device
        .set_endpoint_halted(endpoint, EndpointDirection::Out, true)
        .expect("OUT endpoint is configured");
    assert_eq!(
        host.send_out(&mut device, address, endpoint, vec![0x12]),
        Ok(HostTransactionResponse::Stall)
    );
    device
        .set_endpoint_halted(endpoint, EndpointDirection::Out, false)
        .expect("OUT endpoint is configured");
    assert_eq!(
        host.send_out(&mut device, address, endpoint, vec![0x12]),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.send_out(&mut device, address, endpoint, vec![0x34]),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0x12], vec![0x34]][..])
    );
}

#[test]
fn host_sends_bulk_out_in_maximum_packets_and_a_zero_length_packet() {
    let mut device = bulk_duplex_device();
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("bulk device enumerates");
    let endpoint = Endpoint::new(1).expect("bulk endpoint fits");
    let payload = (0..17).collect::<Vec<u8>>();

    host.send_bulk_out(
        &mut device,
        address,
        endpoint,
        &payload,
        NonZeroUsize::new(2).expect("retry count is nonzero"),
    )
    .expect("bulk OUT transfer is acknowledged");
    host.send_bulk_out(
        &mut device,
        address,
        endpoint,
        &[],
        NonZeroUsize::new(2).expect("retry count is nonzero"),
    )
    .expect("zero-length bulk OUT transfer is acknowledged");
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(
            &[
                payload[..8].to_vec(),
                payload[8..16].to_vec(),
                payload[16..].to_vec(),
                vec![]
            ][..]
        )
    );
}

#[test]
fn host_receives_bulk_in_through_short_packets_or_the_requested_length() {
    let mut device = bulk_duplex_device();
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");
    host.enumerate(&mut device, address)
        .expect("bulk device enumerates");
    let endpoint = Endpoint::new(1).expect("bulk endpoint fits");
    for payload in [vec![0xA5; 8], vec![0x5A; 8], vec![0x11; 2]] {
        device
            .queue_in_payload(endpoint, payload)
            .expect("IN packet fits endpoint");
    }
    assert_eq!(
        host.receive_bulk_in(
            &mut device,
            address,
            endpoint,
            64,
            NonZeroUsize::new(2).expect("retry count is nonzero"),
        ),
        Ok([vec![0xA5; 8], vec![0x5A; 8], vec![0x11; 2]].concat())
    );

    for payload in [vec![0x22; 8], vec![0x33; 8]] {
        device
            .queue_in_payload(endpoint, payload)
            .expect("IN packet fits endpoint");
    }
    assert_eq!(
        host.receive_bulk_in(
            &mut device,
            address,
            endpoint,
            16,
            NonZeroUsize::new(2).expect("retry count is nonzero"),
        ),
        Ok([vec![0x22; 8], vec![0x33; 8]].concat())
    );
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::Nak),
        "a full requested length ends without polling for an extra packet"
    );
}

#[test]
fn host_bulk_transfers_check_endpoint_type_and_response_limits() {
    let address = Address::new(5).expect("assigned address fits");
    let bulk_endpoint = Endpoint::new(1).expect("bulk endpoint fits");
    let mut device = bulk_duplex_device();
    let mut host = FullSpeedHost::new();
    assert!(matches!(
        host.send_bulk_out(&mut device, address, bulk_endpoint, &[1], NonZeroUsize::MIN),
        Err(BulkTransferError::EndpointNotActive { .. })
    ));
    assert!(matches!(
        host.receive_bulk_in(&mut device, address, bulk_endpoint, 8, NonZeroUsize::MIN),
        Err(BulkTransferError::EndpointNotActive { .. })
    ));
    host.enumerate(&mut device, address)
        .expect("bulk device enumerates");
    assert_eq!(
        host.receive_bulk_in(&mut device, address, bulk_endpoint, 0, NonZeroUsize::MIN),
        Ok(Vec::new()),
        "a zero-length request does not poll the endpoint"
    );
    assert!(matches!(
        host.receive_bulk_in(&mut device, address, bulk_endpoint, 8, NonZeroUsize::MIN),
        Err(BulkTransferError::UnexpectedResponse(
            HostTransactionResponse::Nak
        ))
    ));

    device
        .queue_in_payload(bulk_endpoint, vec![0xFF; 8])
        .expect("IN packet fits endpoint");
    device
        .queue_in_payload(bulk_endpoint, vec![0xEE; 8])
        .expect("IN packet fits endpoint");
    assert_eq!(
        host.receive_bulk_in(&mut device, address, bulk_endpoint, 10, NonZeroUsize::MIN),
        Err(BulkTransferError::ResponseTooLong {
            expected: 10,
            actual: 16,
        })
    );
    device
        .set_endpoint_halted(bulk_endpoint, EndpointDirection::Out, true)
        .expect("bulk OUT endpoint is configured");
    assert_eq!(
        host.send_bulk_out(&mut device, address, bulk_endpoint, &[1], NonZeroUsize::MIN),
        Err(BulkTransferError::UnexpectedResponse(
            HostTransactionResponse::Stall
        ))
    );

    let mut interrupt_device = interrupt_device();
    let mut interrupt_host = FullSpeedHost::new();
    interrupt_host
        .enumerate(&mut interrupt_device, address)
        .expect("interrupt device enumerates");
    assert!(matches!(
        interrupt_host.receive_bulk_in(
            &mut interrupt_device,
            address,
            Endpoint::new(1).expect("interrupt endpoint fits"),
            8,
            NonZeroUsize::MIN
        ),
        Err(BulkTransferError::NotBulkEndpoint {
            direction: EndpointDirection::In,
            ..
        })
    ));
    assert!(matches!(
        interrupt_host.send_bulk_out(
            &mut interrupt_device,
            address,
            Endpoint::new(2).expect("interrupt endpoint fits"),
            &[1],
            NonZeroUsize::MIN
        ),
        Err(BulkTransferError::NotBulkEndpoint {
            direction: EndpointDirection::Out,
            ..
        })
    ));
}

#[test]
fn bulk_in_skips_duplicate_packets_and_rejects_oversized_packet_data() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("bulk endpoint fits");
    let mut device = bulk_duplex_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("bulk device enumerates");

    let mut duplicate_bus = ScriptedBus::default();
    duplicate_bus.in_data_acknowledged(DataPid::Data0, vec![0xA5; 8]);
    duplicate_bus.in_data_acknowledged(DataPid::Data0, vec![0xA5; 8]);
    duplicate_bus.in_data_acknowledged(DataPid::Data1, vec![0x5A; 8]);
    assert_eq!(
        host.receive_bulk_in(&mut duplicate_bus, address, endpoint, 16, NonZeroUsize::MIN,),
        Ok([vec![0xA5; 8], vec![0x5A; 8]].concat())
    );

    let mut duplicate_limit_device = bulk_duplex_device();
    let mut duplicate_limit_host = FullSpeedHost::new();
    duplicate_limit_host
        .enumerate(&mut duplicate_limit_device, address)
        .expect("bulk device enumerates");
    let mut repeated_duplicate_bus = ScriptedBus::default();
    repeated_duplicate_bus.in_data_acknowledged(DataPid::Data0, vec![0xA5; 8]);
    repeated_duplicate_bus.in_data_acknowledged(DataPid::Data0, vec![0xA5; 8]);
    repeated_duplicate_bus.in_data_acknowledged(DataPid::Data0, vec![0xA5; 8]);
    assert_eq!(
        duplicate_limit_host.receive_bulk_in(
            &mut repeated_duplicate_bus,
            address,
            endpoint,
            16,
            NonZeroUsize::MIN,
        ),
        Err(BulkTransferError::UnexpectedResponse(
            HostTransactionResponse::DuplicateData
        ))
    );

    let mut oversized_bus = ScriptedBus::default();
    oversized_bus.in_data_acknowledged(DataPid::Data0, vec![0xFF; 9]);
    assert_eq!(
        host.receive_bulk_in(&mut oversized_bus, address, endpoint, 16, NonZeroUsize::MIN,),
        Err(BulkTransferError::PacketTooLarge {
            length: 9,
            maximum: 8,
        })
    );
}

#[test]
fn bulk_out_propagates_unacknowledged_and_transport_failures() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("bulk endpoint fits");
    let mut device = bulk_duplex_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("bulk device enumerates");

    let mut unacknowledged_bus = ScriptedBus::default();
    unacknowledged_bus.respond(None);
    unacknowledged_bus.respond(None);
    assert_eq!(
        host.send_bulk_out(
            &mut unacknowledged_bus,
            address,
            endpoint,
            &[0xA5],
            NonZeroUsize::MIN,
        ),
        Err(BulkTransferError::UnexpectedResponse(
            HostTransactionResponse::NoResponse
        ))
    );

    let mut failed_bus = ScriptedBus::default();
    failed_bus.fail();
    assert_eq!(
        host.send_bulk_out(
            &mut failed_bus,
            address,
            endpoint,
            &[0xA5],
            NonZeroUsize::MIN,
        ),
        Err(BulkTransferError::Bus(ScriptedBusError))
    );
}

#[test]
fn packet_level_host_acknowledges_and_suppresses_duplicate_in_data() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    let mut host = FullSpeedHost::new();
    device
        .configure_endpoint(endpoint, EndpointDirection::In, 64)
        .expect("endpoint configuration is valid");
    device
        .queue_in_payload(endpoint, vec![0x11])
        .expect("payload fits endpoint");
    let token = UsbPacket::token(TokenPid::In, 7, 1).expect("token fields fit");
    assert_eq!(
        device.handle_packet(&token),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x11])))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    device
        .queue_in_payload(endpoint, vec![0x22])
        .expect("payload fits endpoint");
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::DuplicateData)
    );
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::Nak)
    );
}

#[test]
fn isochronous_out_uses_data0_without_handshake_or_duplicate_suppression() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");

    for payload in [vec![0x11], vec![0x22]] {
        assert_eq!(
            host.send_out(&mut device, address, endpoint, payload),
            Ok(HostTransactionResponse::IsochronousOut),
            "each isochronous OUT packet completes without a handshake"
        );
    }
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0x11], vec![0x22]][..]),
        "successive isochronous DATA0 packets should both be delivered"
    );
}

#[test]
fn isochronous_in_uses_data0_without_ack_and_has_no_response_without_data() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(2).expect("endpoint fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");
    device
        .queue_in_payload(endpoint, vec![0x33])
        .expect("payload fits isochronous endpoint");
    device
        .queue_in_payload(endpoint, vec![0x44])
        .expect("payload fits isochronous endpoint");

    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::IsochronousData(vec![0x33])),
        "isochronous IN data should be accepted without an ACK"
    );
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::IsochronousData(vec![0x44])),
        "each isochronous IN packet should use DATA0"
    );
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::NoResponse),
        "an isochronous IN interval without queued data should not return a handshake"
    );
}

#[test]
fn isochronous_out_rejects_data1_packets() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");
    let out_token =
        UsbPacket::token(TokenPid::Out, address.get(), endpoint.get()).expect("token fields fit");
    assert_eq!(device.handle_packet(&out_token), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, vec![0x55])),
        Err(DeviceError::Endpoint(EndpointError::UnsupportedDataPid(
            DataPid::Data1
        ))),
        "full-speed isochronous OUT must use DATA0"
    );
}

#[test]
fn isochronous_host_does_not_retry_missing_transactions() {
    let address = Address::new(5).expect("assigned address fits");
    let out_endpoint = Endpoint::new(1).expect("endpoint fits");
    let in_endpoint = Endpoint::new(2).expect("endpoint fits");
    let mut bus = ScriptedBus::default();
    bus.complete_enumeration_for(isochronous_configuration_descriptor());
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut bus, address)
        .expect("isochronous device enumerates");
    bus.packets.clear();
    bus.respond(None);
    bus.respond(None);
    assert_eq!(
        host.send_out_with_retries(
            &mut bus,
            address,
            out_endpoint,
            vec![0x66],
            NonZeroUsize::new(3).expect("retry count is nonzero"),
        ),
        Ok(HostTransactionResponse::IsochronousOut),
        "isochronous OUT should complete without retrying for an ACK"
    );
    assert_eq!(
        bus.packets.len(),
        2,
        "isochronous OUT should send exactly one token and one DATA packet"
    );

    bus.packets.clear();
    bus.respond(None);
    assert_eq!(
        host.receive_in_with_retries(
            &mut bus,
            address,
            in_endpoint,
            NonZeroUsize::new(3).expect("retry count is nonzero"),
        ),
        Ok(HostTransactionResponse::NoResponse),
        "a missed isochronous IN interval should not be retried"
    );
    assert_eq!(
        bus.packets.len(),
        1,
        "isochronous IN should send exactly one token"
    );

    bus.packets.clear();
    bus.respond(Some(UsbPacket::data(DataPid::Data1, vec![0x77])));
    assert_eq!(
        host.receive_in(&mut bus, address, in_endpoint),
        Ok(HostTransactionResponse::Unexpected(UsbPacket::data(
            DataPid::Data1,
            vec![0x77]
        ))),
        "isochronous IN should reject DATA1"
    );
    assert_eq!(
        bus.packets.len(),
        1,
        "an invalid isochronous IN packet should not be acknowledged"
    );

    bus.packets.clear();
    bus.respond(None);
    bus.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    assert_eq!(
        host.send_out(&mut bus, address, out_endpoint, vec![0x88]),
        Ok(HostTransactionResponse::Unexpected(UsbPacket::handshake(
            HandshakePid::Ack
        ))),
        "isochronous OUT should reject a handshake response"
    );
    assert_eq!(
        bus.packets.len(),
        2,
        "unexpected isochronous OUT responses should not trigger another transaction"
    );
}

#[test]
fn isochronous_endpoints_do_not_support_halt_status_or_feature_requests() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");

    assert_eq!(
        device.set_endpoint_halted(endpoint, EndpointDirection::Out, true),
        Err(DeviceError::IsochronousEndpointCannotHalt),
        "the device API should reject halting an isochronous endpoint"
    );
    assert_eq!(
        send_setup(
            &mut device,
            address.get(),
            SetupPacket::new(0x82, 0, 0, u16::from(endpoint.get()), 2),
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let control_in =
        UsbPacket::token(TokenPid::In, address.get(), 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, vec![0, 0]))),
        "GET_STATUS should always report an isochronous endpoint as unhalted"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    let control_out =
        UsbPacket::token(TokenPid::Out, address.get(), 0).expect("control OUT token fields fit");
    assert_eq!(device.handle_packet(&control_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );

    for request in [
        SetupPacket::new(0x02, 3, 0, u16::from(endpoint.get()), 0),
        SetupPacket::new(0x02, 1, 0, u16::from(endpoint.get()), 0),
    ] {
        assert_control_request_stalls_at_address(&mut device, address.get(), request);
    }
}

#[test]
fn host_emits_sequential_sof_frames_and_wraps_at_eleven_bits() {
    let mut host = FullSpeedHost::new();
    let mut bus = ScriptedBus::default();

    for frame in 0..=2048_u16 {
        let expected = frame % 2048;
        bus.respond(None);
        assert_eq!(
            host.send_start_of_frame(&mut bus),
            Ok(FrameNumber::new(expected).expect("frame number fits"))
        );
        assert_eq!(
            bus.packets.last(),
            Some(&UsbPacket::sof(expected).expect("frame number fits"))
        );
    }
}

#[test]
fn interrupt_transfers_reject_frames_other_than_the_latest_sof() {
    let address = Address::new(7).expect("assigned address fits");
    let in_endpoint = Endpoint::new(1).expect("interrupt IN endpoint fits");
    let out_endpoint = Endpoint::new(2).expect("interrupt OUT endpoint fits");
    let mut device = interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("interrupt device enumerates");
    device
        .queue_in_payload(in_endpoint, vec![0xa5])
        .expect("interrupt IN payload fits");

    let never_emitted = FrameNumber::new(0).expect("frame number fits");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, in_endpoint, never_emitted),
        Err(InterruptTransferError::Frame(
            PeriodicFrameError::NotMostRecent {
                supplied: never_emitted,
                current: None,
            }
        )),
        "periodic polling requires an SOF emitted by this host"
    );

    let stale_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    let current_frame = host
        .send_start_of_frame(&mut device)
        .expect("second SOF succeeds");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, in_endpoint, stale_frame),
        Err(InterruptTransferError::Frame(
            PeriodicFrameError::NotMostRecent {
                supplied: stale_frame,
                current: Some(current_frame),
            }
        )),
        "a stale SOF value must not trigger a periodic transfer"
    );
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, in_endpoint, current_frame),
        Ok(Some(HostTransactionResponse::Data(vec![0xa5]))),
        "rejecting a stale frame must preserve the queued IN payload"
    );
    assert_eq!(
        host.send_interrupt_out(&mut device, address, out_endpoint, stale_frame, vec![0x5a]),
        Err(InterruptTransferError::Frame(
            PeriodicFrameError::NotMostRecent {
                supplied: stale_frame,
                current: Some(current_frame),
            }
        )),
        "interrupt OUT must reject a stale SOF value"
    );
    assert_eq!(
        host.send_interrupt_out(
            &mut device,
            address,
            out_endpoint,
            current_frame,
            vec![0x5a]
        ),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "a stale-frame rejection must not consume the current transfer interval"
    );
}

#[test]
fn interrupt_in_polling_obeys_descriptor_interval() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("interrupt IN endpoint fits");
    let mut device = interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("interrupt device enumerates");
    device
        .queue_in_payload(endpoint, vec![0xa5])
        .expect("first interrupt payload fits");
    device
        .queue_in_payload(endpoint, vec![0x5a])
        .expect("second interrupt payload fits");

    let first_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, first_frame),
        Ok(Some(HostTransactionResponse::Data(vec![0xa5]))),
        "the first interrupt IN poll should be immediately due"
    );

    for expected_frame in [1, 2] {
        let frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
        assert_eq!(frame.get(), expected_frame);
        assert_eq!(
            host.poll_interrupt_in(&mut device, address, endpoint, frame),
            Ok(None),
            "interrupt IN should not be polled before bInterval elapses"
        );
    }

    let due_frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
    assert_eq!(due_frame.get(), 3);
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, due_frame),
        Ok(Some(HostTransactionResponse::Data(vec![0x5a]))),
        "the queued payload should remain until the next due interrupt poll"
    );
}

#[test]
fn interrupt_out_sends_only_on_due_frames() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(2).expect("interrupt OUT endpoint fits");
    let mut device = interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("interrupt device enumerates");

    let first_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    assert_eq!(
        host.send_interrupt_out(&mut device, address, endpoint, first_frame, vec![0xa5]),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "the first interrupt OUT transfer should be immediately due"
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0xa5]][..]),
        "the device should receive the first due payload"
    );

    let early_frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
    assert_eq!(early_frame.get(), 1);
    assert_eq!(
        host.send_interrupt_out(&mut device, address, endpoint, early_frame, vec![0x5a]),
        Ok(None),
        "interrupt OUT should not transmit before bInterval elapses"
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0xa5]][..]),
        "a non-due interrupt OUT payload must not be delivered"
    );

    let due_frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
    assert_eq!(due_frame.get(), 2);
    assert_eq!(
        host.send_interrupt_out(&mut device, address, endpoint, due_frame, vec![0x5a]),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "the interrupt OUT transfer should be sent once bInterval elapses"
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0xa5], vec![0x5a]][..]),
        "each due interrupt OUT payload should be delivered exactly once"
    );
}

#[test]
fn interrupt_in_interval_remains_correct_across_frame_wrap() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("interrupt IN endpoint fits");
    let mut device = interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("interrupt device enumerates");

    for expected_frame in 0..=2046_u16 {
        let frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
        assert_eq!(frame.get(), expected_frame);
        if expected_frame == 2046 {
            assert_eq!(
                host.poll_interrupt_in(&mut device, address, endpoint, frame),
                Ok(Some(HostTransactionResponse::Nak)),
                "an interrupt endpoint should be polled at frame 2046"
            );
        }
    }

    for expected_frame in [2047, 0, 1] {
        let frame = host
            .send_start_of_frame(&mut device)
            .expect("SOF succeeds across frame wrap");
        assert_eq!(frame.get(), expected_frame);
        if expected_frame == 1 {
            assert_eq!(
                host.poll_interrupt_in(&mut device, address, endpoint, frame),
                Ok(Some(HostTransactionResponse::Nak)),
                "the interval should elapse across the 2047-to-0 frame wrap"
            );
        }
    }
}

#[test]
fn isochronous_transfers_reject_frames_other_than_the_latest_sof() {
    let address = Address::new(5).expect("assigned address fits");
    let in_endpoint = Endpoint::new(2).expect("isochronous IN endpoint fits");
    let out_endpoint = Endpoint::new(1).expect("isochronous OUT endpoint fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");
    device
        .queue_in_payload(in_endpoint, vec![0x3c])
        .expect("isochronous IN payload fits");

    let never_emitted = FrameNumber::new(0).expect("frame number fits");
    assert_eq!(
        host.send_isochronous_out(
            &mut device,
            address,
            out_endpoint,
            never_emitted,
            vec![0x11]
        ),
        Err(IsochronousTransferError::Frame(
            PeriodicFrameError::NotMostRecent {
                supplied: never_emitted,
                current: None,
            }
        )),
        "isochronous OUT requires an SOF emitted by this host"
    );

    let stale_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    let current_frame = host
        .send_start_of_frame(&mut device)
        .expect("second SOF succeeds");
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, in_endpoint, stale_frame),
        Err(IsochronousTransferError::Frame(
            PeriodicFrameError::NotMostRecent {
                supplied: stale_frame,
                current: Some(current_frame),
            }
        )),
        "isochronous IN must reject a stale SOF value"
    );
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, in_endpoint, current_frame),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0x3c]))),
        "rejecting a stale frame must preserve the queued isochronous IN payload"
    );
    assert_eq!(
        host.send_isochronous_out(&mut device, address, out_endpoint, stale_frame, vec![0x22]),
        Err(IsochronousTransferError::Frame(
            PeriodicFrameError::NotMostRecent {
                supplied: stale_frame,
                current: Some(current_frame),
            }
        )),
        "isochronous OUT must reject a stale SOF value"
    );
    assert_eq!(
        host.send_isochronous_out(
            &mut device,
            address,
            out_endpoint,
            current_frame,
            vec![0x22]
        ),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "a stale-frame rejection must not consume the current transfer interval"
    );
}

#[test]
fn isochronous_in_polling_uses_exponential_interval_and_consumes_empty_frame() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(2).expect("isochronous IN endpoint fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");

    let first_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, first_frame),
        Ok(Some(HostTransactionResponse::NoResponse)),
        "an empty due IN interval should consume its schedule"
    );
    device
        .queue_in_payload(endpoint, vec![0x33])
        .expect("payload fits isochronous endpoint");

    for expected_frame in 1..=3 {
        let frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
        assert_eq!(frame.get(), expected_frame);
        assert_eq!(
            host.poll_isochronous_in(&mut device, address, endpoint, frame),
            Ok(None),
            "bInterval 3 means one poll every four full-speed frames"
        );
    }

    let due_frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
    assert_eq!(due_frame.get(), 4);
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, due_frame),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0x33]))),
        "queued data is delivered on the next due frame"
    );
}

#[test]
fn isochronous_out_sends_once_at_each_exponential_interval() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("isochronous OUT endpoint fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");

    let first_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    assert_eq!(
        host.send_isochronous_out(&mut device, address, endpoint, first_frame, vec![0x11]),
        Ok(Some(HostTransactionResponse::IsochronousOut))
    );
    let early_frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
    assert_eq!(early_frame.get(), 1);
    assert_eq!(
        host.send_isochronous_out(&mut device, address, endpoint, early_frame, vec![0x22]),
        Ok(None),
        "bInterval 2 means one transfer every two full-speed frames"
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0x11]][..])
    );

    let due_frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
    assert_eq!(due_frame.get(), 2);
    assert_eq!(
        host.send_isochronous_out(&mut device, address, endpoint, due_frame, vec![0x22]),
        Ok(Some(HostTransactionResponse::IsochronousOut))
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0x11], vec![0x22]][..]),
        "each due isochronous OUT payload is delivered once"
    );
}

#[test]
fn isochronous_intervals_remain_correct_across_multiple_sof_wraps() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(2).expect("isochronous IN endpoint fits");
    let mut device = isochronous_endpoint_device_with_intervals(1, 13);
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");

    let first_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, first_frame),
        Ok(Some(HostTransactionResponse::NoResponse))
    );

    for expected_frame in 1..=4095 {
        let frame = host.send_start_of_frame(&mut device).expect("SOF succeeds");
        assert_eq!(frame.get(), expected_frame % 2048);
    }
    let early_frame = FrameNumber::new(2047).expect("frame number fits");
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, early_frame),
        Ok(None),
        "bInterval 13 is not due before 4096 frames"
    );

    let due_frame = host
        .send_start_of_frame(&mut device)
        .expect("SOF succeeds after wrap");
    assert_eq!(due_frame.get(), 0);
    assert_eq!(
        host.poll_isochronous_in(&mut device, address, endpoint, due_frame),
        Ok(Some(HostTransactionResponse::NoResponse)),
        "the interval expires after two complete 11-bit frame-number wraps"
    );
}

#[test]
fn isochronous_scheduling_rejects_invalid_endpoints_and_oversized_payloads() {
    let address = Address::new(5).expect("assigned address fits");
    let inactive_endpoint = Endpoint::new(3).expect("endpoint fits");
    let isochronous_out = Endpoint::new(1).expect("isochronous OUT endpoint fits");
    let frame = FrameNumber::new(0).expect("frame number fits");
    let mut device = isochronous_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("isochronous device enumerates");

    assert_eq!(
        host.poll_isochronous_in(&mut device, address, inactive_endpoint, frame),
        Err(IsochronousTransferError::EndpointNotActive {
            endpoint: inactive_endpoint,
            direction: EndpointDirection::In,
        })
    );
    assert_eq!(
        host.send_isochronous_out(&mut device, address, inactive_endpoint, frame, Vec::new()),
        Err(IsochronousTransferError::EndpointNotActive {
            endpoint: inactive_endpoint,
            direction: EndpointDirection::Out,
        })
    );
    assert_eq!(
        host.send_isochronous_out(&mut device, address, isochronous_out, frame, vec![0; 65]),
        Err(IsochronousTransferError::PayloadTooLarge {
            length: 65,
            maximum: 64,
        })
    );

    let mut bulk_device = duplex_endpoint_device();
    let mut bulk_host = FullSpeedHost::new();
    bulk_host
        .enumerate(&mut bulk_device, address)
        .expect("bulk device enumerates");
    let bulk_endpoint = Endpoint::new(1).expect("bulk endpoint fits");
    assert_eq!(
        bulk_host.poll_isochronous_in(&mut bulk_device, address, bulk_endpoint, frame),
        Err(IsochronousTransferError::NotIsochronousEndpoint {
            endpoint: bulk_endpoint,
            direction: EndpointDirection::In,
        })
    );
    assert_eq!(
        bulk_host
            .send_isochronous_out(&mut bulk_device, address, bulk_endpoint, frame, Vec::new(),),
        Err(IsochronousTransferError::NotIsochronousEndpoint {
            endpoint: bulk_endpoint,
            direction: EndpointDirection::Out,
        })
    );
}

#[test]
fn isochronous_scheduling_propagates_bus_errors_without_consuming_intervals() {
    let address = Address::new(5).expect("assigned address fits");
    let in_endpoint = Endpoint::new(2).expect("isochronous IN endpoint fits");
    let out_endpoint = Endpoint::new(1).expect("isochronous OUT endpoint fits");
    let mut bus = ScriptedBus::default();
    bus.complete_enumeration_for(isochronous_configuration_descriptor());
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut bus, address)
        .expect("isochronous device enumerates");
    bus.responses.clear();
    bus.packets.clear();
    bus.respond(None);
    let frame = host.send_start_of_frame(&mut bus).expect("SOF succeeds");

    bus.fail();
    assert_eq!(
        host.poll_isochronous_in(&mut bus, address, in_endpoint, frame),
        Err(IsochronousTransferError::Bus(ScriptedBusError))
    );
    bus.respond(Some(UsbPacket::data(DataPid::Data0, vec![0x33])));
    assert_eq!(
        host.poll_isochronous_in(&mut bus, address, in_endpoint, frame),
        Ok(Some(HostTransactionResponse::IsochronousData(vec![0x33]))),
        "a failed IN exchange leaves the current frame due"
    );

    bus.fail();
    assert_eq!(
        host.send_isochronous_out(&mut bus, address, out_endpoint, frame, vec![0x44]),
        Err(IsochronousTransferError::Bus(ScriptedBusError))
    );
    bus.respond(None);
    bus.respond(None);
    assert_eq!(
        host.send_isochronous_out(&mut bus, address, out_endpoint, frame, vec![0x44]),
        Ok(Some(HostTransactionResponse::IsochronousOut)),
        "a failed OUT exchange leaves the current frame due"
    );
}

#[test]
fn changing_interface_does_not_reset_other_interrupt_intervals() {
    let address = Address::new(7).expect("assigned address fits");
    let unchanged_endpoint = Endpoint::new(1).expect("interface 0 endpoint fits");
    let new_endpoint = Endpoint::new(4).expect("alternate setting endpoint fits");
    let mut device = multi_interface_interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("multi-interface device enumerates");

    let first_frame = host
        .send_start_of_frame(&mut device)
        .expect("first SOF succeeds");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, unchanged_endpoint, first_frame),
        Ok(Some(HostTransactionResponse::Nak)),
        "the first active interface endpoint should be polled immediately"
    );

    let next_frame = host
        .send_start_of_frame(&mut device)
        .expect("next SOF succeeds");
    host.set_interface(&mut device, address, 1, 1)
        .expect("alternate setting selection succeeds");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, unchanged_endpoint, next_frame),
        Ok(None),
        "changing another interface must not make this endpoint poll early"
    );
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, new_endpoint, next_frame),
        Ok(Some(HostTransactionResponse::Nak)),
        "an endpoint activated by the alternate setting should be immediately due"
    );
}

#[test]
fn interrupt_poll_rejects_inactive_endpoint() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(3).expect("endpoint fits");
    let mut device = interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("interrupt device enumerates");
    let frame = FrameNumber::new(0).expect("frame number fits");

    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, frame),
        Err(InterruptTransferError::EndpointNotActive {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "polling an endpoint outside the active interface should fail"
    );
}

#[test]
fn interrupt_poll_rejects_non_interrupt_endpoint() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("bulk IN endpoint fits");
    let mut device = enumerable_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("bulk endpoint device enumerates");
    let frame = FrameNumber::new(0).expect("frame number fits");

    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, frame),
        Err(InterruptTransferError::NotInterruptEndpoint {
            endpoint,
            direction: EndpointDirection::In,
        }),
        "bulk endpoints must not use interrupt scheduling"
    );
}

#[test]
fn interrupt_out_rejects_inactive_endpoint() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(3).expect("endpoint fits");
    let mut device = interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("interrupt device enumerates");
    let frame = FrameNumber::new(0).expect("frame number fits");

    assert_eq!(
        host.send_interrupt_out(&mut device, address, endpoint, frame, Vec::new()),
        Err(InterruptTransferError::EndpointNotActive {
            endpoint,
            direction: EndpointDirection::Out,
        }),
        "sending to an endpoint outside the active interface should fail"
    );
}

#[test]
fn interrupt_out_rejects_non_interrupt_endpoint() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("bulk OUT endpoint fits");
    let mut device = duplex_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("bulk endpoint device enumerates");
    let frame = FrameNumber::new(0).expect("frame number fits");

    assert_eq!(
        host.send_interrupt_out(&mut device, address, endpoint, frame, Vec::new()),
        Err(InterruptTransferError::NotInterruptEndpoint {
            endpoint,
            direction: EndpointDirection::Out,
        }),
        "bulk endpoints must not use interrupt scheduling"
    );
}

#[test]
fn interrupt_out_rejects_payload_larger_than_endpoint_limit() {
    let address = Address::new(7).expect("assigned address fits");
    let endpoint = Endpoint::new(2).expect("interrupt OUT endpoint fits");
    let mut device = interrupt_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("interrupt device enumerates");
    let frame = FrameNumber::new(0).expect("frame number fits");

    assert_eq!(
        host.send_interrupt_out(&mut device, address, endpoint, frame, vec![0; 9]),
        Err(InterruptTransferError::PayloadTooLarge {
            length: 9,
            maximum: 8,
        }),
        "an interrupt OUT payload must not exceed its advertised packet size"
    );
}

#[test]
fn interrupt_transfers_propagate_bus_errors_without_consuming_schedule() {
    let address = Address::new(7).expect("assigned address fits");
    let in_endpoint = Endpoint::new(1).expect("interrupt IN endpoint fits");
    let out_endpoint = Endpoint::new(2).expect("interrupt OUT endpoint fits");
    let mut bus = ScriptedBus::default();
    bus.complete_enumeration_for(interrupt_configuration_descriptor());
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut bus, address)
        .expect("interrupt device enumerates");
    bus.respond(None);
    let frame = host.send_start_of_frame(&mut bus).expect("SOF succeeds");

    bus.fail();
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, in_endpoint, frame),
        Err(InterruptTransferError::Bus(ScriptedBusError)),
        "interrupt IN must report packet transport failures"
    );
    bus.respond(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        host.poll_interrupt_in(&mut bus, address, in_endpoint, frame),
        Ok(Some(HostTransactionResponse::Nak)),
        "a failed interrupt IN attempt must leave the frame due"
    );

    bus.fail();
    assert_eq!(
        host.send_interrupt_out(&mut bus, address, out_endpoint, frame, vec![0xa5]),
        Err(InterruptTransferError::Bus(ScriptedBusError)),
        "interrupt OUT must report packet transport failures"
    );
    bus.respond(None);
    bus.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    assert_eq!(
        host.send_interrupt_out(&mut bus, address, out_endpoint, frame, vec![0xa5]),
        Ok(Some(HostTransactionResponse::Acknowledged)),
        "a failed interrupt OUT attempt must leave the frame due"
    );
}

#[test]
fn host_keeps_sof_frame_when_exchange_fails_or_bus_resets() {
    let mut host = FullSpeedHost::new();
    let mut bus = ScriptedBus::default();
    let response = UsbPacket::handshake(HandshakePid::Ack);

    bus.respond(Some(response.clone()));
    assert_eq!(
        host.send_start_of_frame(&mut bus),
        Err(StartOfFrameError::UnexpectedResponse(response))
    );
    bus.fail();
    assert_eq!(
        host.send_start_of_frame(&mut bus),
        Err(StartOfFrameError::Bus(ScriptedBusError))
    );
    bus.respond(None);
    assert_eq!(
        host.send_start_of_frame(&mut bus),
        Ok(FrameNumber::new(0).expect("frame number fits"))
    );
    bus.respond(None);
    assert_eq!(
        host.send_start_of_frame(&mut bus),
        Ok(FrameNumber::new(1).expect("frame number fits"))
    );
    host.bus_reset(&mut bus).expect("bus reset succeeds");
    bus.respond(None);
    assert_eq!(
        host.send_start_of_frame(&mut bus),
        Ok(FrameNumber::new(0).expect("frame number fits"))
    );
}

#[test]
fn packet_level_host_classifies_out_of_speed_responses() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.accept_out_response(address, endpoint, HandshakePid::Nak),
        HostTransactionResponse::Nak
    );
    assert_eq!(
        host.accept_out_response(address, endpoint, HandshakePid::Stall),
        HostTransactionResponse::Stall
    );
    assert_eq!(
        host.accept_out_response(address, endpoint, HandshakePid::Nyet),
        HostTransactionResponse::Unexpected(UsbPacket::handshake(HandshakePid::Nyet))
    );
    assert_eq!(
        host.accept_in_response(
            address,
            endpoint,
            UsbPacket::data(DataPid::Data2, vec![0x55])
        ),
        HostTransactionResponse::Unexpected(UsbPacket::data(DataPid::Data2, vec![0x55]))
    );
    assert_eq!(
        host.accept_in_response(address, endpoint, UsbPacket::handshake(HandshakePid::Ack)),
        HostTransactionResponse::Unexpected(UsbPacket::handshake(HandshakePid::Ack))
    );
    assert_eq!(
        host.accept_in_response(address, endpoint, UsbPacket::handshake(HandshakePid::Nak)),
        HostTransactionResponse::Nak
    );
    assert_eq!(
        host.accept_in_response(address, endpoint, UsbPacket::handshake(HandshakePid::Stall)),
        HostTransactionResponse::Stall
    );
    assert_eq!(
        host.accept_in_response(address, endpoint, UsbPacket::sof(0).expect("frame fits")),
        HostTransactionResponse::Unexpected(UsbPacket::sof(0).expect("frame fits"))
    );
}

#[test]
fn host_retries_out_after_missing_ack_without_delivering_duplicate_data() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 64)
        .expect("OUT endpoint is valid");
    let mut bus = DroppingResponseBus {
        device,
        responses_to_drop: 2,
        exchanges: 0,
    };
    let mut host = FullSpeedHost::new();
    let attempts = NonZeroUsize::new(2).expect("retry attempts must be nonzero");

    assert_eq!(
        host.send_out_with_retries(&mut bus, address, endpoint, vec![0x31], attempts),
        Ok(HostTransactionResponse::NoResponse),
        "bounded retries should report no response when every ACK is lost"
    );
    assert_eq!(
        bus.exchanges, 4,
        "two OUT attempts should send four packets"
    );
    assert_eq!(
        bus.device.received_out_payloads(endpoint),
        Some(&[vec![0x31]][..]),
        "repeated DATA0 must not deliver the OUT payload more than once"
    );

    assert_eq!(
        host.send_out_with_retries(&mut bus, address, endpoint, vec![0x31], attempts),
        Ok(HostTransactionResponse::Acknowledged),
        "the same OUT payload should complete after the next ACK is received"
    );
    assert_eq!(
        host.send_out(&mut bus, address, endpoint, vec![0x32]),
        Ok(HostTransactionResponse::Acknowledged),
        "the host should advance to DATA1 only after observing ACK"
    );
    assert_eq!(
        bus.device.received_out_payloads(endpoint),
        Some(&[vec![0x31], vec![0x32]][..]),
        "OUT retries should preserve packet order without duplicate delivery"
    );
}

#[test]
fn host_retries_in_after_missing_data_but_returns_nak_without_polling() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    device
        .configure_endpoint(endpoint, EndpointDirection::In, 64)
        .expect("IN endpoint is valid");
    device
        .queue_in_payload(endpoint, vec![0x41])
        .expect("IN payload fits endpoint");
    let mut bus = DroppingResponseBus {
        device,
        responses_to_drop: 2,
        exchanges: 0,
    };
    let mut host = FullSpeedHost::new();
    let attempts = NonZeroUsize::new(2).expect("retry attempts must be nonzero");

    assert_eq!(
        host.receive_in_with_retries(&mut bus, address, endpoint, attempts),
        Ok(HostTransactionResponse::NoResponse),
        "bounded retries should report no response when DATA is repeatedly lost"
    );
    assert_eq!(
        bus.exchanges, 2,
        "each unanswered IN attempt should send one token"
    );
    assert_eq!(
        host.receive_in_with_retries(&mut bus, address, endpoint, attempts),
        Ok(HostTransactionResponse::Data(vec![0x41])),
        "the device should retransmit its pending DATA packet until ACK"
    );
    bus.device
        .queue_in_payload(endpoint, vec![0x42])
        .expect("second IN payload fits endpoint");
    assert_eq!(
        host.receive_in_with_retries(&mut bus, address, endpoint, attempts),
        Ok(HostTransactionResponse::Data(vec![0x42])),
        "a delivered IN packet should advance the host toggle once"
    );

    let exchanges_before_nak = bus.exchanges;
    assert_eq!(
        host.receive_in_with_retries(&mut bus, address, endpoint, attempts),
        Ok(HostTransactionResponse::Nak),
        "NAK should be returned for the caller's polling schedule"
    );
    assert_eq!(
        bus.exchanges,
        exchanges_before_nak + 1,
        "NAK should not trigger an immediate retry"
    );
}

#[test]
fn host_retry_methods_propagate_transport_errors_without_retrying() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut bus = ScriptedBus::default();
    bus.respond(None);
    bus.fail();
    bus.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    let mut host = FullSpeedHost::new();
    let attempts = NonZeroUsize::new(3).expect("retry attempts must be nonzero");

    assert_eq!(
        host.send_out_with_retries(&mut bus, address, endpoint, vec![0x55], attempts),
        Err(ScriptedBusError),
        "transport errors should be returned rather than retried"
    );
    assert_eq!(
        bus.responses.len(),
        1,
        "retry should stop after a transport error"
    );
}

#[test]
fn host_retries_enumeration_after_a_lost_setup_acknowledgement() {
    let mut bus = DroppingResponseBus {
        device: enumerable_device(),
        responses_to_drop: 1,
        exchanges: 0,
    };
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");
    let attempts = NonZeroUsize::new(2).expect("retry attempts must be nonzero");

    let enumerated = host
        .enumerate_with_retries(&mut bus, address, attempts)
        .expect("enumeration should recover from a lost SETUP acknowledgement");

    assert_eq!(enumerated.address(), address);
    assert_eq!(bus.device.address(), address);
}

#[test]
fn control_setup_retries_are_bounded_by_the_attempt_count() {
    let mut bus = ScriptedBus::default();
    for _ in 0..4 {
        bus.respond(None);
    }
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");
    let attempts = NonZeroUsize::new(2).expect("retry attempts must be nonzero");

    assert_eq!(
        host.send_setup_with_retries(
            &mut bus,
            address,
            SetupPacket::new(0x80, 6, 0x0100, 0, 18),
            attempts,
        ),
        Ok(HostTransactionResponse::NoResponse),
        "the setup transaction should stop after the configured attempts"
    );
    assert_eq!(bus.packets.len(), 4, "each attempt sends SETUP and DATA0");
}

#[test]
fn host_enumerates_and_parses_interface_alternate_settings_and_endpoints() {
    let configuration = configuration_with_descriptors(
        1,
        &[
            9, 4, 0, 0, 1, 0xff, 0, 0, 0, 7, 5, 0x81, 2, 64, 0, 0, 9, 4, 0, 1, 1, 0xff, 0, 0, 0, 7,
            5, 0x81, 3, 8, 0, 10, 9, 4, 0, 2, 1, 0xff, 0, 0, 0, 7, 5, 0x82, 1, 0xff, 0x03, 16,
        ],
    );
    let mut device = enumerable_device();
    device
        .configure_descriptors(device_descriptor(), configuration)
        .expect("alternate settings can reuse an endpoint address");
    let mut host = FullSpeedHost::new();
    let enumerated = host
        .enumerate(&mut device, Address::new(5).expect("assigned address fits"))
        .expect("the host should parse every alternate setting");
    let interfaces = enumerated
        .interfaces(0)
        .expect("configuration interface descriptors should be available");

    assert_eq!(interfaces.len(), 3);
    assert_eq!(interfaces[0].number(), 0);
    assert_eq!(interfaces[0].alternate_setting(), 0);
    assert_eq!(
        interfaces[0].endpoints()[0].transfer_type(),
        EndpointTransferType::Bulk
    );
    assert_eq!(interfaces[1].number(), 0);
    assert_eq!(interfaces[1].alternate_setting(), 1);
    assert_eq!(
        interfaces[1].endpoints()[0].transfer_type(),
        EndpointTransferType::Interrupt
    );
    assert_eq!(interfaces[1].endpoints()[0].maximum_packet_size(), 8);
    assert_eq!(interfaces[2].alternate_setting(), 2);
    assert_eq!(
        interfaces[2].endpoints()[0].transfer_type(),
        EndpointTransferType::Isochronous
    );
    assert_eq!(interfaces[2].endpoints()[0].maximum_packet_size(), 1023);
}

#[test]
fn packet_level_host_enumerates_single_configuration_device() {
    let mut device = enumerable_device();
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");
    let enumerated = host
        .enumerate(&mut device, address)
        .expect("standard enumeration completes");
    assert_eq!(enumerated.address(), address);
    assert_eq!(enumerated.device_descriptor(), device_descriptor());
    assert_eq!(
        enumerated.configuration_descriptor(),
        configuration_descriptor()
    );
    let interfaces = enumerated
        .interfaces(0)
        .expect("the first configuration has parsed interfaces");
    assert_eq!(interfaces.len(), 1);
    let interface = interfaces.first().expect("configuration has one interface");
    assert_eq!(interface.number(), 0);
    assert_eq!(interface.alternate_setting(), 0);
    assert_eq!(interface.class_code(), 0xff);
    assert_eq!(interface.subclass_code(), 0);
    assert_eq!(interface.protocol_code(), 0);
    assert_eq!(interface.string_index(), 0);
    let endpoints = interface.endpoints();
    assert_eq!(endpoints.len(), 1);
    let endpoint = endpoints.first().expect("interface declares one endpoint");
    assert_eq!(
        endpoint.endpoint(),
        Endpoint::new(1).expect("endpoint fits")
    );
    assert_eq!(endpoint.direction(), EndpointDirection::In);
    assert_eq!(endpoint.transfer_type(), EndpointTransferType::Bulk);
    assert_eq!(endpoint.maximum_packet_size(), 64);
    assert_eq!(endpoint.interval(), 1);
    assert_eq!(device.address(), address);
}

#[test]
fn low_speed_enumeration_accepts_interrupt_endpoint_limits() {
    let address = Address::new(5).expect("assigned address fits");
    for (maximum_packet_size, interval) in [(1, 10), (8, u8::MAX)] {
        let configuration = low_speed_configuration_descriptor(3, maximum_packet_size, interval);
        let mut device = low_speed_device(configuration.clone());
        let mut host = FullSpeedHost::new();

        let enumerated = host
            .enumerate_low_speed(&mut device, address)
            .expect("legal Low-Speed interrupt descriptors enumerate");

        let endpoint = enumerated
            .interfaces(0)
            .and_then(|interfaces| interfaces.first())
            .and_then(|interface| interface.endpoints().first())
            .expect("the Low-Speed interface declares an endpoint");
        assert_eq!(endpoint.transfer_type(), EndpointTransferType::Interrupt);
        assert_eq!(endpoint.maximum_packet_size(), maximum_packet_size);
        assert_eq!(endpoint.interval(), interval);
        assert_eq!(device.address(), address);
    }
}

#[test]
fn low_speed_interrupt_in_respects_the_minimum_frame_interval() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("interrupt endpoint fits");
    let configuration = low_speed_configuration_descriptor(3, 8, 10);
    let mut device = low_speed_device(configuration);
    let mut host = FullSpeedHost::new();
    host.enumerate_low_speed(&mut device, address)
        .expect("Low-Speed interrupt device enumerates");
    device
        .configure_endpoint(endpoint, EndpointDirection::In, 8)
        .expect("endpoint matches its Low-Speed descriptor");

    device
        .queue_in_payload(endpoint, vec![0x5a])
        .expect("payload fits the Low-Speed endpoint");
    let first_frame = host
        .send_start_of_frame(&mut device)
        .expect("first frame is emitted");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, first_frame),
        Ok(Some(HostTransactionResponse::Data(vec![0x5a]))),
        "the first Low-Speed interrupt poll is immediately due"
    );

    for _ in 1..10 {
        let frame = host
            .send_start_of_frame(&mut device)
            .expect("frame advances");
        assert_eq!(
            host.poll_interrupt_in(&mut device, address, endpoint, frame),
            Ok(None),
            "a 10-frame Low-Speed interval must suppress early polls"
        );
    }
    device
        .queue_in_payload(endpoint, vec![0xa5])
        .expect("second payload fits the Low-Speed endpoint");
    let due_frame = host
        .send_start_of_frame(&mut device)
        .expect("the due frame is emitted");
    assert_eq!(
        host.poll_interrupt_in(&mut device, address, endpoint, due_frame),
        Ok(Some(HostTransactionResponse::Data(vec![0xa5]))),
        "the next interrupt poll is due after 10 frames"
    );
}

#[test]
fn low_speed_device_and_host_reject_illegal_endpoint_descriptors() {
    let invalid_descriptors = [
        (2, 8, 10),
        (1, 8, 10),
        (3, 0, 10),
        (3, 9, 10),
        (3, 8, 9),
        (3, 8, 0),
    ];

    for (transfer_type, maximum_packet_size, interval) in invalid_descriptors {
        let configuration =
            low_speed_configuration_descriptor(transfer_type, maximum_packet_size, interval);
        let mut device = enumerable_device();
        assert_eq!(
            device.configure_low_speed_descriptors(device_descriptor(), configuration.clone()),
            Err(DeviceError::InvalidConfigurationDescriptor),
            "Low-Speed device configuration must reject illegal endpoint constraints"
        );

        let mut bus = ScriptedBus::default();
        bus.complete_enumeration_for(configuration);
        let mut host = FullSpeedHost::new();
        assert_eq!(
            host.enumerate_low_speed(&mut bus, Address::new(5).expect("assigned address fits")),
            Err(EnumerationError::InvalidConfigurationDescriptor(0)),
            "Low-Speed host enumeration must reject illegal endpoint constraints"
        );
    }
}

#[test]
fn low_speed_requires_eight_byte_control_endpoint_zero() {
    let mut invalid_device_descriptor = device_descriptor();
    invalid_device_descriptor[7] = 16;
    let configuration = low_speed_configuration_descriptor(3, 8, 10);
    let mut device = enumerable_device();

    assert_eq!(
        device.configure_low_speed_descriptors(invalid_device_descriptor, configuration.clone(),),
        Err(DeviceError::InvalidDeviceDescriptor),
        "Low-Speed devices must use an eight-byte endpoint zero"
    );

    let mut bus = ScriptedBus::default();
    bus.complete_enumeration_with_device_descriptor(invalid_device_descriptor, &[configuration]);
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.enumerate_low_speed(&mut bus, Address::new(5).expect("assigned address fits")),
        Err(EnumerationError::InvalidDeviceDescriptor),
        "Low-Speed enumeration must reject a non-eight-byte endpoint zero"
    );
}

#[test]
fn host_rejects_device_descriptor_with_zero_configurations() {
    let mut descriptor = device_descriptor();
    descriptor[17] = 0;
    let mut bus = ScriptedBus::default();
    bus.setup_acknowledged();
    bus.in_data_acknowledged(DataPid::Data1, descriptor[..8].to_vec());
    bus.in_data_acknowledged(DataPid::Data1, descriptor[..8].to_vec());
    bus.in_data_acknowledged(DataPid::Data0, descriptor[8..].to_vec());
    bus.status_out_acknowledged();
    let mut host = FullSpeedHost::new();

    assert_eq!(
        host.enumerate(&mut bus, Address::new(5).expect("assigned address fits")),
        Err(EnumerationError::InvalidDeviceDescriptor),
        "enumeration must reject a device with no configurations"
    );
}

#[test]
fn host_rejects_malformed_configuration_descriptor_header() {
    let malformed_configuration = vec![8, 2, 9, 0, 0, 1, 0, 0x80, 50];
    let mut bus = ScriptedBus::default();
    bus.complete_enumeration_for(malformed_configuration);
    let mut host = FullSpeedHost::new();

    assert_eq!(
        host.enumerate(&mut bus, Address::new(5).expect("assigned address fits")),
        Err(EnumerationError::InvalidConfigurationDescriptor(0)),
        "enumeration must reject an invalid configuration descriptor header"
    );
}

#[test]
fn host_rejects_duplicate_configuration_values() {
    let first = vec![9, 2, 9, 0, 0, 1, 0, 0x80, 50];
    let second = vec![9, 2, 9, 0, 0, 1, 0, 0x80, 25];
    let mut bus = ScriptedBus::default();
    bus.complete_enumeration_with_configurations(&[first, second]);
    let mut host = FullSpeedHost::new();

    assert_eq!(
        host.enumerate(&mut bus, Address::new(5).expect("assigned address fits")),
        Err(EnumerationError::InvalidConfigurationDescriptor(1)),
        "enumeration must reject repeated configuration values"
    );
}

#[test]
fn host_enumerates_all_configurations_and_selects_by_configuration_value() {
    let mut device_descriptor = device_descriptor();
    device_descriptor[17] = 2;
    let first_configuration = vec![9, 2, 9, 0, 0, 2, 0, 0x80, 25];
    let second_configuration = vec![9, 2, 9, 0, 0, 5, 0, 0x80, 50];
    let mut device = FullSpeedDevice::new(Address::new(0).expect("default address fits"));
    let control_endpoint = Endpoint::new(0).expect("control endpoint fits");
    device
        .configure_endpoint(control_endpoint, EndpointDirection::Out, 8)
        .expect("OUT control endpoint is valid");
    device
        .configure_endpoint(control_endpoint, EndpointDirection::In, 8)
        .expect("IN control endpoint is valid");
    device
        .configure_configuration_descriptors(
            device_descriptor,
            vec![first_configuration.clone(), second_configuration.clone()],
        )
        .expect("both configuration descriptors and their count match");
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");

    let enumerated = host
        .enumerate(&mut device, address)
        .expect("enumeration reads both configurations and selects the first");
    assert_eq!(
        enumerated.configuration_descriptors(),
        &[first_configuration, second_configuration]
    );
    assert_eq!(
        enumerated.configuration_descriptor(),
        enumerated.configuration_descriptors()[0]
    );

    assert_eq!(
        host.send_setup(&mut device, address, SetupPacket::new(0x80, 8, 0, 0, 1),),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, address, control_endpoint),
        Ok(HostTransactionResponse::Data(vec![2])),
        "enumeration should select the first descriptor's configuration value"
    );
    assert_eq!(
        host.send_out(&mut device, address, control_endpoint, Vec::new()),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.send_setup(&mut device, address, SetupPacket::new(0, 9, 5, 0, 0)),
        Ok(HostTransactionResponse::Acknowledged),
        "the device should accept the second configuration's value"
    );
    assert_eq!(
        host.receive_in(&mut device, address, control_endpoint),
        Ok(HostTransactionResponse::Data(Vec::new()))
    );
    assert_eq!(
        host.send_setup(&mut device, address, SetupPacket::new(0x80, 8, 0, 0, 1),),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, address, control_endpoint),
        Ok(HostTransactionResponse::Data(vec![5])),
        "GET_CONFIGURATION should report the selected configuration value"
    );
    assert_eq!(
        host.send_setup(
            &mut device,
            address,
            SetupPacket::new(0x80, 6, 0x0202, 0, 9),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, address, control_endpoint),
        Ok(HostTransactionResponse::Stall),
        "an unavailable configuration index should stall"
    );
}

#[test]
fn packet_bus_host_enumerates_descriptors_and_suppresses_duplicate_in_data() {
    let mut bus = ScriptedBus::default();
    bus.complete_enumeration();
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");

    let enumerated = host
        .enumerate(&mut bus, address)
        .expect("scripted standard enumeration completes");

    assert_eq!(enumerated.address(), address);
    assert_eq!(enumerated.device_descriptor(), device_descriptor());
    assert_eq!(
        enumerated.configuration_descriptor(),
        configuration_descriptor()
    );
    assert!(bus.responses.is_empty());
}

#[test]
fn device_and_host_reject_malformed_interface_and_endpoint_topology() {
    let malformed_configurations = [
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0]),
        configuration_with_descriptors(1, &[7, 5, 0x81, 2, 64, 0, 0]),
        configuration_with_descriptors(1, &[9, 4, 0, 1, 0, 0, 0, 0, 0]),
        configuration_with_descriptors(1, &[9, 4, 1, 0, 0, 0, 0, 0, 0]),
        configuration_with_descriptors(
            1,
            &[
                9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x81, 2, 64, 0, 0, 9, 4, 0, 0, 0, 0, 0, 0, 0,
            ],
        ),
        configuration_with_descriptors(
            2,
            &[
                9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x81, 2, 64, 0, 0, 9, 4, 1, 0, 1, 0, 0, 0, 0, 7,
                5, 0x81, 2, 64, 0, 0,
            ],
        ),
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x00, 2, 64, 0, 0]),
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x81, 0, 64, 0, 0]),
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x81, 2, 65, 0, 0]),
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x81, 0x82, 64, 0, 0]),
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x81, 1, 1, 0, 0]),
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0, 7, 5, 0x81, 0x31, 1, 0, 1]),
        configuration_with_descriptors(1, &[9, 4, 0, 0, 1, 0, 0, 0, 0, 8, 5, 0x81, 2, 64, 0, 0, 0]),
        configuration_with_descriptors(1, &[10, 4, 0, 0, 0, 0, 0, 0, 0, 0]),
    ];

    for configuration in malformed_configurations {
        let mut device = enumerable_device();
        assert_eq!(
            device.configure_descriptors(device_descriptor(), configuration.clone()),
            Err(DeviceError::InvalidConfigurationDescriptor),
            "device configuration must reject malformed interface or endpoint topology"
        );

        let mut bus = ScriptedBus::default();
        bus.complete_enumeration_for(configuration);
        let mut host = FullSpeedHost::new();
        assert_eq!(
            host.enumerate(&mut bus, Address::new(5).expect("assigned address fits")),
            Err(EnumerationError::InvalidConfigurationDescriptor(0)),
            "host enumeration must reject malformed interface or endpoint topology"
        );
    }
}

#[test]
fn packet_bus_host_accepts_a_configuration_descriptor_without_interfaces() {
    let configuration = vec![9, 2, 9, 0, 0, 1, 0, 0x80, 50];
    let mut device = enumerable_device();
    assert_eq!(
        device.configure_descriptors(device_descriptor(), configuration.clone()),
        Ok(()),
        "device configuration should accept a descriptor with no interfaces"
    );
    let mut bus = ScriptedBus::default();
    bus.complete_enumeration_for(configuration.clone());
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");

    let enumerated = host
        .enumerate(&mut bus, address)
        .expect("nine-byte configuration completes enumeration");

    assert_eq!(enumerated.configuration_descriptor(), configuration);
    assert_eq!(
        enumerated.interfaces(0),
        Some([].as_slice()),
        "enumeration should return an empty interface list"
    );
    assert!(bus.responses.is_empty());
}

#[test]
fn packet_bus_enumeration_rejects_invalid_packets_at_each_control_stage() {
    let address = Address::new(5).expect("assigned address fits");
    let mut host = FullSpeedHost::new();

    let mut setup_data = ScriptedBus::default();
    setup_data.respond(None);
    setup_data.respond(Some(UsbPacket::data(DataPid::Data0, vec![0])));
    assert_eq!(
        host.enumerate(&mut setup_data, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Unexpected(UsbPacket::data(DataPid::Data0, vec![0]))
        ))
    );

    let mut descriptor_in = ScriptedBus::default();
    descriptor_in.setup_acknowledged();
    descriptor_in.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    assert_eq!(
        host.enumerate(&mut descriptor_in, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Unexpected(UsbPacket::handshake(HandshakePid::Ack))
        ))
    );

    let mut in_ack = ScriptedBus::default();
    in_ack.setup_acknowledged();
    in_ack.respond(Some(UsbPacket::data(
        DataPid::Data1,
        device_descriptor().to_vec(),
    )));
    in_ack.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    assert_eq!(
        host.enumerate(&mut in_ack, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Unexpected(UsbPacket::handshake(HandshakePid::Ack))
        ))
    );

    let mut out_token = ScriptedBus::default();
    out_token.setup_acknowledged();
    out_token.in_data_acknowledged(DataPid::Data1, device_descriptor().to_vec());
    out_token.respond(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        host.enumerate(&mut out_token, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Unexpected(UsbPacket::handshake(HandshakePid::Nak))
        ))
    );

    let mut nonempty_status = ScriptedBus::default();
    nonempty_status.setup_acknowledged();
    nonempty_status.in_data_acknowledged(DataPid::Data1, device_descriptor().to_vec());
    nonempty_status.status_out_acknowledged();
    nonempty_status.setup_acknowledged();
    nonempty_status.in_data_acknowledged(DataPid::Data1, vec![1]);
    assert_eq!(
        host.enumerate(&mut nonempty_status, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Data(vec![1])
        ))
    );
}

#[test]
fn packet_bus_enumeration_rejects_malformed_descriptor_lengths() {
    let address = Address::new(5).expect("assigned address fits");
    for (payload, actual) in [(Vec::new(), 0), (vec![0; 19], 19)] {
        let mut bus = ScriptedBus::default();
        bus.setup_acknowledged();
        bus.in_data_acknowledged(DataPid::Data1, payload);
        let mut host = FullSpeedHost::new();
        assert_eq!(
            host.enumerate(&mut bus, address),
            Err(EnumerationError::DescriptorLengthMismatch {
                expected: 18,
                actual,
            })
        );
    }

    let mut short_configuration = ScriptedBus::default();
    short_configuration.setup_acknowledged();
    short_configuration.in_data_acknowledged(DataPid::Data1, device_descriptor().to_vec());
    short_configuration.status_out_acknowledged();
    short_configuration.setup_acknowledged();
    short_configuration.in_data_acknowledged(DataPid::Data1, Vec::new());
    short_configuration.setup_acknowledged();
    let invalid_configuration = vec![9, 2, 8, 0, 1, 1, 0, 0x80, 50];
    short_configuration.in_data_acknowledged(DataPid::Data1, invalid_configuration);
    short_configuration.status_out_acknowledged();
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.enumerate(&mut short_configuration, address),
        Err(EnumerationError::DescriptorLengthMismatch {
            expected: 9,
            actual: 8,
        })
    );
}

#[test]
fn packet_bus_enumeration_reports_unexpected_responses_and_transport_errors() {
    let address = Address::new(5).expect("assigned address fits");
    let mut host = FullSpeedHost::new();
    let mut no_response = ScriptedBus::default();
    no_response.respond(None);
    no_response.respond(None);
    assert_eq!(
        host.enumerate(&mut no_response, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::NoResponse
        ))
    );

    let mut nak = ScriptedBus::default();
    nak.respond(None);
    nak.respond(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        host.enumerate(&mut nak, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Nak
        ))
    );

    let mut stall = ScriptedBus::default();
    stall.respond(None);
    stall.respond(Some(UsbPacket::handshake(HandshakePid::Stall)));
    assert_eq!(
        host.enumerate(&mut stall, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Stall
        ))
    );

    let mut unexpected = ScriptedBus::default();
    unexpected.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    assert_eq!(
        host.enumerate(&mut unexpected, address),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Unexpected(UsbPacket::handshake(HandshakePid::Ack))
        ))
    );

    let mut transport_error = ScriptedBus::default();
    transport_error.fail();
    assert_eq!(
        host.enumerate(&mut transport_error, address),
        Err(EnumerationError::Bus(ScriptedBusError))
    );
}

#[test]
fn packet_level_host_rejects_zero_address_and_stalled_enumeration() {
    let mut device = enumerable_device();
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.enumerate(&mut device, Address::new(0).expect("address fits")),
        Err(EnumerationError::AssignedAddressIsZero)
    );

    let mut unconfigured_device =
        FullSpeedDevice::new(Address::new(0).expect("default address fits"));
    assert_eq!(
        host.enumerate(
            &mut unconfigured_device,
            Address::new(5).expect("address fits")
        ),
        Err(EnumerationError::UnexpectedResponse(
            HostTransactionResponse::Stall
        ))
    );
}

#[test]
fn packet_level_host_reports_setup_stall_without_resetting_endpoint_toggles() {
    let mut device = FullSpeedDevice::new(Address::new(0).expect("default address fits"));
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.send_setup(
            &mut device,
            Address::new(0).expect("default address fits"),
            SetupPacket::new(0x80, 6, 0x0100, 0, 18)
        ),
        Ok(HostTransactionResponse::Stall)
    );
}

#[test]
fn packet_level_host_returns_no_response_for_other_addresses() {
    let mut device = enumerable_device();
    let mut host = FullSpeedHost::new();
    let address = Address::new(9).expect("address fits");
    let endpoint = Endpoint::new(0).expect("control endpoint fits");
    assert_eq!(
        host.send_setup(
            &mut device,
            address,
            SetupPacket::new(0x80, 6, 0x0100, 0, 18)
        ),
        Ok(HostTransactionResponse::NoResponse)
    );
    assert_eq!(
        host.send_out(&mut device, address, endpoint, Vec::new()),
        Ok(HostTransactionResponse::NoResponse)
    );
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::NoResponse)
    );
}

#[test]
fn packet_level_bus_reset_restores_default_state_and_requeues_unacknowledged_in_data() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let default_address = Address::new(0).expect("default address fits");
    let mut device = duplex_endpoint_device();
    device.assign_address(address);
    let mut host = FullSpeedHost::new();

    assert_eq!(
        host.send_setup(&mut device, address, SetupPacket::new(0, 9, 1, 0, 0),),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(
            &mut device,
            address,
            Endpoint::new(0).expect("endpoint zero fits")
        ),
        Ok(HostTransactionResponse::Data(Vec::new()))
    );
    assert_eq!(
        host.send_out(&mut device, address, endpoint, vec![0x11]),
        Ok(HostTransactionResponse::Acknowledged)
    );
    device
        .queue_in_payload(endpoint, vec![0x22])
        .expect("IN payload fits endpoint");
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::Data(vec![0x22]))
    );

    device
        .queue_in_payload(endpoint, vec![0x33])
        .expect("second IN payload fits endpoint");
    let in_token =
        UsbPacket::token(TokenPid::In, address.get(), endpoint.get()).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&in_token),
        Ok(Some(UsbPacket::data(DataPid::Data1, vec![0x33])))
    );
    device
        .set_endpoint_halted(endpoint, EndpointDirection::Out, true)
        .expect("OUT endpoint is configured");
    device
        .set_endpoint_halted(endpoint, EndpointDirection::In, true)
        .expect("IN endpoint is configured");

    let out_token = UsbPacket::token(TokenPid::Out, address.get(), endpoint.get())
        .expect("OUT token fields fit");
    assert_eq!(device.handle_packet(&out_token), Ok(None));
    assert_eq!(host.bus_reset(&mut device), Ok(()));
    assert_eq!(device.address(), default_address);
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x44])),
        Err(DeviceError::UnexpectedPacketSequence),
        "reset should cancel the pending OUT data stage"
    );

    assert_eq!(
        host.send_setup(
            &mut device,
            default_address,
            SetupPacket::new(0x80, 8, 0, 0, 1),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(
            &mut device,
            default_address,
            Endpoint::new(0).expect("endpoint zero fits")
        ),
        Ok(HostTransactionResponse::Data(vec![0])),
        "reset should restore the unconfigured state"
    );
    assert_eq!(
        host.send_out(
            &mut device,
            default_address,
            Endpoint::new(0).expect("endpoint zero fits"),
            Vec::new(),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );

    assert_eq!(
        host.send_setup(
            &mut device,
            default_address,
            SetupPacket::new(0, 5, u16::from(address.get()), 0, 0),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(
            &mut device,
            default_address,
            Endpoint::new(0).expect("endpoint zero fits")
        ),
        Ok(HostTransactionResponse::Data(Vec::new()))
    );
    assert_eq!(device.address(), address);
    assert_eq!(
        host.send_setup(&mut device, address, SetupPacket::new(0, 9, 1, 0, 0)),
        Ok(HostTransactionResponse::Acknowledged),
        "the host should select the configuration again after bus reset"
    );
    assert_eq!(
        host.receive_in(
            &mut device,
            address,
            Endpoint::new(0).expect("endpoint zero fits")
        ),
        Ok(HostTransactionResponse::Data(Vec::new()))
    );
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::Data(vec![0x33])),
        "reset should restart the preserved IN payload at DATA0 and clear its halt"
    );
    assert_eq!(
        host.send_out(&mut device, address, endpoint, vec![0x55]),
        Ok(HostTransactionResponse::Acknowledged),
        "reset should restart OUT at DATA0 and clear its halt"
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0x11], vec![0x55]][..]),
        "reset DATA0 should be delivered once after the earlier DATA0 transaction"
    );
}

#[test]
fn host_reset_errors_preserve_endpoint_toggles() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut bus = ScriptedBus::default();
    bus.fail_reset();
    bus.respond(None);
    bus.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.accept_out_response(address, endpoint, HandshakePid::Ack),
        HostTransactionResponse::Acknowledged
    );

    assert_eq!(host.bus_reset(&mut bus), Err(ScriptedBusError));
    assert_eq!(bus.resets, 1, "the bus should receive one reset attempt");
    assert_eq!(
        host.send_out(&mut bus, address, endpoint, vec![0x55]),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        bus.packets.get(1),
        Some(&UsbPacket::data(DataPid::Data1, vec![0x55])),
        "a failed reset must not clear host endpoint toggles"
    );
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
fn device_routes_out_transactions_and_acknowledges_duplicate_retries_once() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(2).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 64)
        .expect("endpoint configuration is valid");
    let token = UsbPacket::token(TokenPid::Out, 7, 2).expect("token fields fit");
    let data = UsbPacket::data(DataPid::Data0, vec![0x12, 0x34]);

    assert_eq!(device.handle_packet(&token), Ok(None));
    assert_eq!(
        device.handle_packet(&data),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(device.handle_packet(&token), Ok(None));
    assert_eq!(
        device.handle_packet(&data),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device
            .received_out_payloads(endpoint)
            .expect("OUT endpoint is configured"),
        &[vec![0x12, 0x34]]
    );
}

#[test]
fn device_retries_in_data_until_host_ack_then_toggles() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    device
        .configure_endpoint(endpoint, EndpointDirection::In, 64)
        .expect("endpoint configuration is valid");
    device
        .queue_in_payload(endpoint, vec![0xa5])
        .expect("payload fits endpoint");
    let token = UsbPacket::token(TokenPid::In, 7, 1).expect("token fields fit");
    let data0 = UsbPacket::data(DataPid::Data0, vec![0xa5]);

    assert_eq!(device.handle_packet(&token), Ok(Some(data0.clone())));
    assert_eq!(device.handle_packet(&token), Ok(Some(data0)));
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    assert_eq!(
        device.handle_packet(&token),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nak)))
    );
    device
        .queue_in_payload(endpoint, vec![0x5a])
        .expect("payload fits endpoint");
    assert_eq!(
        device.handle_packet(&token),
        Ok(Some(UsbPacket::data(DataPid::Data1, vec![0x5a])))
    );
}

#[test]
fn string_descriptors_encode_utf16_language_ids_and_requested_prefixes() {
    let mut device = enumerable_device();
    device
        .configure_string_descriptors(0x0409, vec!["é🦀".to_owned()])
        .expect("UTF-16 string descriptors fit");
    let default_address = Address::new(0).expect("default address fits");
    let control_endpoint = Endpoint::new(0).expect("control endpoint fits");
    let mut host = FullSpeedHost::new();

    assert_eq!(
        host.send_setup(
            &mut device,
            default_address,
            SetupPacket::new(0x80, 6, 0x0300, 0, 4),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, default_address, control_endpoint),
        Ok(HostTransactionResponse::Data(vec![4, 3, 0x09, 0x04]))
    );
    assert_eq!(
        host.send_out(&mut device, default_address, control_endpoint, Vec::new()),
        Ok(HostTransactionResponse::Acknowledged)
    );

    assert_eq!(
        host.send_setup(
            &mut device,
            default_address,
            SetupPacket::new(0x80, 6, 0x0301, 0x0409, 8),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, default_address, control_endpoint),
        Ok(HostTransactionResponse::Data(vec![
            8, 3, 0xe9, 0, 0x3e, 0xd8, 0x80, 0xdd,
        ]))
    );
    assert_eq!(
        host.send_out(&mut device, default_address, control_endpoint, Vec::new()),
        Ok(HostTransactionResponse::Acknowledged)
    );

    assert_eq!(
        host.send_setup(
            &mut device,
            default_address,
            SetupPacket::new(0x80, 6, 0x0301, 0x0409, 4),
        ),
        Ok(HostTransactionResponse::Acknowledged)
    );
    assert_eq!(
        host.receive_in(&mut device, default_address, control_endpoint),
        Ok(HostTransactionResponse::Data(vec![8, 3, 0xe9, 0]))
    );
    assert_eq!(
        host.send_out(&mut device, default_address, control_endpoint, Vec::new()),
        Ok(HostTransactionResponse::Acknowledged)
    );
}

#[test]
fn host_reads_language_ids_and_complete_string_descriptors() {
    let mut device = enumerable_device();
    device
        .configure_string_descriptors(0x0409, vec!["Matriochki".to_owned()])
        .expect("UTF-16 string descriptor fits");
    let mut host = FullSpeedHost::new();
    let address = Address::new(0).expect("default address fits");

    assert_eq!(
        host.read_string_descriptor(&mut device, address, 0, 0),
        Ok(vec![4, 3, 0x09, 0x04]),
        "index zero should return the configured language ID"
    );
    assert_eq!(
        host.read_string_descriptor(&mut device, address, 1, 0x0409),
        Ok(vec![
            22, 3, 77, 0, 97, 0, 116, 0, 114, 0, 105, 0, 111, 0, 99, 0, 104, 0, 107, 0, 105, 0,
        ]),
        "the host should fetch the complete UTF-16LE string"
    );
}

#[test]
fn host_reads_string_descriptors_from_multiple_languages() {
    let mut device = enumerable_device();
    device
        .configure_string_descriptor_languages(vec![
            (0x0409, vec!["Hello".to_owned()]),
            (0x0411, vec!["こんにちは".to_owned()]),
        ])
        .expect("language sets are valid");
    let mut host = FullSpeedHost::new();
    let address = Address::new(0).expect("default address fits");

    assert_eq!(
        host.read_string_descriptor(&mut device, address, 0, 0),
        Ok(vec![6, 3, 0x09, 0x04, 0x11, 0x04])
    );
    assert_eq!(
        host.read_string_descriptor(&mut device, address, 1, 0x0409),
        Ok(vec![12, 3, 72, 0, 101, 0, 108, 0, 108, 0, 111, 0])
    );
    assert_eq!(
        host.read_string_descriptor(&mut device, address, 1, 0x0411),
        Ok(vec![
            12, 3, 0x53, 0x30, 0x93, 0x30, 0x6b, 0x30, 0x61, 0x30, 0x6f, 0x30
        ])
    );
}

#[test]
fn host_rejects_invalid_string_descriptor_requests_and_headers() {
    let mut bus = ScriptedBus::default();
    let mut host = FullSpeedHost::new();
    let address = Address::new(5).expect("assigned address fits");
    assert_eq!(
        host.read_string_descriptor(&mut bus, address, 0, 0x0409),
        Err(EnumerationError::InvalidStringDescriptorRequest),
        "the language-ID descriptor must use language ID zero"
    );
    assert!(
        bus.packets.is_empty(),
        "invalid requests should not reach the bus"
    );

    bus.setup_acknowledged();
    bus.in_data_acknowledged(DataPid::Data1, vec![3, 3]);
    bus.status_out_acknowledged();
    assert_eq!(
        host.read_string_descriptor(&mut bus, address, 1, 0x0409),
        Err(EnumerationError::InvalidStringDescriptor),
        "string descriptors with odd byte lengths must be rejected"
    );

    bus.setup_acknowledged();
    bus.in_data_acknowledged(DataPid::Data1, vec![6, 3]);
    bus.status_out_acknowledged();
    bus.setup_acknowledged();
    bus.in_data_acknowledged(DataPid::Data1, vec![6, 3, 0x09, 0x04, 0x09, 0x04]);
    bus.status_out_acknowledged();
    assert_eq!(
        host.read_string_descriptor(&mut bus, address, 0, 0),
        Err(EnumerationError::InvalidStringDescriptor),
        "language-ID descriptors must not repeat a language"
    );
}

#[test]
fn string_descriptor_configuration_rejects_zero_language_id() {
    assert_eq!(
        enumerable_device().configure_string_descriptors(0, vec!["invalid".to_owned()]),
        Err(DeviceError::InvalidStringLanguageId),
        "language ID zero is reserved for the language-ID descriptor request"
    );
}

#[test]
fn string_descriptors_stall_for_unknown_indices_and_language_ids() {
    let mut device = enumerable_device();
    device
        .configure_string_descriptors(0x0409, vec!["Matriochki".to_owned()])
        .expect("string descriptor fits");
    let default_address = Address::new(0).expect("default address fits");
    let control_endpoint = Endpoint::new(0).expect("control endpoint fits");
    let mut host = FullSpeedHost::new();

    for (descriptor_index, language_id) in [(1, 0x0411), (2, 0x0409)] {
        assert_eq!(
            host.send_setup(
                &mut device,
                default_address,
                SetupPacket::new(0x80, 6, 0x0300 | descriptor_index, language_id, 16,),
            ),
            Ok(HostTransactionResponse::Acknowledged)
        );
        assert_eq!(
            host.receive_in(&mut device, default_address, control_endpoint),
            Ok(HostTransactionResponse::Stall),
            "unsupported string index or language should stall"
        );
    }
}

#[test]
fn string_descriptor_configuration_rejects_unrepresentable_counts_and_lengths() {
    let mut device = enumerable_device();
    assert_eq!(
        device.configure_string_descriptors(0x0409, vec!["a".repeat(127)]),
        Err(DeviceError::StringDescriptorTooLong { utf16_units: 127 })
    );
    let too_many_strings = (0..=u8::MAX).map(|_| String::new()).collect();
    assert_eq!(
        device.configure_string_descriptors(0x0409, too_many_strings),
        Err(DeviceError::TooManyStringDescriptors { count: 256 })
    );
    assert_eq!(
        device.configure_string_descriptor_languages(vec![
            (0x0409, Vec::new()),
            (0x0409, Vec::new()),
        ]),
        Err(DeviceError::DuplicateStringLanguageId(0x0409))
    );
    let too_many_languages = (1..=127)
        .map(|language_id| (language_id, Vec::new()))
        .collect();
    assert_eq!(
        device.configure_string_descriptor_languages(too_many_languages),
        Err(DeviceError::TooManyStringLanguages { count: 127 })
    );
}

#[test]
fn get_configuration_descriptor_sends_data1_then_toggles_and_terminates_with_zlp() {
    let mut device = enumerable_device();
    let endpoint = Endpoint::new(0).expect("control endpoint fits");
    device
        .configure_endpoint(
            Endpoint::new(1).expect("endpoint fits"),
            EndpointDirection::Out,
            64,
        )
        .expect("non-control endpoint is valid");
    device
        .set_endpoint_halted(endpoint, EndpointDirection::Out, true)
        .expect("OUT control endpoint is configured");
    device
        .set_endpoint_halted(endpoint, EndpointDirection::In, true)
        .expect("IN control endpoint is configured");
    let setup = SetupPacket::new(0x80, 6, 0x0200, 0, 64);
    assert_eq!(
        send_setup(&mut device, 0, setup),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );

    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    for (index, bytes) in configuration_descriptor().chunks(8).enumerate() {
        let pid = if index % 2 == 0 {
            DataPid::Data1
        } else {
            DataPid::Data0
        };
        assert_eq!(
            device.handle_packet(&input),
            Ok(Some(UsbPacket::data(pid, bytes.to_vec())))
        );
        assert_eq!(
            device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
            Ok(None)
        );
    }
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    let output = UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fields fit");
    assert_eq!(device.handle_packet(&output), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
}

#[test]
fn get_device_descriptor_returns_the_requested_prefix_and_status_out() {
    let mut device = enumerable_device();
    let setup = SetupPacket::new(0x80, 6, 0x0100, 0, 8);
    assert_eq!(
        send_setup(&mut device, 0, setup),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(
            DataPid::Data1,
            device_descriptor()[..8].to_vec()
        )))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    let output = UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fields fit");
    assert_eq!(device.handle_packet(&output), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
}

#[test]
fn set_address_applies_only_after_the_status_in_packet_is_acknowledged() {
    let mut device = enumerable_device();
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0, 5, 5, 0, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let old_address_input = UsbPacket::token(TokenPid::In, 0, 0).expect("token fields fit");
    assert_eq!(
        device.handle_packet(&old_address_input),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_eq!(device.address().get(), 0);
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    assert_eq!(device.address().get(), 5);
    assert_eq!(device.handle_packet(&old_address_input), Ok(None));
    let new_address_input = UsbPacket::token(TokenPid::In, 5, 0).expect("token fields fit");
    assert_eq!(
        device.handle_packet(&new_address_input),
        Ok(Some(UsbPacket::handshake(HandshakePid::Nak)))
    );
}

#[test]
fn configuration_requests_apply_after_status_and_report_current_value() {
    let mut device = enumerable_device();
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0, 9, 1, 0, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );

    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x80, 8, 0, 0, 1)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(DataPid::Data1, vec![1])))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    let output = UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fields fit");
    assert_eq!(device.handle_packet(&output), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
}

#[test]
fn host_standard_state_requests_read_and_change_configuration_and_interfaces() {
    let address = Address::new(0).expect("default address fits");
    let mut device = interface_alternate_device();
    let mut host = FullSpeedHost::new();

    assert_eq!(
        host.get_configuration(&mut device, address),
        Ok(0),
        "GET_CONFIGURATION should report the unconfigured state"
    );
    assert_eq!(host.set_configuration(&mut device, address, 1), Ok(()));
    assert_eq!(
        host.get_configuration(&mut device, address),
        Ok(1),
        "SET_CONFIGURATION should select the requested configuration"
    );
    assert_eq!(
        host.get_interface(&mut device, address, 0),
        Ok(0),
        "interfaces should start at alternate setting zero"
    );
    assert_eq!(host.set_interface(&mut device, address, 0, 1), Ok(()));
    assert_eq!(
        host.get_interface(&mut device, address, 0),
        Ok(1),
        "SET_INTERFACE should select the requested alternate setting"
    );

    assert_eq!(host.set_configuration(&mut device, address, 0), Ok(()));
    assert_eq!(host.get_configuration(&mut device, address), Ok(0));
    assert_eq!(host.set_configuration(&mut device, address, 1), Ok(()));
    assert_eq!(
        host.get_interface(&mut device, address, 0),
        Ok(0),
        "changing configuration should restore the default alternate setting"
    );
}

#[test]
fn host_reads_device_and_interface_status_and_changes_remote_wakeup_state() {
    let address = Address::new(5).expect("assigned address fits");
    let mut device = enumerable_device();
    let mut configuration = configuration_descriptor();
    configuration[7] = 0xe0;
    device
        .configure_configuration_descriptors(device_descriptor(), vec![configuration])
        .expect("self-powered remote-wakeup configuration is valid");
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("device enumeration succeeds");

    assert_eq!(host.get_device_status(&mut device, address), Ok(1));
    assert_eq!(host.get_interface_status(&mut device, address, 0), Ok(0));
    assert_eq!(host.set_remote_wakeup(&mut device, address, true), Ok(()));
    assert_eq!(host.get_device_status(&mut device, address), Ok(3));
    assert_eq!(host.set_remote_wakeup(&mut device, address, false), Ok(()));
    assert_eq!(host.get_device_status(&mut device, address), Ok(1));
    assert_eq!(host.set_configuration(&mut device, address, 0), Ok(()));
    assert_eq!(host.get_device_status(&mut device, address), Ok(0));
}

#[test]
fn host_endpoint_halt_requests_report_status_and_reset_data_toggles() {
    let address = Address::new(5).expect("assigned address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = active_duplex_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("device enumeration succeeds");

    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::Out),
        Ok(0),
        "the configured OUT endpoint starts unhalted"
    );
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::In),
        Ok(0),
        "the configured IN endpoint starts unhalted"
    );
    assert_eq!(
        host.send_out(&mut device, address, endpoint, vec![0x10]),
        Ok(HostTransactionResponse::Acknowledged),
        "the initial OUT packet is accepted"
    );
    host.set_endpoint_halt(&mut device, address, endpoint, EndpointDirection::Out)
        .expect("the host can halt the configured OUT endpoint");
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::Out),
        Ok(1),
        "GET_STATUS reports the OUT halt"
    );
    host.clear_endpoint_halt(&mut device, address, endpoint, EndpointDirection::Out)
        .expect("the host can clear the OUT endpoint halt");
    assert_eq!(
        host.send_out(&mut device, address, endpoint, vec![0x11]),
        Ok(HostTransactionResponse::Acknowledged),
        "clearing halt restarts the host and device OUT toggles"
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0x10], vec![0x11]][..]),
        "the post-clear DATA0 packet is delivered once"
    );

    device
        .queue_in_payload(endpoint, vec![0x20])
        .expect("the IN payload fits the configured endpoint");
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::Data(vec![0x20])),
        "the initial IN packet is accepted"
    );
    host.set_endpoint_halt(&mut device, address, endpoint, EndpointDirection::In)
        .expect("the host can halt the configured IN endpoint");
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::In),
        Ok(1),
        "GET_STATUS reports the IN halt"
    );
    host.clear_endpoint_halt(&mut device, address, endpoint, EndpointDirection::In)
        .expect("the host can clear the IN endpoint halt");
    device
        .queue_in_payload(endpoint, vec![0x21])
        .expect("the next IN payload fits the configured endpoint");
    assert_eq!(
        host.receive_in(&mut device, address, endpoint),
        Ok(HostTransactionResponse::Data(vec![0x21])),
        "clearing halt restarts the host and device IN toggles"
    );
}

#[test]
fn host_endpoint_status_reports_stalls_bad_lengths_and_bus_errors() {
    let address = Address::new(0).expect("default address fits");
    let endpoint = Endpoint::new(2).expect("endpoint fits");
    let mut device = active_duplex_endpoint_device();
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.get_endpoint_status(&mut device, address, endpoint, EndpointDirection::In),
        Err(StandardRequestError::UnexpectedResponse(
            HostTransactionResponse::Stall
        )),
        "GET_STATUS reports STALL for an inactive endpoint"
    );

    let mut malformed_data = ScriptedBus::default();
    malformed_data.setup_acknowledged();
    malformed_data.in_data_acknowledged(DataPid::Data1, vec![1]);
    assert_eq!(
        host.get_endpoint_status(
            &mut malformed_data,
            address,
            Endpoint::new(1).expect("endpoint fits"),
            EndpointDirection::In,
        ),
        Err(StandardRequestError::ResponseLengthMismatch {
            expected: 2,
            actual: 1,
        }),
        "GET_STATUS requires a two-byte endpoint status"
    );

    let mut failed_bus = ScriptedBus::default();
    failed_bus.fail();
    assert_eq!(
        host.get_endpoint_status(
            &mut failed_bus,
            address,
            Endpoint::new(1).expect("endpoint fits"),
            EndpointDirection::In,
        ),
        Err(StandardRequestError::Bus(ScriptedBusError)),
        "endpoint status requests preserve transport failures"
    );
}

#[test]
fn host_interface_change_resets_only_that_interfaces_endpoint_toggles() {
    let address = Address::new(5).expect("assigned address fits");
    let mut device = multi_interface_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("device enumeration succeeds");
    advance_host_toggles(&mut host, address);

    assert_eq!(host.set_interface(&mut device, address, 0, 1), Ok(()));

    assert_host_out_toggle(&mut host, address, 1, DataPid::Data0);
    assert_host_out_toggle(&mut host, address, 3, DataPid::Data0);
    assert_host_out_toggle(&mut host, address, 5, DataPid::Data1);
    assert_host_in_toggle(&mut host, address, 1, DataPid::Data1);
    assert_host_in_toggle(&mut host, address, 2, DataPid::Data0);
    assert_host_in_toggle(&mut host, address, 4, DataPid::Data0);
}

#[test]
fn host_configuration_change_resets_all_non_control_endpoint_toggles() {
    let address = Address::new(5).expect("assigned address fits");
    let mut device = multi_interface_endpoint_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("device enumeration succeeds");
    advance_host_toggles(&mut host, address);

    assert_eq!(host.set_configuration(&mut device, address, 1), Ok(()));

    for number in [1, 3, 5] {
        assert_host_out_toggle(&mut host, address, number, DataPid::Data0);
    }
    for number in [1, 2, 4] {
        assert_host_in_toggle(&mut host, address, number, DataPid::Data0);
    }
}

#[test]
fn host_standard_state_requests_report_stalls_lengths_and_transport_errors() {
    let address = Address::new(0).expect("default address fits");
    let mut device = active_interface_device();
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.set_interface(&mut device, address, 0, 2),
        Err(StandardRequestError::UnexpectedResponse(
            HostTransactionResponse::Stall
        )),
        "an unsupported alternate setting should be reported as STALL"
    );

    let mut malformed_data = ScriptedBus::default();
    malformed_data.setup_acknowledged();
    malformed_data.in_data_acknowledged(DataPid::Data1, vec![0, 1]);
    assert_eq!(
        host.get_configuration(&mut malformed_data, address),
        Err(StandardRequestError::ResponseLengthMismatch {
            expected: 1,
            actual: 2,
        }),
        "a GET_CONFIGURATION data stage must contain exactly one byte"
    );

    let mut malformed_status = ScriptedBus::default();
    malformed_status.setup_acknowledged();
    malformed_status.in_data_acknowledged(DataPid::Data1, vec![0]);
    assert_eq!(
        host.set_configuration(&mut malformed_status, address, 1),
        Err(StandardRequestError::ResponseLengthMismatch {
            expected: 0,
            actual: 1,
        }),
        "a SET_CONFIGURATION status stage must be empty"
    );

    let mut failed_bus = ScriptedBus::default();
    failed_bus.fail();
    assert_eq!(
        host.get_configuration(&mut failed_bus, address),
        Err(StandardRequestError::Bus(ScriptedBusError)),
        "standard control requests should preserve transport failures"
    );
}

#[test]
fn interface_requests_select_and_report_alternate_settings_after_status_ack() {
    let mut device = active_interface_device();
    assert_interface_setting(&mut device, 0, 0);

    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x01, 11, 1, 0, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "SET_INTERFACE should accept a declared alternate setting"
    );
    let control_in = UsbPacket::token(TokenPid::In, 0, 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new()))),
        "SET_INTERFACE should wait for its status packet"
    );
    assert_interface_setting(&mut device, 0, 0);

    complete_status_in_request(&mut device, SetupPacket::new(0x01, 11, 1, 0, 0));
    assert_interface_setting(&mut device, 0, 1);
    complete_status_in_request(&mut device, SetupPacket::new(0, 9, 1, 0, 0));
    assert_interface_setting(&mut device, 0, 0);

    complete_status_in_request(&mut device, SetupPacket::new(0x01, 11, 1, 0, 0));
    device.bus_reset();
    assert_control_request_stalls(&mut device, SetupPacket::new(0x81, 10, 0, 0, 1));
}

#[test]
fn endpoint_traffic_and_control_requests_follow_the_active_alternate_setting() {
    let mut device = active_endpoint_alternate_device();
    let endpoint_one_out = UsbPacket::token(TokenPid::Out, 0, 1).expect("OUT token fields fit");
    let endpoint_two_in = UsbPacket::token(TokenPid::In, 0, 2).expect("IN token fields fit");
    let endpoint_three_out = UsbPacket::token(TokenPid::Out, 0, 3).expect("OUT token fields fit");
    let endpoint_four_in = UsbPacket::token(TokenPid::In, 0, 4).expect("IN token fields fit");
    device
        .queue_in_payload(Endpoint::new(2).expect("endpoint fits"), vec![0x22])
        .expect("active IN payload fits");
    device
        .queue_in_payload(Endpoint::new(4).expect("endpoint fits"), vec![0x44])
        .expect("inactive IN payload fits");

    assert_eq!(device.handle_packet(&endpoint_one_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x11])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "an endpoint in alternate setting zero should accept OUT data"
    );
    assert_eq!(device.handle_packet(&endpoint_three_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x33])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "an endpoint in an inactive alternate setting should stall OUT data"
    );
    assert_eq!(
        device.handle_packet(&endpoint_two_in),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x22]))),
        "an endpoint in alternate setting zero should return IN data"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None),
        "the host should acknowledge the active IN packet"
    );
    assert_eq!(
        device.handle_packet(&endpoint_four_in),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "an endpoint in an inactive alternate setting should stall IN tokens"
    );
    assert_control_request_stalls(&mut device, SetupPacket::new(0x82, 0, 0, 3, 2));
    assert_control_request_stalls(&mut device, SetupPacket::new(0x02, 3, 0, 3, 0));
    assert_control_request_stalls(&mut device, SetupPacket::new(0x82, 0, 0, 0x84, 2));
    assert_control_request_stalls(&mut device, SetupPacket::new(0x02, 1, 0, 0x84, 0));

    complete_status_in_request(&mut device, SetupPacket::new(0x01, 11, 1, 0, 0));
    assert_eq!(device.handle_packet(&endpoint_one_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x55])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "the previous alternate setting's OUT endpoint should become inactive"
    );
    assert_eq!(device.handle_packet(&endpoint_three_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x33])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "the selected alternate setting's OUT endpoint should become active"
    );
    assert_eq!(
        device.handle_packet(&endpoint_two_in),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "the previous alternate setting's IN endpoint should become inactive"
    );
    assert_eq!(
        device.handle_packet(&endpoint_four_in),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x44]))),
        "the selected alternate setting's IN endpoint should become active"
    );
}

#[test]
fn configuration_and_interface_changes_reset_endpoint_data_toggles() {
    let mut device = active_endpoint_alternate_device();
    let endpoint_one = Endpoint::new(1).expect("endpoint fits");
    let endpoint_two = Endpoint::new(2).expect("endpoint fits");
    let endpoint_one_out =
        UsbPacket::token(TokenPid::Out, 0, endpoint_one.get()).expect("OUT token fields fit");
    let endpoint_two_in =
        UsbPacket::token(TokenPid::In, 0, endpoint_two.get()).expect("IN token fields fit");

    assert_eq!(device.handle_packet(&endpoint_one_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x10])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    device
        .queue_in_payload(endpoint_two, vec![0x20])
        .expect("first IN payload fits");
    assert_eq!(
        device.handle_packet(&endpoint_two_in),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x20])))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );

    complete_status_in_request(&mut device, SetupPacket::new(0x01, 11, 1, 0, 0));
    complete_status_in_request(&mut device, SetupPacket::new(0x01, 11, 0, 0, 0));
    assert_eq!(device.handle_packet(&endpoint_one_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x11])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "returning to an alternate setting should restart its OUT toggle at DATA0"
    );
    device
        .queue_in_payload(endpoint_two, vec![0x21])
        .expect("second IN payload fits");
    assert_eq!(
        device.handle_packet(&endpoint_two_in),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x21]))),
        "returning to an alternate setting should restart its IN toggle at DATA0"
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );

    complete_status_in_request(&mut device, SetupPacket::new(0, 9, 0, 0, 0));
    complete_status_in_request(&mut device, SetupPacket::new(0, 9, 1, 0, 0));
    assert_eq!(device.handle_packet(&endpoint_one_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x12])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "selecting a configuration should restart its OUT toggle at DATA0"
    );
    device
        .queue_in_payload(endpoint_two, vec![0x22])
        .expect("third IN payload fits");
    assert_eq!(
        device.handle_packet(&endpoint_two_in),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x22]))),
        "selecting a configuration should restart its IN toggle at DATA0"
    );
}

#[test]
fn interface_requests_stall_for_invalid_alternate_settings_and_fields() {
    for setup in [
        SetupPacket::new(0x81, 10, 0, 1, 1),
        SetupPacket::new(0x81, 10, 0, 0, 2),
        SetupPacket::new(0x01, 11, 2, 0, 0),
        SetupPacket::new(0x01, 11, 0x0100, 0, 0),
        SetupPacket::new(0x01, 11, 1, 0x0100, 0),
        SetupPacket::new(0x01, 11, 1, 0, 1),
    ] {
        let mut device = active_interface_device();
        assert_control_request_stalls(&mut device, setup);
    }

    let mut unconfigured = interface_alternate_device();
    assert_control_request_stalls(&mut unconfigured, SetupPacket::new(0x81, 10, 0, 0, 1));
}

#[test]
fn remote_wakeup_feature_stalls_when_not_advertised_by_active_configuration() {
    let address = Address::new(5).expect("assigned address fits");
    let mut device = enumerable_device();
    let mut host = FullSpeedHost::new();
    host.enumerate(&mut device, address)
        .expect("device enumeration succeeds");
    assert_eq!(
        send_setup(
            &mut device,
            address.get(),
            SetupPacket::new(0x00, 3, 1, 0, 0)
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let control_in =
        UsbPacket::token(TokenPid::In, address.get(), 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
}

#[test]
fn endpoint_get_status_reports_halt_for_each_direction() {
    let mut device = active_duplex_endpoint_device();
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    device
        .set_endpoint_halted(endpoint, EndpointDirection::Out, true)
        .expect("OUT endpoint is configured");

    assert_endpoint_status(&mut device, 1, true);
    assert_endpoint_status(&mut device, 0x81, false);
    assert_endpoint_status(&mut device, 0, false);
    assert_endpoint_status(&mut device, 0x80, false);
}

#[test]
fn endpoint_halt_features_wait_for_status_ack_and_clear_toggles() {
    let mut device = active_duplex_endpoint_device();
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let endpoint_out = UsbPacket::token(TokenPid::Out, 0, 1).expect("OUT token fields fit");
    let endpoint_in = UsbPacket::token(TokenPid::In, 0, 1).expect("IN token fields fit");

    assert_eq!(device.handle_packet(&endpoint_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x10])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x02, 3, 0, 1, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let control_in = UsbPacket::token(TokenPid::In, 0, 0).expect("control IN token fields fit");
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_endpoint_status(&mut device, 1, false);
    complete_endpoint_feature(&mut device, 3, 1);
    assert_endpoint_status(&mut device, 1, true);
    assert_eq!(device.handle_packet(&endpoint_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, vec![0x11])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall))),
        "SET_FEATURE should halt the OUT endpoint after its status ACK"
    );

    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x02, 1, 0, 1, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_endpoint_status(&mut device, 1, true);
    complete_endpoint_feature(&mut device, 1, 1);
    assert_endpoint_status(&mut device, 1, false);
    assert_eq!(device.handle_packet(&endpoint_out), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![0x12])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack))),
        "CLEAR_FEATURE should reset the OUT data toggle to DATA0"
    );
    assert_eq!(
        device.received_out_payloads(endpoint),
        Some(&[vec![0x10], vec![0x12]][..]),
        "halted OUT data should not be delivered"
    );

    device
        .queue_in_payload(endpoint, vec![0x20])
        .expect("IN payload fits endpoint");
    assert_eq!(
        device.handle_packet(&endpoint_in),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x20])))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x02, 3, 0, 0x81, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_endpoint_status(&mut device, 0x81, false);
    complete_endpoint_feature(&mut device, 3, 0x81);
    assert_endpoint_status(&mut device, 0x81, true);
    device
        .queue_in_payload(endpoint, vec![0x21])
        .expect("IN payload fits endpoint");
    assert_eq!(
        device.handle_packet(&endpoint_in),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );

    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x02, 1, 0, 0x81, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&control_in),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_endpoint_status(&mut device, 0x81, true);
    complete_endpoint_feature(&mut device, 1, 0x81);
    assert_endpoint_status(&mut device, 0x81, false);
    assert_eq!(
        device.handle_packet(&endpoint_in),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x21]))),
        "CLEAR_FEATURE should reset the IN data toggle to DATA0"
    );
}

#[test]
fn malformed_endpoint_standard_requests_stall() {
    let mut device = enumerable_device();
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 64)
        .expect("OUT endpoint is valid");
    let invalid_requests = [
        SetupPacket::new(0x80, 0, 0, 1, 2),
        SetupPacket::new(0x82, 0, 1, 1, 2),
        SetupPacket::new(0x82, 0, 0, 1, 1),
        SetupPacket::new(0x82, 0, 0, 0x11, 2),
        SetupPacket::new(0x82, 0, 0, 0x0101, 2),
        SetupPacket::new(0x82, 0, 0, 2, 2),
        SetupPacket::new(0x02, 3, 1, 1, 0),
        SetupPacket::new(0x02, 3, 0, 1, 1),
        SetupPacket::new(0x02, 3, 0, 0x11, 0),
        SetupPacket::new(0x02, 3, 0, 0, 0),
        SetupPacket::new(0x02, 3, 0, 2, 0),
    ];
    for request in invalid_requests {
        assert_control_request_stalls(&mut device, request);
    }
}

#[test]
fn class_vendor_control_in_responses_support_short_and_truncated_mult_packet_data() {
    let mut device = enumerable_device();
    let request = SetupPacket::new(0xA1, 0x41, 0x0200, 3, 32);
    let response: Vec<u8> = (0..20).collect();
    device
        .configure_class_control_in(request, response.clone())
        .expect("class IN request is valid");

    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.class_control_in(
            &mut device,
            Address::new(0).expect("default address fits"),
            request,
            8
        ),
        Ok(response)
    );

    let truncated_request = SetupPacket::new(0xC0, 0x42, 0, 0, 10);
    device
        .configure_class_control_in(truncated_request, (0..20).collect())
        .expect("vendor IN request is valid");
    assert_eq!(
        host.class_control_in(
            &mut device,
            Address::new(0).expect("default address fits"),
            truncated_request,
            8
        ),
        Ok((0..10).collect())
    );
}

#[test]
fn class_control_in_retries_lost_setup_data_and_status_responses() {
    let mut device = enumerable_device();
    let request = SetupPacket::new(0xA1, 0x41, 0x0200, 3, 8);
    let response = vec![0x5A; 8];
    device
        .configure_class_control_in(request, response.clone())
        .expect("class IN request is valid");
    let mut bus = DroppingSelectedResponseBus {
        device,
        response_exchanges_to_drop: vec![2, 5, 9],
        exchanges: 0,
    };
    let mut host = FullSpeedHost::new();
    let address = Address::new(0).expect("default address fits");
    let attempts = NonZeroUsize::new(2).expect("retry count is nonzero");

    assert_eq!(
        host.class_control_in_with_retries(&mut bus, address, request, 8, attempts),
        Ok(response),
        "class IN should recover from lost SETUP, data and status responses"
    );
    assert!(
        bus.response_exchanges_to_drop.is_empty(),
        "each control-transfer stage should have encountered its scheduled lost response"
    );
}

#[test]
fn class_control_in_retry_limit_is_bounded_and_nak_is_not_retried() {
    let address = Address::new(0).expect("default address fits");
    let request = SetupPacket::new(0xA1, 1, 0, 0, 8);
    let attempts = NonZeroUsize::new(2).expect("retry count is nonzero");
    let mut host = FullSpeedHost::new();
    let mut no_response_bus = ScriptedBus::default();
    for _ in 0..4 {
        no_response_bus.respond(None);
    }

    assert_eq!(
        host.class_control_in_with_retries(&mut no_response_bus, address, request, 8, attempts),
        Err(ControlRequestError::UnexpectedResponse(
            HostTransactionResponse::NoResponse
        )),
        "a class control request should stop after the configured SETUP attempts"
    );
    assert_eq!(
        no_response_bus.packets.len(),
        4,
        "two SETUP attempts each send one token and one DATA packet"
    );

    let mut nak_bus = ScriptedBus::default();
    nak_bus.setup_acknowledged();
    nak_bus.respond(Some(UsbPacket::handshake(HandshakePid::Nak)));
    nak_bus.respond(Some(UsbPacket::data(DataPid::Data1, Vec::new())));
    assert_eq!(
        host.class_control_in_with_retries(&mut nak_bus, address, request, 8, attempts),
        Err(ControlRequestError::UnexpectedResponse(
            HostTransactionResponse::Nak
        )),
        "a NAK should be returned without retrying the IN data stage"
    );
    assert_eq!(
        nak_bus.responses.len(),
        1,
        "the retry helper should not consume a response after a NAK"
    );
}

#[test]
fn class_control_in_rejects_invalid_requests_and_propagates_bus_errors() {
    let mut host = FullSpeedHost::new();
    let address = Address::new(0).expect("default address fits");
    let request = SetupPacket::new(0xA1, 1, 0, 0, 8);
    let mut bus = ScriptedBus::default();

    assert_eq!(
        host.class_control_in(&mut bus, address, SetupPacket::new(0x80, 1, 0, 0, 8), 8),
        Err(ControlRequestError::InvalidRequest)
    );
    assert_eq!(
        host.class_control_in(&mut bus, address, request, 7),
        Err(ControlRequestError::InvalidMaximumPacketSize(7))
    );
    assert!(bus.packets.is_empty());

    bus.fail();
    assert_eq!(
        host.class_control_in(&mut bus, address, request, 8),
        Err(ControlRequestError::Bus(ScriptedBusError))
    );

    let mut failed_data_bus = ScriptedBus::default();
    failed_data_bus.setup_acknowledged();
    failed_data_bus.fail();
    assert_eq!(
        host.class_control_in(&mut failed_data_bus, address, request, 8),
        Err(ControlRequestError::Bus(ScriptedBusError))
    );

    let mut failed_ack_bus = ScriptedBus::default();
    failed_ack_bus.setup_acknowledged();
    failed_ack_bus.respond(Some(UsbPacket::data(DataPid::Data1, vec![1])));
    failed_ack_bus.fail();
    assert_eq!(
        host.class_control_in(&mut failed_ack_bus, address, request, 8),
        Err(ControlRequestError::Bus(ScriptedBusError))
    );

    let mut failed_status_bus = ScriptedBus::default();
    failed_status_bus.setup_acknowledged();
    failed_status_bus.in_data_acknowledged(DataPid::Data1, vec![1]);
    failed_status_bus.fail();
    assert_eq!(
        host.class_control_in(&mut failed_status_bus, address, request, 8),
        Err(ControlRequestError::Bus(ScriptedBusError))
    );
}

#[test]
fn class_control_in_rejects_oversized_data_and_incomplete_status_stages() {
    let address = Address::new(0).expect("default address fits");
    let request = SetupPacket::new(0xA1, 1, 0, 0, 8);
    let mut host = FullSpeedHost::new();
    let mut oversized_bus = ScriptedBus::default();
    oversized_bus.setup_acknowledged();
    oversized_bus.respond(Some(UsbPacket::data(DataPid::Data1, vec![0; 9])));
    oversized_bus.respond(None);
    assert_eq!(
        host.class_control_in(&mut oversized_bus, address, request, 8),
        Err(ControlRequestError::ResponseTooLong {
            expected: 8,
            actual: 9
        })
    );

    let mut no_data_bus = ScriptedBus::default();
    no_data_bus.setup_acknowledged();
    no_data_bus.respond(None);
    assert_eq!(
        host.class_control_in(&mut no_data_bus, address, request, 8),
        Err(ControlRequestError::UnexpectedResponse(
            HostTransactionResponse::NoResponse
        ))
    );

    let mut rejected_status_bus = ScriptedBus::default();
    rejected_status_bus.setup_acknowledged();
    rejected_status_bus.in_data_acknowledged(DataPid::Data1, vec![1]);
    rejected_status_bus.respond(None);
    rejected_status_bus.respond(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        host.class_control_in(&mut rejected_status_bus, address, request, 8),
        Err(ControlRequestError::UnexpectedResponse(
            HostTransactionResponse::Nak
        ))
    );
}

#[test]
fn class_vendor_control_out_packetizes_data_and_commits_after_status_ack() {
    let mut device = enumerable_device();
    let request = SetupPacket::new(0x21, 0x09, 0x0200, 3, 20);
    let payload: Vec<u8> = (0..20).collect();
    device
        .configure_class_control_out(request)
        .expect("class OUT request is valid");
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.class_control_out(
            &mut device,
            Address::new(0).expect("default address fits"),
            request,
            &payload,
            8
        ),
        Ok(())
    );
    let expected_payloads = vec![payload];
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some(expected_payloads.as_slice())
    );
}

#[test]
fn class_control_out_retries_lost_setup_data_and_status_responses_once() {
    let mut device = enumerable_device();
    let request = SetupPacket::new(0x21, 0x09, 0x0200, 3, 8);
    device
        .configure_class_control_out(request)
        .expect("class OUT request is valid");
    let mut bus = DroppingSelectedResponseBus {
        device,
        response_exchanges_to_drop: vec![2, 6, 9],
        exchanges: 0,
    };
    let mut host = FullSpeedHost::new();
    let address = Address::new(0).expect("default address fits");
    let payload = vec![0x5A; 8];
    let attempts = NonZeroUsize::new(2).expect("retry count is nonzero");

    assert_eq!(
        host.class_control_out_with_retries(&mut bus, address, request, &payload, 8, attempts),
        Ok(()),
        "class OUT should recover from lost SETUP, data and status responses"
    );
    assert!(
        bus.response_exchanges_to_drop.is_empty(),
        "each control-transfer stage should have encountered its scheduled lost response"
    );
    let received_payloads = vec![payload];
    assert_eq!(
        bus.device.received_class_control_out_payloads(request),
        Some(received_payloads.as_slice()),
        "a retried OUT data packet should be delivered only once"
    );
}

#[test]
fn class_vendor_control_out_deduplicates_retries_and_accepts_zero_length_requests() {
    let mut device = enumerable_device();
    let request = SetupPacket::new(0x40, 0x31, 0, 0, 16);
    device
        .configure_class_control_out(request)
        .expect("vendor OUT request is valid");
    assert_eq!(
        send_setup(&mut device, 0, request),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );

    let out = UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fields fit");
    let first = UsbPacket::data(DataPid::Data1, vec![1; 8]);
    let second = UsbPacket::data(DataPid::Data0, vec![2; 8]);
    for packet in [&first, &first] {
        assert_eq!(device.handle_packet(&out), Ok(None));
        assert_eq!(
            device.handle_packet(packet),
            Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
        );
    }
    assert_eq!(device.handle_packet(&out), Ok(None));
    assert_eq!(
        device.handle_packet(&second),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(device.handle_packet(&out), Ok(None));
    assert_eq!(
        device.handle_packet(&second),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let no_completed_payloads = Vec::new();
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some(no_completed_payloads.as_slice())
    );

    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    let expected_data: Vec<u8> = vec![1; 8].into_iter().chain(vec![2; 8]).collect();
    let expected_payloads = vec![expected_data];
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some(expected_payloads.as_slice())
    );

    let empty_request = SetupPacket::new(0x40, 0x32, 0, 0, 0);
    device
        .configure_class_control_out(empty_request)
        .expect("zero-length class OUT request is valid");
    let mut host = FullSpeedHost::new();
    assert_eq!(
        host.class_control_out(
            &mut device,
            Address::new(0).expect("default address fits"),
            empty_request,
            &[],
            8
        ),
        Ok(())
    );
    let expected_empty_payloads = vec![Vec::new()];
    assert_eq!(
        device.received_class_control_out_payloads(empty_request),
        Some(expected_empty_payloads.as_slice())
    );
}

#[test]
fn class_control_out_rejects_short_data_packets() {
    let mut device = enumerable_device();
    let request = SetupPacket::new(0x21, 1, 0, 0, 12);
    device
        .configure_class_control_out(request)
        .expect("class OUT request is valid");
    assert_eq!(
        send_setup(&mut device, 0, request),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fits")),
        Ok(None)
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, vec![1; 7])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    let no_completed_payloads = Vec::new();
    assert_eq!(
        device.received_class_control_out_payloads(request),
        Some(no_completed_payloads.as_slice())
    );
}

#[test]
fn class_control_out_rejects_bad_requests_and_payload_lengths() {
    let address = Address::new(0).expect("default address fits");
    let request = SetupPacket::new(0x21, 1, 0, 0, 4);
    let mut host = FullSpeedHost::new();
    let mut bus = ScriptedBus::default();
    assert_eq!(
        host.class_control_out(
            &mut bus,
            address,
            SetupPacket::new(0xA1, 1, 0, 0, 4),
            &[1; 4],
            8
        ),
        Err(ControlRequestError::InvalidRequest)
    );
    assert_eq!(
        host.class_control_out(&mut bus, address, request, &[1; 3], 8),
        Err(ControlRequestError::PayloadLengthMismatch {
            requested: 4,
            actual: 3
        })
    );
    assert_eq!(
        host.class_control_out(&mut bus, address, request, &[1; 4], 7),
        Err(ControlRequestError::InvalidMaximumPacketSize(7))
    );
    assert!(bus.packets.is_empty());

    bus.fail();
    assert_eq!(
        host.class_control_out(&mut bus, address, request, &[1; 4], 8),
        Err(ControlRequestError::Bus(ScriptedBusError))
    );
    let mut failed_out_data_bus = ScriptedBus::default();
    failed_out_data_bus.setup_acknowledged();
    failed_out_data_bus.respond(None);
    failed_out_data_bus.fail();
    assert_eq!(
        host.class_control_out(&mut failed_out_data_bus, address, request, &[1; 4], 8),
        Err(ControlRequestError::Bus(ScriptedBusError))
    );
    let mut failed_status_bus = ScriptedBus::default();
    failed_status_bus.setup_acknowledged();
    failed_status_bus.respond(None);
    failed_status_bus.respond(Some(UsbPacket::handshake(HandshakePid::Ack)));
    failed_status_bus.fail();
    assert_eq!(
        host.class_control_out(&mut failed_status_bus, address, request, &[1; 4], 8),
        Err(ControlRequestError::Bus(ScriptedBusError))
    );
    let mut stalled_data_bus = ScriptedBus::default();
    stalled_data_bus.setup_acknowledged();
    stalled_data_bus.respond(None);
    stalled_data_bus.respond(Some(UsbPacket::handshake(HandshakePid::Nak)));
    assert_eq!(
        host.class_control_out(&mut stalled_data_bus, address, request, &[1; 4], 8),
        Err(ControlRequestError::UnexpectedResponse(
            HostTransactionResponse::Nak
        ))
    );

    let mut device = enumerable_device();
    assert_eq!(
        device.configure_class_control_out(SetupPacket::new(0x80, 1, 0, 0, 4)),
        Err(DeviceError::InvalidClassControlRequest)
    );
    device
        .configure_class_control_out(request)
        .expect("class OUT request is valid");
    assert_eq!(
        send_setup(&mut device, 0, request),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fits")),
        Ok(None)
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, vec![1; 8])),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );

    let mut unconfigured_device = enumerable_device();
    assert_eq!(
        send_setup(
            &mut unconfigured_device,
            0,
            SetupPacket::new(0x21, 2, 0, 0, 4)
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        unconfigured_device
            .handle_packet(&UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit")),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
}

#[test]
fn class_control_in_configuration_rejects_invalid_types_and_unconfigured_requests_stall() {
    let mut device = enumerable_device();
    for invalid in [
        SetupPacket::new(0x80, 1, 0, 0, 8),
        SetupPacket::new(0x41, 1, 0, 0, 8),
        SetupPacket::new(0xC0, 1, 0, 0, 0),
    ] {
        assert_eq!(
            device.configure_class_control_in(invalid, Vec::new()),
            Err(DeviceError::InvalidClassControlRequest)
        );
    }

    let request = SetupPacket::new(0xA1, 0x42, 0, 1, 8);
    assert_eq!(
        send_setup(&mut device, 0, request),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
}

#[test]
fn unsupported_control_requests_ack_setup_then_stall_data_stage() {
    let mut device = enumerable_device();
    device
        .configure_endpoint(
            Endpoint::new(1).expect("endpoint fits"),
            EndpointDirection::Out,
            64,
        )
        .expect("non-control endpoint is valid");
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x80, 6, 0x0300, 0, 32)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x40, 0x7f, 0, 0, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0, 5, 3, 0, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
}

#[test]
fn malformed_control_status_out_packets_are_rejected() {
    let mut bad_pid_device = enumerable_device();
    assert_eq!(
        send_setup(
            &mut bad_pid_device,
            0,
            SetupPacket::new(0x80, 6, 0x0100, 0, 8)
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        bad_pid_device.handle_packet(&input),
        Ok(Some(UsbPacket::data(
            DataPid::Data1,
            device_descriptor()[..8].to_vec()
        )))
    );
    assert_eq!(
        bad_pid_device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    let output = UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fields fit");
    assert_eq!(bad_pid_device.handle_packet(&output), Ok(None));
    assert_eq!(
        bad_pid_device.handle_packet(&UsbPacket::data(DataPid::Data0, Vec::new())),
        Err(DeviceError::InvalidControlStatusPid(DataPid::Data0))
    );

    let mut bad_length_device = enumerable_device();
    assert_eq!(
        send_setup(
            &mut bad_length_device,
            0,
            SetupPacket::new(0x80, 6, 0x0100, 0, 8)
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        bad_length_device.handle_packet(&input),
        Ok(Some(UsbPacket::data(
            DataPid::Data1,
            device_descriptor()[..8].to_vec()
        )))
    );
    assert_eq!(
        bad_length_device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    assert_eq!(bad_length_device.handle_packet(&output), Ok(None));
    assert_eq!(
        bad_length_device.handle_packet(&UsbPacket::data(DataPid::Data1, vec![1])),
        Err(DeviceError::InvalidControlStatusLength(1))
    );
}

#[test]
fn zero_length_descriptor_request_uses_status_in_without_a_data_stage() {
    let mut device = enumerable_device();
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x80, 6, 0x0100, 0, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let endpoint = Endpoint::new(0).expect("control endpoint fits");
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(DataPid::Data1, Vec::new())))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
    device
        .queue_in_payload(endpoint, vec![0x5a])
        .expect("control endpoint payload fits");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(DataPid::Data0, vec![0x5a])))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Ok(None)
    );
}

#[test]
fn control_endpoint_stalls_out_data_during_an_in_data_stage() {
    let mut device = enumerable_device();
    assert_eq!(
        send_setup(&mut device, 0, SetupPacket::new(0x80, 6, 0x0100, 0, 8)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let output = UsbPacket::token(TokenPid::Out, 0, 0).expect("OUT token fields fit");
    assert_eq!(device.handle_packet(&output), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::data(
            DataPid::Data1,
            device_descriptor()[..8].to_vec()
        )))
    );
}

#[test]
fn invalid_standard_address_and_configuration_requests_stall() {
    let mut address_device = enumerable_device();
    assert_eq!(
        send_setup(&mut address_device, 0, SetupPacket::new(0, 5, 128, 0, 0)),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    let input = UsbPacket::token(TokenPid::In, 0, 0).expect("IN token fields fit");
    assert_eq!(
        address_device.handle_packet(&input),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );

    let mut configuration_device = enumerable_device();
    assert_eq!(
        send_setup(
            &mut configuration_device,
            0,
            SetupPacket::new(0, 9, 2, 0, 0)
        ),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
    assert_eq!(
        configuration_device.handle_packet(&input),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
}

#[test]
fn device_stalls_setup_when_control_out_endpoint_is_missing() {
    let mut device = FullSpeedDevice::new(Address::new(0).expect("address fits"));
    let setup = UsbPacket::token(TokenPid::Setup, 0, 0).expect("SETUP token fields fit");
    assert_eq!(device.handle_packet(&setup), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(
            DataPid::Data0,
            SetupPacket::new(0x80, 6, 0x0100, 0, 8).to_bytes().to_vec()
        )),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
}

#[test]
fn descriptor_configuration_rejects_missing_endpoint_zero_and_malformed_bytes() {
    let mut device = FullSpeedDevice::new(Address::new(0).expect("address fits"));
    assert_eq!(
        device.configure_descriptors(device_descriptor(), configuration_descriptor()),
        Err(DeviceError::EndpointNotConfigured {
            endpoint: Endpoint::new(0).expect("endpoint fits"),
            direction: EndpointDirection::Out,
        })
    );
    let control_endpoint = Endpoint::new(0).expect("control endpoint fits");
    device
        .configure_endpoint(control_endpoint, EndpointDirection::Out, 8)
        .expect("OUT control endpoint is valid");
    assert_eq!(
        device.configure_descriptors(device_descriptor(), configuration_descriptor()),
        Err(DeviceError::EndpointNotConfigured {
            endpoint: control_endpoint,
            direction: EndpointDirection::In,
        })
    );
    device
        .configure_endpoint(control_endpoint, EndpointDirection::In, 8)
        .expect("IN control endpoint is valid");

    let mut invalid_device_header = device_descriptor();
    invalid_device_header[0] = 17;
    assert_eq!(
        device.configure_descriptors(invalid_device_header, configuration_descriptor()),
        Err(DeviceError::InvalidDeviceDescriptor)
    );
    let mut invalid_device_descriptor = device_descriptor();
    invalid_device_descriptor[7] = 16;
    assert_eq!(
        device.configure_descriptors(invalid_device_descriptor, configuration_descriptor()),
        Err(DeviceError::InvalidDeviceDescriptor)
    );
    let mut invalid_configuration = configuration_descriptor();
    invalid_configuration[2] = 31;
    assert_eq!(
        device.configure_descriptors(device_descriptor(), invalid_configuration),
        Err(DeviceError::InvalidConfigurationDescriptor)
    );
    let mut mismatched_count = device_descriptor();
    mismatched_count[17] = 2;
    assert_eq!(
        device.configure_configuration_descriptors(
            mismatched_count,
            vec![configuration_descriptor()],
        ),
        Err(DeviceError::InvalidDeviceDescriptor),
        "descriptor count must match the device descriptor"
    );
    assert_eq!(
        device.configure_descriptors(device_descriptor(), configuration_descriptor()),
        Ok(())
    );
}

#[test]
fn configuration_descriptors_reject_duplicate_configuration_values() {
    let first = vec![9, 2, 9, 0, 0, 1, 0, 0x80, 50];
    let duplicate = vec![9, 2, 9, 0, 0, 1, 0, 0x80, 25];
    let mut descriptor = device_descriptor();
    descriptor[17] = 2;
    let mut device = enumerable_device();

    assert_eq!(
        device.configure_configuration_descriptors(descriptor, vec![first, duplicate]),
        Err(DeviceError::InvalidConfigurationDescriptor),
        "configuration values must be unique"
    );
}

#[test]
fn device_ignores_other_addresses_ping_and_start_of_frame() {
    let mut device = FullSpeedDevice::new(Address::new(7).expect("address fits"));
    let other_address = UsbPacket::token(TokenPid::Out, 8, 0).expect("token fields fit");
    let other_setup = UsbPacket::token(TokenPid::Setup, 8, 1).expect("token fields fit");
    let ping = UsbPacket::token(TokenPid::Ping, 7, 0).expect("PING fields fit");
    let sof = UsbPacket::sof(4).expect("frame number fits");
    assert_eq!(device.handle_packet(&other_address), Ok(None));
    assert_eq!(device.handle_packet(&other_setup), Ok(None));
    assert_eq!(device.handle_packet(&ping), Ok(None));
    assert_eq!(device.handle_packet(&sof), Ok(None));
    assert_eq!(device.address().get(), 7);
    device.assign_address(Address::new(9).expect("address fits"));
    assert_eq!(device.address().get(), 9);
}

#[test]
fn device_stalls_unconfigured_endpoints_and_reports_invalid_packet_order() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(3).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    let input = UsbPacket::token(TokenPid::In, 7, 3).expect("token fields fit");
    assert_eq!(
        device.handle_packet(&input),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    let output = UsbPacket::token(TokenPid::Out, 7, 3).expect("token fields fit");
    assert_eq!(device.handle_packet(&output), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, Vec::new())),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, Vec::new())),
        Err(DeviceError::UnexpectedPacketSequence)
    );
    assert_eq!(
        device.handle_packet(&UsbPacket::handshake(HandshakePid::Ack)),
        Err(DeviceError::UnexpectedPacketSequence)
    );
    assert_eq!(
        device.queue_in_payload(endpoint, vec![1]),
        Err(DeviceError::EndpointNotConfigured {
            endpoint,
            direction: EndpointDirection::In,
        })
    );
    assert_eq!(
        device.set_endpoint_halted(endpoint, EndpointDirection::Out, true),
        Err(DeviceError::EndpointNotConfigured {
            endpoint,
            direction: EndpointDirection::Out,
        })
    );
}

#[test]
fn device_rejects_invalid_endpoint_configuration_and_duplicate_endpoints() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    assert_eq!(
        device.configure_endpoint(endpoint, EndpointDirection::Out, 0),
        Err(DeviceError::Endpoint(
            EndpointError::InvalidMaximumPacketSize(0)
        ))
    );
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 64)
        .expect("endpoint configuration is valid");
    assert_eq!(
        device.configure_endpoint(endpoint, EndpointDirection::Out, 64),
        Err(DeviceError::EndpointAlreadyConfigured {
            endpoint,
            direction: EndpointDirection::Out,
        })
    );
}

#[test]
fn device_stalls_a_halted_endpoint_until_it_is_unhalted() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 64)
        .expect("endpoint configuration is valid");
    device
        .set_endpoint_halted(endpoint, EndpointDirection::Out, true)
        .expect("OUT endpoint is configured");
    let token = UsbPacket::token(TokenPid::Out, 7, 1).expect("token fields fit");
    let data = UsbPacket::data(DataPid::Data0, vec![0x55]);
    assert_eq!(device.handle_packet(&token), Ok(None));
    assert_eq!(
        device.handle_packet(&data),
        Ok(Some(UsbPacket::handshake(HandshakePid::Stall)))
    );

    device
        .set_endpoint_halted(endpoint, EndpointDirection::Out, false)
        .expect("OUT endpoint is configured");
    assert_eq!(device.handle_packet(&token), Ok(None));
    assert_eq!(
        device.handle_packet(&data),
        Ok(Some(UsbPacket::handshake(HandshakePid::Ack)))
    );
}

#[test]
fn device_rejects_invalid_setup_target_and_setup_data_toggle() {
    let mut device = FullSpeedDevice::new(Address::new(7).expect("address fits"));
    let invalid_target = UsbPacket::token(TokenPid::Setup, 7, 1).expect("token fields fit");
    assert_eq!(
        device.handle_packet(&invalid_target),
        Err(DeviceError::SetupEndpointNotZero(
            Endpoint::new(1).expect("endpoint fits")
        ))
    );
    let setup = UsbPacket::token(TokenPid::Setup, 7, 0).expect("token fields fit");
    assert_eq!(device.handle_packet(&setup), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data1, Vec::new())),
        Err(DeviceError::InvalidSetupDataPid(DataPid::Data1))
    );
    assert_eq!(device.handle_packet(&setup), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, Vec::new())),
        Err(DeviceError::SetupPacket(SetupPacketError::InvalidLength(0)))
    );
}

#[test]
fn device_propagates_endpoint_payload_errors_without_acknowledging() {
    let address = Address::new(7).expect("address fits");
    let endpoint = Endpoint::new(1).expect("endpoint fits");
    let mut device = FullSpeedDevice::new(address);
    device
        .configure_endpoint(endpoint, EndpointDirection::Out, 1)
        .expect("endpoint configuration is valid");
    let output = UsbPacket::token(TokenPid::Out, 7, 1).expect("token fields fit");
    assert_eq!(device.handle_packet(&output), Ok(None));
    assert_eq!(
        device.handle_packet(&UsbPacket::data(DataPid::Data0, vec![1, 2])),
        Err(DeviceError::Endpoint(EndpointError::PayloadTooLarge {
            length: 2,
            maximum: 1,
        }))
    );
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
fn full_speed_packet_types_round_trip_through_the_public_decoder() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 0).expect("OUT token fields fit"),
        UsbPacket::token(TokenPid::In, 127, 15).expect("IN token fields fit"),
        UsbPacket::token(TokenPid::Setup, 1, 2).expect("SETUP token fields fit"),
        UsbPacket::sof(0x123).expect("frame number fits"),
        UsbPacket::data(DataPid::Data0, vec![0xFF; 4]),
        UsbPacket::data(DataPid::Data1, b"payload".to_vec()),
        UsbPacket::handshake(HandshakePid::Ack),
        UsbPacket::handshake(HandshakePid::Nak),
        UsbPacket::handshake(HandshakePid::Stall),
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
fn full_speed_clock_samples_decode_cycle_expanded_packets() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 0).expect("OUT token fields fit"),
        UsbPacket::sof(0x123).expect("frame number fits"),
        UsbPacket::data(DataPid::Data1, vec![0xFF; 4]),
        UsbPacket::handshake(HandshakePid::Ack),
    ];
    for packet in packets {
        let mut samples = vec![LineState::J; FULL_SPEED_CLOCKS_PER_BIT];
        for state in packet.full_speed_line_states() {
            samples.extend([state; FULL_SPEED_CLOCKS_PER_BIT]);
        }
        samples.extend([LineState::J; FULL_SPEED_CLOCKS_PER_BIT * 2]);
        assert_eq!(
            UsbPacket::decode_full_speed_clock_samples(&samples),
            Ok(packet),
            "clock samples must decode the packet at the bit-cell centers"
        );
    }
}

#[test]
fn low_speed_clock_samples_decode_cycle_expanded_packets() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 1).expect("OUT token fields fit"),
        UsbPacket::data(DataPid::Data0, vec![0xA5; 2]),
        UsbPacket::handshake(HandshakePid::Ack),
    ];
    for packet in packets {
        let mut samples = vec![LineState::J; LOW_SPEED_CLOCKS_PER_BIT];
        for state in packet.low_speed_line_states() {
            samples.extend([state; LOW_SPEED_CLOCKS_PER_BIT]);
        }
        samples.extend([LineState::J; LOW_SPEED_CLOCKS_PER_BIT * 2]);
        assert_eq!(
            UsbPacket::decode_low_speed_clock_samples(&samples),
            Ok(packet),
            "Low-Speed clock samples must decode at bit-cell centers"
        );
    }
}

#[test]
fn low_speed_clock_sample_decoder_rejects_missing_start_or_eop() {
    use protocol_emulator::usb::PacketError;

    assert_eq!(
        UsbPacket::decode_low_speed_clock_samples(&[LineState::J; LOW_SPEED_CLOCKS_PER_BIT * 2]),
        Err(PacketError::InvalidFraming),
        "idle samples without a sync transition must be rejected"
    );

    let packet = UsbPacket::handshake(HandshakePid::Ack);
    let mut samples = Vec::new();
    for state in packet.low_speed_line_states() {
        samples.extend([state; LOW_SPEED_CLOCKS_PER_BIT]);
    }
    samples.truncate(samples.len() - LOW_SPEED_CLOCKS_PER_BIT);
    assert_eq!(
        UsbPacket::decode_low_speed_clock_samples(&samples),
        Err(PacketError::InvalidFraming),
        "a packet without its final EOP J slot must be rejected"
    );
}

#[test]
fn full_speed_clock_sample_decoder_rejects_missing_start_or_eop() {
    use protocol_emulator::usb::PacketError;

    assert_eq!(
        UsbPacket::decode_full_speed_clock_samples(&[LineState::J; 16]),
        Err(PacketError::InvalidFraming),
        "idle samples without a sync transition must be rejected"
    );

    let packet = UsbPacket::handshake(HandshakePid::Ack);
    let mut samples = Vec::new();
    for state in packet.full_speed_line_states() {
        samples.extend([state; FULL_SPEED_CLOCKS_PER_BIT]);
    }
    samples.truncate(samples.len() - FULL_SPEED_CLOCKS_PER_BIT);
    assert_eq!(
        UsbPacket::decode_full_speed_clock_samples(&samples),
        Err(PacketError::InvalidFraming),
        "a packet without its final EOP J slot must be rejected"
    );
}

#[test]
fn full_speed_decoder_rejects_high_speed_only_pids() {
    let packets = [
        (
            UsbPacket::token(TokenPid::Ping, 7, 0).expect("PING fields fit"),
            0b0100,
        ),
        (UsbPacket::data(DataPid::Data2, vec![0xA5]), 0b0111),
        (UsbPacket::data(DataPid::Mdata, vec![0x5A]), 0b1111),
        (UsbPacket::handshake(HandshakePid::Nyet), 0b0110),
    ];
    for (packet, pid) in packets {
        assert_eq!(
            UsbPacket::decode_full_speed_line_states(&packet.full_speed_line_states()),
            Err(protocol_emulator::usb::PacketError::UnsupportedPid(pid)),
            "Full-Speed must reject High-Speed-only PID 0x{pid:X}"
        );
    }
}

#[test]
fn high_speed_packets_round_trip_with_32_bit_sync_and_eight_bit_eop() {
    let packets = [
        UsbPacket::token(TokenPid::Out, 7, 0).expect("OUT token fields fit"),
        UsbPacket::token(TokenPid::In, 127, 15).expect("IN token fields fit"),
        UsbPacket::token(TokenPid::Setup, 1, 2).expect("SETUP token fields fit"),
        UsbPacket::token(TokenPid::Ping, 7, 0).expect("PING fields fit"),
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
        let waveform = packet.high_speed_line_states();
        assert_eq!(
            UsbPacket::decode_high_speed_line_states(&waveform),
            Ok(packet),
            "High-Speed packet must decode to its original fields"
        );
    }

    let ack = UsbPacket::handshake(HandshakePid::Ack).high_speed_line_states();
    assert_eq!(
        ack.len(),
        50,
        "ACK has idle, 32-bit SYNC, PID and 9 EOP states"
    );
    assert_eq!(ack[1], LineState::K, "SYNC starts with a J-to-K transition");
    assert!(ack[1..32].windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!(ack[31], LineState::K);
    assert_eq!(ack[32], LineState::K, "the final SYNC bit holds the line");
    assert!(
        ack[ack.len() - 9..ack.len() - 1]
            .iter()
            .all(|state| *state == LineState::Se0)
    );
    assert_eq!(ack.last(), Some(&LineState::J));
}

#[test]
fn high_speed_decoder_rejects_invalid_sync_and_eop() {
    let packet = UsbPacket::handshake(HandshakePid::Ack);
    let mut invalid_sync = packet.high_speed_line_states();
    invalid_sync[1] = LineState::J;
    assert_eq!(
        UsbPacket::decode_high_speed_line_states(&invalid_sync),
        Err(protocol_emulator::usb::PacketError::InvalidSync)
    );

    let mut invalid_eop = packet.high_speed_line_states();
    let eop_start = invalid_eop.len() - 9;
    invalid_eop[eop_start] = LineState::K;
    assert_eq!(
        UsbPacket::decode_high_speed_line_states(&invalid_eop),
        Err(protocol_emulator::usb::PacketError::InvalidFraming)
    );

    let mut missing_eop_j = packet.high_speed_line_states();
    *missing_eop_j.last_mut().expect("packet has trailing J") = LineState::Se0;
    assert_eq!(
        UsbPacket::decode_high_speed_line_states(&missing_eop_j),
        Err(protocol_emulator::usb::PacketError::InvalidFraming)
    );
}

fn receive_clock_slots(
    receiver: &mut FullSpeedReceiver,
    slots: &[LineState],
) -> Result<Vec<UsbPacket>, FullSpeedReceiveError> {
    let mut packets = Vec::new();
    for &slot in slots {
        for _ in 0..FULL_SPEED_CLOCKS_PER_BIT {
            if let Some(packet) = receiver.push_sample(slot)? {
                packets.push(packet);
            }
        }
    }
    Ok(packets)
}

#[test]
fn full_speed_decoders_enforce_the_1023_byte_data_limit_without_limiting_high_speed() {
    for pid in [DataPid::Data0, DataPid::Data1] {
        for length in [1023, 1024] {
            let packet = UsbPacket::data(pid, vec![0xff; length]);
            let slots = packet.full_speed_line_states();
            let samples: Vec<_> = slots
                .iter()
                .flat_map(|&state| std::iter::repeat_n(state, FULL_SPEED_CLOCKS_PER_BIT))
                .collect();
            let expected = if length == 1023 {
                Ok(packet.clone())
            } else {
                Err(protocol_emulator::usb::PacketError::PayloadTooLarge {
                    length,
                    maximum: 1023,
                })
            };
            assert_eq!(
                UsbPacket::decode_full_speed_line_states(&slots),
                expected,
                "CRC-valid DATA at max+1 must fail the shared Full-Speed decoder"
            );
            assert_eq!(
                UsbPacket::decode_full_speed_clock_samples(&samples),
                expected,
                "clock-sample decoding must enforce the same payload limit"
            );
            assert_eq!(
                UsbPacket::decode_high_speed_line_states(&packet.high_speed_line_states()),
                Ok(packet),
                "the 1024-byte High-Speed limit must remain supported"
            );
        }
    }
}

#[test]
fn full_speed_stream_receiver_handles_arbitrary_batches_and_maximum_payloads() {
    let packets = vec![
        UsbPacket::token(TokenPid::Out, 7, 1).expect("valid OUT"),
        UsbPacket::data(DataPid::Data0, vec![0xff; 1023]),
        UsbPacket::handshake(HandshakePid::Ack),
        UsbPacket::sof(2047).expect("valid SOF"),
        UsbPacket::data(DataPid::Data1, vec![]),
    ];
    let mut samples = vec![LineState::Se0; 23];
    samples.extend([LineState::J; 13]);
    for packet in &packets {
        for state in packet.full_speed_line_states() {
            samples.extend(std::iter::repeat_n(state, FULL_SPEED_CLOCKS_PER_BIT));
        }
        samples.extend([LineState::J; 29]);
    }
    for batch_size in [1, 3, 17, 128] {
        let mut receiver = FullSpeedReceiver::new();
        let mut received = Vec::new();
        for batch in samples.chunks(batch_size) {
            for &sample in batch {
                if let Some(packet) = receiver
                    .push_sample(sample)
                    .expect("valid continuous sample stream")
                {
                    received.push(packet);
                }
            }
        }
        assert_eq!(
            received, packets,
            "batch boundaries must not change packet decoding"
        );
        assert_eq!(receiver.finish(), Ok(()), "all packets have complete EOPs");
    }
}

#[test]
fn full_speed_stream_receiver_reports_crc_and_pid_errors_and_recovers() {
    let mut receiver = FullSpeedReceiver::new();
    let crc5 = receive_clock_slots(&mut receiver, &line_states_from_bytes(&[0xe1, 0x07, 0x60]));
    assert!(
        matches!(
            crc5,
            Err(FullSpeedReceiveError::Packet(
                protocol_emulator::usb::PacketError::Crc5Mismatch { .. }
            ))
        ),
        "bad token CRC5 is rejected"
    );
    let crc16 = receive_clock_slots(&mut receiver, &line_states_from_bytes(&[0xc3, 0, 1, 0]));
    assert!(
        matches!(
            crc16,
            Err(FullSpeedReceiveError::Packet(
                protocol_emulator::usb::PacketError::Crc16Mismatch { .. }
            ))
        ),
        "bad data CRC16 is rejected"
    );
    assert_eq!(
        receive_clock_slots(&mut receiver, &line_states_from_bytes(&[0x02])),
        Err(FullSpeedReceiveError::Packet(
            protocol_emulator::usb::PacketError::InvalidPidComplement(0x02)
        )),
        "bad PID complement is rejected"
    );
    let packet = UsbPacket::handshake(HandshakePid::Ack);
    assert_eq!(
        receive_clock_slots(&mut receiver, &packet.full_speed_line_states()),
        Ok(vec![packet]),
        "an error must not poison later packets"
    );
}

#[test]
fn full_speed_stream_receiver_bounds_unterminated_and_oversized_packets() {
    let mut receiver = FullSpeedReceiver::new();
    assert_eq!(receiver.push_sample(LineState::J), Ok(None));
    let mut overrun = None;
    for _ in 0..100_000 {
        match receiver.push_sample(LineState::K) {
            Ok(None) => {}
            outcome => {
                overrun = Some(outcome);
                break;
            }
        }
    }
    assert_eq!(
        overrun,
        Some(Err(FullSpeedReceiveError::PacketTooLong)),
        "a missing EOP must not grow the capture without bound"
    );
    let oversized = UsbPacket::data(DataPid::Data0, vec![0; 1024]);
    assert_eq!(
        receive_clock_slots(&mut receiver, &oversized.full_speed_line_states()),
        Err(FullSpeedReceiveError::Packet(
            protocol_emulator::usb::PacketError::PayloadTooLarge {
                length: 1024,
                maximum: 1023,
            }
        )),
        "an oversized but CRC-valid DATA packet is rejected"
    );
    assert_eq!(
        receive_clock_slots(&mut receiver, &[LineState::J, LineState::K]),
        Ok(vec![])
    );
    assert_eq!(
        receiver.finish(),
        Err(FullSpeedReceiveError::Packet(
            protocol_emulator::usb::PacketError::InvalidFraming
        )),
        "a truncated finite capture reports its missing EOP"
    );
    assert_eq!(
        receiver.finish(),
        Ok(()),
        "finish resets the partial capture"
    );
    receive_clock_slots(&mut receiver, &[LineState::J, LineState::K])
        .expect("partial capture starts");
    receiver.reset();
    assert_eq!(
        receiver.finish(),
        Ok(()),
        "explicit external reset discards a partial packet"
    );
}

#[test]
fn full_speed_stream_receiver_rejects_bad_stuffing_and_eop() {
    let mut receiver = FullSpeedReceiver::new();
    let mut bad_stuff = UsbPacket::data(DataPid::Data0, vec![0xff; 4]).full_speed_line_states();
    let index = stuffed_zero_index(&bad_stuff).expect("all-one data contains stuffing");
    bad_stuff[index] = bad_stuff[index - 1];
    assert_eq!(
        receive_clock_slots(&mut receiver, &bad_stuff),
        Err(FullSpeedReceiveError::Packet(
            protocol_emulator::usb::PacketError::InvalidStuffedBit
        )),
        "stuffing errors propagate through streaming receive"
    );
    let mut bad_eop = UsbPacket::handshake(HandshakePid::Ack).full_speed_line_states();
    bad_eop.remove(bad_eop.len() - 2);
    assert_eq!(
        receive_clock_slots(&mut receiver, &bad_eop),
        Err(FullSpeedReceiveError::Packet(
            protocol_emulator::usb::PacketError::InvalidFraming
        )),
        "a single SE0 slot is not a valid EOP"
    );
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
