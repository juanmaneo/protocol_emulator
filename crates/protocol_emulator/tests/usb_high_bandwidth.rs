// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Exercises variable high-bandwidth isochronous bursts through public packet APIs.

// Assertions in these integration tests report invariant violations.
#![allow(clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;

use protocol_emulator::usb::high_speed::{
    HighSpeedBulkDevice, HighSpeedDevice, HighSpeedDeviceError, HighSpeedHost,
    HighSpeedIsochronousEndpointError, HighSpeedIsochronousInEndpoint,
    HighSpeedIsochronousOutEndpoint, HighSpeedMicroframe, HighSpeedPeriodicTransferError,
};
use protocol_emulator::usb::{
    Address, DataPid, Endpoint, HandshakePid, HostTransactionResponse, LineState, PacketError,
    TokenPid, UsbPacket, UsbPacketBus,
};

#[derive(Debug, thiserror::Error)]
enum WireError {
    #[error(transparent)]
    Packet(#[from] PacketError),
    #[error(transparent)]
    Device(#[from] HighSpeedDeviceError),
    #[error("injected transport failure")]
    Injected,
    #[error("scripted peer exhausted")]
    Exhausted,
}

struct WireBus {
    device: HighSpeedDevice,
    sent: Vec<UsbPacket>,
    received: Vec<UsbPacket>,
    scripted: Option<VecDeque<Option<UsbPacket>>>,
    fail_next: bool,
    corrupt_next_response: bool,
}

fn corrupt_last_body_bit(states: &mut [LineState]) {
    let index = states.len() - 10;
    states[index] = match states[index] {
        LineState::J => LineState::K,
        LineState::K => LineState::J,
        LineState::Se0 => panic!("body bit must be differential"),
    };
}

impl UsbPacketBus for WireBus {
    type Error = WireError;

    fn set_high_speed_microframe(&mut self, ordinal: u64) {
        self.device.set_high_speed_microframe(ordinal);
    }

    fn exchange(&mut self, packet: &UsbPacket) -> Result<Option<UsbPacket>, Self::Error> {
        self.sent.push(packet.clone());
        if self.fail_next {
            self.fail_next = false;
            return Err(WireError::Injected);
        }
        if let Some(script) = &mut self.scripted {
            return script.pop_front().ok_or(WireError::Exhausted);
        }
        let decoded = UsbPacket::decode_high_speed_line_states(&packet.high_speed_line_states())?;
        let Some(response) = self.device.handle_packet(&decoded)? else {
            return Ok(None);
        };
        let mut states = response.high_speed_line_states();
        if self.corrupt_next_response {
            self.corrupt_next_response = false;
            corrupt_last_body_bit(&mut states);
        }
        let received = UsbPacket::decode_high_speed_line_states(&states)?;
        self.received.push(received.clone());
        Ok(Some(received))
    }

    fn bus_reset(&mut self) -> Result<(), Self::Error> {
        self.device.bus_reset()?;
        Ok(())
    }
}

fn configuration(input: bool, transactions: u8, transfer_type: u8, interval: u8) -> Vec<u8> {
    let size = 8 | (u16::from(transactions - 1) << 11);
    let [low, high] = size.to_le_bytes();
    vec![
        9,
        2,
        25,
        0,
        1,
        1,
        0,
        0x80,
        50,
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
        if input { 0x81 } else { 1 },
        transfer_type,
        low,
        high,
        interval,
    ]
}

fn fixture(
    input: bool,
    transactions: u8,
    transfer_type: u8,
    interval: u8,
) -> (HighSpeedHost, WireBus, Address, Endpoint) {
    let mut device = HighSpeedDevice::new(0, 8).expect("bounded device");
    device
        .configure_descriptors(
            [
                18, 1, 0, 2, 0, 0, 0, 64, 0x34, 0x12, 0x78, 0x56, 0, 1, 0, 0, 0, 1,
            ],
            configuration(input, transactions, transfer_type, interval),
        )
        .expect("valid periodic descriptors");
    let mut bus = WireBus {
        device,
        sent: Vec::new(),
        received: Vec::new(),
        scripted: None,
        fail_next: false,
        corrupt_next_response: false,
    };
    let mut host = HighSpeedHost::new();
    let address = Address::new(7).expect("valid address");
    let endpoint = Endpoint::new(1).expect("valid endpoint");
    host.enumerate(&mut bus, address)
        .expect("device enumerates through encoded packets");
    bus.sent.clear();
    bus.received.clear();
    (host, bus, address, endpoint)
}

#[test]
fn out_bursts_choose_actual_transaction_count_and_publish_only_complete_data() {
    let (mut host, mut bus, address, endpoint) = fixture(false, 3, 1, 1);
    for (ordinal, length) in (0_u64..).zip([0, 8, 9, 16, 17, 24]) {
        let payload = vec![0xa5; length];
        let count = length.div_ceil(8).max(1);
        let frame = HighSpeedMicroframe::new(ordinal);
        let responses = host
            .send_isochronous_out_burst(&mut bus, address, endpoint, frame, &payload)
            .expect("burst succeeds")
            .expect("burst is due");
        assert_eq!(
            responses,
            vec![HostTransactionResponse::IsochronousOut; count],
            "each transaction completes without a handshake"
        );
        let pids: &[DataPid] = match count {
            1 => &[DataPid::Data0],
            2 => &[DataPid::Mdata, DataPid::Data1],
            _ => &[DataPid::Mdata, DataPid::Mdata, DataPid::Data2],
        };
        assert_eq!(
            bus.sent.len(),
            count * 2,
            "only OUT tokens and DATA packets are sent"
        );
        assert_eq!(
            bus.device
                .pop_received_payload(1)
                .expect("configured endpoint"),
            None,
            "even terminal DATA remains staged until a microframe boundary"
        );
        bus.set_high_speed_microframe(ordinal + 1);
        for (index, &pid) in pids.iter().enumerate() {
            let start = index * 8;
            let end = (start + 8).min(length);
            assert_eq!(
                bus.sent[index * 2 + 1],
                UsbPacket::data(pid, payload[start..end].to_vec()),
                "actual count determines terminal PID"
            );
            assert_eq!(
                bus.device
                    .pop_received_payload(1)
                    .expect("configured endpoint"),
                Some(payload[start..end].to_vec()),
                "complete burst payloads retain order"
            );
        }
        assert!(
            host.send_isochronous_out_burst(&mut bus, address, endpoint, frame, &[1])
                .expect("repeat is suppressed")
                .is_none(),
            "one burst consumes this microframe even below descriptor capacity"
        );
        assert!(
            host.send_isochronous_out(&mut bus, address, endpoint, frame, vec![1])
                .expect("legacy transaction suppressed")
                .is_none(),
            "single-transaction API cannot extend a terminal burst"
        );
        bus.sent.clear();
    }
}

#[test]
fn out_burst_validation_does_not_consume_a_service_opportunity() {
    let (mut host, mut bus, address, endpoint) = fixture(false, 3, 1, 1);
    let frame = HighSpeedMicroframe::new(10);
    assert!(
        matches!(
            host.send_isochronous_out_burst(&mut bus, address, endpoint, frame, &[0; 25]),
            Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
                length: 25,
                maximum: 24
            })
        ),
        "total microframe capacity is enforced"
    );
    let absent = Endpoint::new(2).expect("valid absent endpoint");
    assert!(
        matches!(
            host.send_isochronous_out_burst(&mut bus, address, absent, frame, &[]),
            Err(HighSpeedPeriodicTransferError::EndpointNotActive { .. })
        ),
        "inactive endpoint is rejected"
    );
    assert!(
        bus.sent.is_empty(),
        "validation errors must precede bus traffic"
    );
    host.send_isochronous_out_burst(&mut bus, address, endpoint, frame, &[])
        .expect("valid same-time request succeeds");
    assert!(
        matches!(
            host.send_isochronous_out_burst(
                &mut bus,
                address,
                endpoint,
                HighSpeedMicroframe::new(9),
                &[]
            ),
            Err(HighSpeedPeriodicTransferError::NonMonotonicMicroframe {
                previous: 10,
                current: 9
            })
        ),
        "regressing time is rejected"
    );
    let (mut interrupt_host, mut interrupt_bus, interrupt_address, interrupt_endpoint) =
        fixture(false, 1, 3, 1);
    assert!(
        matches!(
            interrupt_host.send_isochronous_out_burst(
                &mut interrupt_bus,
                interrupt_address,
                interrupt_endpoint,
                frame,
                &[]
            ),
            Err(HighSpeedPeriodicTransferError::NotIsochronousEndpoint { .. })
        ),
        "interrupt endpoint cannot be used for isochronous bursts"
    );
}

#[test]
fn out_burst_interval_and_transport_failures_never_trigger_retries() {
    let (mut host, mut bus, address, endpoint) = fixture(false, 1, 1, 3);
    bus.fail_next = true;
    assert!(
        matches!(
            host.send_isochronous_out_burst(
                &mut bus,
                address,
                endpoint,
                HighSpeedMicroframe::new(10),
                &[1]
            ),
            Err(HighSpeedPeriodicTransferError::Bus(WireError::Injected))
        ),
        "transport error is propagated"
    );
    for ordinal in [10, 11, 13] {
        assert!(
            host.send_isochronous_out_burst(
                &mut bus,
                address,
                endpoint,
                HighSpeedMicroframe::new(ordinal),
                &[1]
            )
            .expect("suppressed opportunity")
            .is_none(),
            "failed isochronous burst is not retried"
        );
    }
    assert_eq!(
        bus.sent.len(),
        1,
        "failure caused exactly one attempted token"
    );
    assert!(
        host.send_isochronous_out_burst(
            &mut bus,
            address,
            endpoint,
            HighSpeedMicroframe::new(14),
            &[1]
        )
        .expect("next interval succeeds")
        .is_some()
    );
}

#[test]
fn out_bursts_stop_at_unexpected_token_or_data_responses() {
    let (mut host, mut bus, address, endpoint) = fixture(false, 3, 1, 1);
    for (ordinal, preceding_packets) in (0_u64..).zip(0..6) {
        let mut responses = VecDeque::from(vec![None; preceding_packets]);
        responses.push_back(Some(UsbPacket::handshake(HandshakePid::Ack)));
        bus.scripted = Some(responses);
        let frame = HighSpeedMicroframe::new(ordinal);
        let outcomes = host
            .send_isochronous_out_burst(&mut bus, address, endpoint, frame, &[0; 24])
            .expect("unexpected responses are reported without retry")
            .expect("burst is due");
        assert_eq!(
            outcomes.last(),
            Some(&HostTransactionResponse::Unexpected(UsbPacket::handshake(
                HandshakePid::Ack
            ))),
            "isochronous transfers must not accept an ACK"
        );
        assert_eq!(
            bus.sent.len(),
            preceding_packets + 1,
            "no further token or data may follow an unexpected response"
        );
        assert!(
            host.send_isochronous_out_burst(&mut bus, address, endpoint, frame, &[0; 24])
                .expect("no same-microframe retry")
                .is_none(),
            "the entire service opportunity is consumed"
        );
        bus.sent.clear();
    }
}

#[test]
fn out_transport_failures_consume_partial_burst_and_legacy_opportunities() {
    let (mut host, mut bus, address, endpoint) = fixture(false, 3, 1, 1);
    bus.scripted = Some(VecDeque::from([None, None, None]));
    let burst_frame = HighSpeedMicroframe::new(0);
    assert!(
        matches!(
            host.send_isochronous_out_burst(&mut bus, address, endpoint, burst_frame, &[0; 24]),
            Err(HighSpeedPeriodicTransferError::Bus(WireError::Exhausted))
        ),
        "a failure during the second DATA packet propagates"
    );
    assert_eq!(bus.sent.len(), 4, "no third transaction is attempted");
    assert!(
        host.send_isochronous_out_burst(&mut bus, address, endpoint, burst_frame, &[0; 24])
            .expect("failed burst is not retried")
            .is_none()
    );
    bus.scripted = None;
    let legacy_frame = HighSpeedMicroframe::new(1);
    host.send_isochronous_out(&mut bus, address, endpoint, legacy_frame, vec![0; 8])
        .expect("legacy first transaction stages MDATA");
    bus.fail_next = true;
    assert!(
        matches!(
            host.send_isochronous_out(&mut bus, address, endpoint, legacy_frame, vec![0; 8]),
            Err(HighSpeedPeriodicTransferError::Bus(WireError::Injected))
        ),
        "legacy transaction failure propagates"
    );
    assert!(
        host.send_isochronous_out(&mut bus, address, endpoint, legacy_frame, vec![0; 8])
            .expect("legacy failure ends the microframe")
            .is_none()
    );
    assert_eq!(
        bus.device.pop_received_payload(1).expect("OUT endpoint"),
        None,
        "incomplete legacy burst must remain unpublished"
    );
}

#[test]
fn oversized_in_data_ends_initial_and_continuation_opportunities() {
    let (mut host, mut bus, address, endpoint) = fixture(true, 3, 1, 1);
    for ordinal in 0..2 {
        let mut responses = VecDeque::new();
        if ordinal == 1 {
            responses.push_back(Some(UsbPacket::data(DataPid::Data2, vec![0; 8])));
        }
        responses.push_back(Some(UsbPacket::data(DataPid::Data1, vec![0; 9])));
        bus.scripted = Some(responses);
        let frame = HighSpeedMicroframe::new(ordinal);
        if ordinal == 1 {
            assert!(matches!(
                host.poll_isochronous_in(&mut bus, address, endpoint, frame)
                    .expect("full-sized first response is valid"),
                Some(HostTransactionResponse::IsochronousData(_))
            ));
        }
        assert!(
            matches!(
                host.poll_isochronous_in(&mut bus, address, endpoint, frame),
                Err(HighSpeedPeriodicTransferError::PayloadTooLarge {
                    length: 9,
                    maximum: 8
                })
            ),
            "valid PID cannot authorize oversized data"
        );
        assert!(
            host.poll_isochronous_in(&mut bus, address, endpoint, frame)
                .expect("oversized response ends the microframe")
                .is_none()
        );
        assert_eq!(
            bus.sent.len(),
            if ordinal == 0 { 1 } else { 2 },
            "oversized data is neither ACKed nor retried"
        );
        bus.sent.clear();
    }
}

#[test]
fn in_bursts_announce_actual_count_and_end_on_full_size_data0() {
    let (mut host, mut bus, address, endpoint) = fixture(true, 3, 1, 1);
    for count in 1_u8..=3 {
        for value in 0..count {
            bus.device
                .enqueue_in_payload(1, &[value; 8])
                .expect("payload fits");
        }
        let frame = HighSpeedMicroframe::new(u64::from(count));
        for value in 0..count {
            assert!(
                matches!(host.poll_isochronous_in(&mut bus, address, endpoint, frame).expect("IN succeeds"), Some(HostTransactionResponse::IsochronousData(payload)) if payload == vec![value; 8]),
                "announced IN packets are delivered"
            );
            let pid = match count - value {
                3 => DataPid::Data2,
                2 => DataPid::Data1,
                _ => DataPid::Data0,
            };
            assert_eq!(
                bus.received.last(),
                Some(&UsbPacket::data(pid, vec![value; 8])),
                "first PID reflects the actual queued count"
            );
        }
        assert!(
            host.poll_isochronous_in(&mut bus, address, endpoint, frame)
                .expect("terminal DATA0 stops polls")
                .is_none()
        );
        assert_eq!(
            bus.sent.len(),
            usize::from(count),
            "IN traffic contains no host ACKs"
        );
        bus.sent.clear();
    }
}

#[test]
fn in_invalid_sequences_and_silence_end_the_current_microframe() {
    let (mut host, mut bus, address, endpoint) = fixture(true, 2, 1, 1);
    for (ordinal, reply) in (1_u64..).zip([
        None,
        Some(UsbPacket::handshake(HandshakePid::Nak)),
        Some(UsbPacket::data(DataPid::Mdata, vec![0; 8])),
        Some(UsbPacket::data(DataPid::Data2, vec![0; 8])),
    ]) {
        bus.scripted = Some(VecDeque::from([reply]));
        let frame = HighSpeedMicroframe::new(ordinal);
        let outcome = host
            .poll_isochronous_in(&mut bus, address, endpoint, frame)
            .expect("scripted response classified")
            .expect("poll due");
        assert!(
            matches!(
                outcome,
                HostTransactionResponse::NoResponse | HostTransactionResponse::Unexpected(_)
            ),
            "invalid initial response must not deliver payload"
        );
        assert!(
            host.poll_isochronous_in(&mut bus, address, endpoint, frame)
                .expect("no implicit retry")
                .is_none()
        );
    }
    bus.scripted = Some(VecDeque::from([
        Some(UsbPacket::data(DataPid::Data1, vec![1; 8])),
        Some(UsbPacket::data(DataPid::Data1, vec![2; 8])),
    ]));
    let frame = HighSpeedMicroframe::new(5);
    assert!(matches!(
        host.poll_isochronous_in(&mut bus, address, endpoint, frame)
            .expect("first data"),
        Some(HostTransactionResponse::IsochronousData(_))
    ));
    assert!(
        matches!(
            host.poll_isochronous_in(&mut bus, address, endpoint, frame)
                .expect("invalid continuation classified"),
            Some(HostTransactionResponse::Unexpected(_))
        ),
        "duplicate/non-decrementing PID is not delivered"
    );
    assert!(
        host.poll_isochronous_in(&mut bus, address, endpoint, frame)
            .expect("sequence terminated")
            .is_none()
    );
}

#[test]
fn crc_failure_is_propagated_without_ack_or_same_microframe_retry() {
    let (mut host, mut bus, address, endpoint) = fixture(true, 3, 1, 1);
    bus.device
        .enqueue_in_payload(1, &[0; 8])
        .expect("payload fits");
    bus.corrupt_next_response = true;
    let frame = HighSpeedMicroframe::new(100);
    assert!(
        matches!(
            host.poll_isochronous_in(&mut bus, address, endpoint, frame),
            Err(HighSpeedPeriodicTransferError::Bus(WireError::Packet(
                PacketError::Crc16Mismatch { .. }
            )))
        ),
        "wire CRC corruption must reach the caller"
    );
    assert!(
        host.poll_isochronous_in(&mut bus, address, endpoint, frame)
            .expect("failed microframe is consumed")
            .is_none()
    );
    assert_eq!(
        bus.sent.len(),
        1,
        "corrupt isochronous data is neither ACKed nor retried"
    );
    let mut token_states = UsbPacket::token(TokenPid::Out, 7, 1)
        .expect("valid token")
        .high_speed_line_states();
    corrupt_last_body_bit(&mut token_states);
    assert!(
        matches!(
            UsbPacket::decode_high_speed_line_states(&token_states),
            Err(PacketError::Crc5Mismatch { .. })
        ),
        "HS tokens retain CRC5 validation"
    );
}

#[test]
fn extra_out_data_invalidates_every_packet_before_boundary_publication() {
    for maximum in 1..=3 {
        for count in 1..=maximum {
            for extra_pid in [
                DataPid::Data0,
                DataPid::Data1,
                DataPid::Data2,
                DataPid::Mdata,
            ] {
                let mut endpoint =
                    HighSpeedIsochronousOutEndpoint::new_with_transactions(4, 8, maximum)
                        .expect("bounded endpoint");
                endpoint
                    .receive_data_packet(&UsbPacket::data(DataPid::Data0, vec![0xaa]))
                    .expect("previous microframe is valid");
                endpoint.begin_microframe();
                let pids: &[DataPid] = match count {
                    1 => &[DataPid::Data0],
                    2 => &[DataPid::Mdata, DataPid::Data1],
                    _ => &[DataPid::Mdata, DataPid::Mdata, DataPid::Data2],
                };
                for &pid in pids {
                    assert_eq!(
                        endpoint.receive_data_packet(&UsbPacket::data(pid, vec![0xbb])),
                        Ok(true),
                        "valid transaction is staged"
                    );
                }
                assert_eq!(
                    endpoint.buffered_packet_count(),
                    1,
                    "only the earlier closed microframe is observable"
                );
                assert_eq!(endpoint.pop_received_payload(), Some(vec![0xaa]));
                assert_eq!(
                    endpoint.pop_received_payload(),
                    None,
                    "current data must not escape even after its terminal PID"
                );
                assert_eq!(
                    endpoint.receive_data_packet(&UsbPacket::data(extra_pid, vec![0xcc])),
                    Err(HighSpeedIsochronousEndpointError::TooManyTransactions),
                    "every extra DATA PID invalidates the whole current microframe"
                );
                endpoint.begin_microframe();
                assert_eq!(endpoint.buffered_packet_count(), 0);
                assert_eq!(
                    endpoint.pop_received_payload(),
                    None,
                    "the boundary must not publish any packet of an invalidated burst"
                );
                endpoint
                    .receive_data_packet(&UsbPacket::data(DataPid::Data0, vec![0xdd]))
                    .expect("next microframe recovers");
                assert_eq!(endpoint.pop_received_payload(), None);
                endpoint.begin_microframe();
                assert_eq!(
                    endpoint.pop_received_payload(),
                    Some(vec![0xdd]),
                    "a valid following microframe publishes only at its boundary"
                );
            }
        }
    }
}

#[test]
fn encoded_out_transaction_after_terminal_data_invalidates_the_device_microframe() {
    let (mut host, mut bus, address, endpoint) = fixture(false, 3, 1, 1);
    host.send_isochronous_out_burst(
        &mut bus,
        address,
        endpoint,
        HighSpeedMicroframe::new(10),
        &[0xaa],
    )
    .expect("valid one-transaction burst");
    assert_eq!(
        bus.device.pop_received_payload(1).expect("active endpoint"),
        None,
        "terminal DATA0 cannot be consumed before the microframe closes"
    );
    let token = UsbPacket::token(TokenPid::Out, 7, 1).expect("valid OUT token");
    assert_eq!(bus.exchange(&token).expect("extra OUT token"), None);
    assert!(
        matches!(
            bus.exchange(&UsbPacket::data(DataPid::Data0, vec![0xbb])),
            Err(WireError::Device(HighSpeedDeviceError::Bulk(
                protocol_emulator::usb::high_speed::HighSpeedBulkDeviceError::IsochronousEndpoint(
                    HighSpeedIsochronousEndpointError::TooManyTransactions
                )
            )))
        ),
        "encoded extra transaction reaches endpoint validation"
    );
    bus.set_high_speed_microframe(11);
    assert_eq!(
        bus.device.pop_received_payload(1).expect("active endpoint"),
        None,
        "neither original nor extra DATA may be published from the erroneous microframe"
    );
    host.send_isochronous_out_burst(
        &mut bus,
        address,
        endpoint,
        HighSpeedMicroframe::new(11),
        &[0xcc],
    )
    .expect("valid following microframe");
    bus.set_high_speed_microframe(12);
    assert_eq!(
        bus.device.pop_received_payload(1).expect("active endpoint"),
        Some(vec![0xcc]),
        "the next valid closed microframe is delivered"
    );
}

#[test]
fn out_endpoint_discards_invalid_incomplete_and_overflowed_bursts() {
    let mut endpoint =
        HighSpeedIsochronousOutEndpoint::new_with_transactions(2, 8, 3).expect("bounded endpoint");
    assert_eq!(
        endpoint.receive_data_packet(&UsbPacket::data(DataPid::Mdata, vec![1])),
        Ok(true)
    );
    assert_eq!(
        endpoint.pop_received_payload(),
        None,
        "nonterminal data is not yet visible"
    );
    assert_eq!(
        endpoint.receive_data_packet(&UsbPacket::data(DataPid::Data2, vec![2])),
        Err(HighSpeedIsochronousEndpointError::UnsupportedDataPid(
            DataPid::Data2
        )),
        "lost second MDATA is detected"
    );
    assert_eq!(
        endpoint.pop_received_payload(),
        None,
        "invalid burst discards earlier staged data"
    );
    assert_eq!(
        endpoint.receive_data_packet(&UsbPacket::data(DataPid::Data1, vec![3])),
        Err(HighSpeedIsochronousEndpointError::TooManyTransactions),
        "invalid burst cannot be repaired in the same microframe"
    );
    endpoint.begin_microframe();
    endpoint
        .receive_data_packet(&UsbPacket::data(DataPid::Mdata, vec![4]))
        .expect("new burst begins");
    endpoint.begin_microframe();
    assert_eq!(
        endpoint.pop_received_payload(),
        None,
        "new microframe discards an incomplete burst"
    );
    for pid in [DataPid::Mdata, DataPid::Mdata] {
        assert_eq!(
            endpoint.receive_data_packet(&UsbPacket::data(pid, vec![5])),
            Ok(true)
        );
    }
    assert_eq!(
        endpoint.receive_data_packet(&UsbPacket::data(DataPid::Data2, vec![6])),
        Ok(false),
        "three-packet burst cannot fit two slots"
    );
    assert_eq!(
        endpoint.pop_received_payload(),
        None,
        "overflow must not expose a partial burst"
    );
    endpoint.begin_microframe();
    endpoint
        .receive_data_packet(&UsbPacket::data(DataPid::Mdata, vec![7]))
        .expect("stage packet");
    assert!(
        matches!(
            endpoint.receive_data_packet(&UsbPacket::data(DataPid::Data1, vec![0; 9])),
            Err(HighSpeedIsochronousEndpointError::PayloadTooLarge { .. })
        ),
        "oversized continuation rejected"
    );
    assert_eq!(
        endpoint.pop_received_payload(),
        None,
        "oversized continuation discards staged data"
    );
}

#[test]
fn in_endpoint_snapshots_the_burst_and_defers_late_enqueues() {
    let mut endpoint =
        HighSpeedIsochronousInEndpoint::new_with_transactions(4, 8, 3).expect("bounded endpoint");
    endpoint.enqueue_payload(vec![1; 8]).expect("first payload");
    endpoint
        .enqueue_payload(vec![2; 8])
        .expect("second payload");
    assert_eq!(
        endpoint.next_packet(),
        Some(UsbPacket::data(DataPid::Data1, vec![1; 8]))
    );
    endpoint.enqueue_payload(vec![3; 8]).expect("late payload");
    assert_eq!(
        endpoint.next_packet(),
        Some(UsbPacket::data(DataPid::Data0, vec![2; 8]))
    );
    assert_eq!(
        endpoint.next_packet(),
        None,
        "late data cannot alter an announced burst"
    );
    endpoint.begin_microframe();
    assert_eq!(
        endpoint.next_packet(),
        Some(UsbPacket::data(DataPid::Data0, vec![3; 8]))
    );
}

#[test]
fn device_microframe_boundaries_cancel_pending_out_tokens_without_rewinding() {
    let mut device = HighSpeedBulkDevice::new(7).expect("device address");
    device
        .configure_from_configuration_descriptor(&configuration(false, 3, 1, 1), 3)
        .expect("isochronous endpoint");
    let token = UsbPacket::token(TokenPid::Out, 7, 1).expect("OUT token");
    device.begin_microframe(10);
    device.handle_packet(&token).expect("pending OUT");
    device.begin_microframe(11);
    device
        .handle_packet(&UsbPacket::data(DataPid::Data0, vec![1]))
        .expect("unpaired data ignored");
    assert_eq!(
        device.pop_received_payload(1).expect("endpoint"),
        None,
        "token must not leak across a microframe boundary"
    );
    device.handle_packet(&token).expect("fresh OUT token");
    device
        .handle_packet(&UsbPacket::data(DataPid::Data0, vec![2]))
        .expect("single transaction burst");
    device.begin_microframe(11);
    assert_eq!(
        device.pop_received_payload(1).expect("endpoint"),
        None,
        "repeating the current ordinal must not publish a staged burst"
    );
    device.begin_microframe(10);
    device.handle_packet(&token).expect("another OUT token");
    assert!(
        device
            .handle_packet(&UsbPacket::data(DataPid::Data0, vec![3]))
            .is_err(),
        "regressing ordinal must not reopen the completed microframe"
    );
    device.begin_microframe(12);
    assert_eq!(
        device.pop_received_payload(1).expect("endpoint"),
        None,
        "an extra transaction invalidates the earlier terminal DATA0"
    );
}
