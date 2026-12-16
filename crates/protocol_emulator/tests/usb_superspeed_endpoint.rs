// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public non-stream bulk endpoint contracts, independent of link sequence numbers.
#![cfg(test)]
use protocol_emulator::usb::superspeed::endpoint::{
    BulkEndpointConfig as Config, BulkReceiver, BulkSender, EndpointDirection as Dir,
    EndpointError as E,
};
use protocol_emulator::usb::superspeed::link_commands::Gen1HeaderSequenceNumber;
use protocol_emulator::usb::superspeed::packet::{
    DataPayload, HeaderPacket, LinkControl, PacketError,
};
use protocol_emulator::usb::superspeed::port::ReceivedTransfer;
use protocol_emulator::usb::superspeed::transfer::{Gen1Transfer, TransferError};

fn config(direction: Dir, burst: u8) -> Config {
    Config::new(0x54321, 17, 3, direction, burst).expect("valid bulk descriptor")
}
fn control(delayed: bool, deferred: bool) -> LinkControl {
    LinkControl::new(
        Gen1HeaderSequenceNumber::new(7).expect("link sequence"),
        0,
        delayed,
        deferred,
    )
    .expect("link control")
}
fn header(direction: Dir, kind: u8, word1: u32) -> HeaderPacket {
    let mut info = [0; 12];
    info[..4].copy_from_slice(&(u32::from(kind) | (17 << 25)).to_le_bytes());
    info[4..8].copy_from_slice(
        &(word1 | (u32::from(direction == Dir::In) << 7) | (3 << 8)).to_le_bytes(),
    );
    HeaderPacket::new(info, control(false, false))
}
fn ack(direction: Dir, seq: u8, buffers: u8, retry: bool) -> HeaderPacket {
    header(
        direction,
        4,
        1 | (u32::from(retry) << 6) | (u32::from(buffers) << 16) | (u32::from(seq) << 21),
    )
}
fn data(direction: Dir, sequence: u8, length: usize, eob: bool) -> ReceivedTransfer {
    let word = u32::from(sequence) | (u32::from(eob) << 6) | ((length as u32) << 16);
    ReceivedTransfer::Packet(
        Gen1Transfer::new(
            header(direction, 8, word),
            Some(DataPayload::new(&vec![0xa5; length]).expect("bounded DPP")),
        )
        .expect("DP association"),
    )
}
fn response_fields(transfer: &Gen1Transfer) -> (u8, u8, u8, bool, bool) {
    let info = transfer.header();
    let bytes = info.information();
    (
        bytes[4] & 15,
        (bytes[6] >> 5) | ((bytes[7] & 3) << 3),
        bytes[6] & 31,
        bytes[4] & 0x40 != 0,
        bytes[5] & 0x80 != 0,
    )
}

#[test]
fn descriptor_validation_and_transfer_length_even_without_dpp() {
    for (route, device, endpoint, burst) in [
        (0x100000, 0, 1, 1),
        (0, 128, 1, 1),
        (0, 0, 0, 1),
        (0, 0, 16, 1),
        (0, 0, 1, 0),
        (0, 0, 1, 17),
    ] {
        assert_eq!(
            Config::new(route, device, endpoint, Dir::In, burst),
            Err(E::Configuration),
            "unrepresentable descriptor fields must fail"
        );
    }
    Config::new(0xfffff, 127, 15, Dir::Out, 16).expect("upper descriptor boundaries");
    for deferred in [false, true] {
        let malformed = HeaderPacket::new(
            *header(Dir::In, 8, 1025 << 16).information(),
            control(true, deferred),
        );
        assert_eq!(
            Gen1Transfer::new(malformed, None),
            Err(TransferError::DataLength {
                declared: 1025,
                actual: 0
            }),
            "DL/DF must not bypass the maximum DPH length"
        );
        assert_eq!(
            Gen1Transfer::new(malformed, Some(DataPayload::new(&[1]).expect("DPP"))),
            Err(TransferError::DataLength {
                declared: 1025,
                actual: 1
            })
        );
    }
}

#[test]
fn out_burst_retains_data_until_endpoint_ack_and_subtracts_outstanding_packets() {
    let mut sender = BulkSender::new(config(Dir::Out, 4));
    for number in 0..4 {
        sender.enqueue(&[number; 1024]).expect("bounded queue");
    }
    assert_eq!(
        sender.enqueue(&[]),
        Err(E::QueueFull),
        "retention and unsent data share the bound"
    );
    assert_eq!(sender.next_packet(false).expect("backpressure"), None);
    sender.resume_out().expect("host initializes OUT grant");
    assert_eq!(sender.next_packet(true), Err(E::Direction));
    for sequence in 0..3 {
        let packet = sender
            .next_packet(false)
            .expect("schedule")
            .expect("credit");
        assert_eq!(
            packet.header().information()[4] & 31,
            sequence,
            "endpoint sequence is independent of link SN"
        );
        assert_eq!(packet.header().control().sequence(), 0);
        let word0 =
            u32::from_le_bytes(packet.header().information()[..4].try_into().expect("word"));
        assert_eq!(
            (word0 >> 5) & 0xfffff,
            0x54321,
            "host header carries route string"
        );
    }
    assert_eq!(sender.transaction(ack(Dir::Out, 1, 2, false)), Ok(1));
    assert_eq!(sender.retained(), 3, "LGOOD is not an endpoint data ACK");
    assert_eq!(
        sender
            .next_packet(false)
            .expect("2 outstanding already use NumP=2"),
        None
    );
    sender
        .transaction(ack(Dir::Out, 3, 4, false))
        .expect("retire two");
    let last = sender
        .next_packet(false)
        .expect("grant")
        .expect("remaining packet");
    assert_eq!(last.header().information()[4] & 31, 3);
    assert_eq!(sender.next_packet(false).expect("nothing unsent"), None);
    assert_eq!(sender.transaction(ack(Dir::Out, 4, 0, false)), Ok(1));
    assert_eq!(sender.retained(), 0);
}

#[test]
fn retry_replays_identical_data_and_wraps_endpoint_sequence_at_31() {
    let mut sender = BulkSender::new(config(Dir::In, 16));
    assert_eq!(sender.resume_out(), Err(E::Direction));
    for base in [0, 16, 32] {
        for number in 0..16 {
            sender.enqueue(&[number; 1024]).expect("enqueue");
        }
        sender
            .transaction(ack(Dir::In, base & 31, 16, false))
            .expect("host grants");
        let first = sender.next_packet(false).expect("schedule").expect("first");
        let second = sender
            .next_packet(false)
            .expect("schedule")
            .expect("second");
        sender
            .transaction(ack(Dir::In, (base + 1) & 31, 2, true))
            .expect("retry second");
        assert_eq!(
            sender.next_packet(false).expect("replay").expect("data"),
            second,
            "endpoint retry preserves payload and sequence"
        );
        assert_eq!(first.header().information()[4] & 31, base & 31);
        sender
            .transaction(ack(Dir::In, (base + 2) & 31, 16, false))
            .expect("accept retried packet");
        for offset in 2..16 {
            let packet = sender
                .next_packet(false)
                .expect("schedule")
                .expect("burst data");
            assert_eq!(packet.header().information()[4] & 31, (base + offset) & 31);
        }
        sender
            .transaction(ack(Dir::In, (base + 16) & 31, 0, false))
            .expect("cumulative retirement");
        assert_eq!(sender.retained(), 0);
    }
}

#[test]
fn short_packets_and_eob_require_new_grants_and_erdy_waits_for_ack() {
    let mut sender = BulkSender::new(config(Dir::In, 4));
    assert_eq!(sender.ready_in(1), Err(E::NotFlowControlled));
    sender.enqueue(&[7; 1024]).expect("full packet");
    sender.enqueue(&[]).expect("ZLP terminates transfer");
    sender
        .transaction(ack(Dir::In, 0, 4, false))
        .expect("grant");
    sender.next_packet(true).expect("EOB").expect("DP");
    assert_eq!(sender.ready_in(1), Err(E::Outstanding));
    assert_eq!(sender.next_packet(false).expect("EOB blocked"), None);
    sender
        .transaction(ack(Dir::In, 1, 0, false))
        .expect("EOB ACK");
    assert_eq!(sender.ready_in(5), Err(E::Buffers(5)));
    assert_eq!(sender.ready_in(0), Err(E::Buffers(0)));
    let erdy = sender.ready_in(1).expect("device readiness");
    assert_eq!(response_fields(&erdy).0, 3);
    assert_eq!(
        erdy.header().information()[0..4],
        header(Dir::In, 4, 0).information()[0..4],
        "device ERDY route is reserved zero"
    );
    assert_eq!(sender.next_packet(false).expect("ERDY is not ACK"), None);
    sender
        .transaction(ack(Dir::In, 1, 1, false))
        .expect("host resumes");
    let zlp = sender.next_packet(false).expect("schedule").expect("ZLP");
    assert_eq!(zlp.payload().expect("CRC-bearing payload").bytes(), []);
    sender.enqueue(&[9; 1024]).expect("next transfer queued");
    assert_eq!(
        sender
            .next_packet(false)
            .expect("short stops this transfer"),
        None
    );
    sender
        .transaction(ack(Dir::In, 2, 1, false))
        .expect("next transfer grant");
    sender
        .next_packet(false)
        .expect("schedule")
        .expect("new transfer");
}

#[test]
fn nrdy_erdy_and_host_override_resume_out() {
    let mut sender = BulkSender::new(config(Dir::Out, 2));
    assert_eq!(sender.ready_in(1), Err(E::Direction));
    sender.enqueue(&[1; 1024]).expect("DP");
    sender.resume_out().expect("schedule OUT");
    assert_eq!(
        sender.transaction(header(Dir::Out, 4, 3 | (2 << 16))),
        Ok(0),
        "ignore unsolicited ERDY"
    );
    sender.transaction(header(Dir::Out, 4, 2)).expect("NRDY");
    assert_eq!(sender.next_packet(false).expect("flow controlled"), None);
    assert_eq!(
        sender.transaction(header(Dir::Out, 4, 3 | (3 << 16))),
        Err(E::Buffers(3))
    );
    sender
        .transaction(header(Dir::Out, 4, 3 | (1 << 16)))
        .expect("ERDY");
    sender
        .next_packet(false)
        .expect("schedule")
        .expect("ready packet");
    sender
        .transaction(header(Dir::Out, 4, 2))
        .expect("NRDY again");
    sender.resume_out().expect("host can resume without ERDY");
    assert!(
        sender
            .next_packet(false)
            .expect("resumed OUT retries the unaccepted DP")
            .is_some()
    );
}

#[test]
fn sender_errors_leave_retention_and_sequence_intact() {
    let mut sender = BulkSender::new(config(Dir::In, 2));
    assert_eq!(
        sender.enqueue(&[0; 1025]),
        Err(E::Transfer(TransferError::Packet(PacketError::Length(
            1025
        ))))
    );
    sender
        .enqueue(&[1; 1024])
        .expect("valid after failed enqueue");
    for bad in [
        header(Dir::In, 8, 0),
        header(Dir::In, 4, 2),
        header(Dir::In, 4, 3),
        header(Dir::In, 4, 5),
        header(Dir::In, 4, 1 | (1 << 15)),
    ] {
        assert_eq!(sender.transaction(bad), Err(E::Packet));
    }
    let address = header(Dir::Out, 4, 1);
    assert_eq!(sender.transaction(address), Err(E::Address));
    let deferred = HeaderPacket::new(
        *ack(Dir::In, 0, 1, false).information(),
        control(false, true),
    );
    assert_eq!(sender.transaction(deferred), Err(E::Packet));
    assert_eq!(
        sender.transaction(ack(Dir::In, 0, 3, false)),
        Err(E::Buffers(3))
    );
    assert_eq!(
        sender.transaction(ack(Dir::In, 1, 1, false)),
        Err(E::Sequence(1)),
        "cannot acknowledge unsent data"
    );
    sender
        .transaction(ack(Dir::In, 0, 1, false))
        .expect("grant after errors");
    let packet = sender
        .next_packet(false)
        .expect("schedule")
        .expect("retained data");
    assert_eq!(packet.header().information()[4] & 31, 0);
    let host_error = header(Dir::In, 4, 1 | (1 << 6) | (1 << 15) | (1 << 16));
    sender
        .transaction(host_error)
        .expect("host error with retry is valid");
    assert_eq!(sender.next_packet(false).expect("retry"), Some(packet));
    let mut out = BulkSender::new(config(Dir::Out, 1));
    assert_eq!(
        out.transaction(header(Dir::Out, 4, 1 | (1 << 6) | (1 << 15))),
        Err(E::Packet)
    );
    let mut wrong_device = *ack(Dir::In, 0, 1, false).information();
    wrong_device[3] = 18 << 1;
    assert_eq!(
        sender.transaction(HeaderPacket::new(wrong_device, control(false, false))),
        Err(E::Address)
    );
    wrong_device[3] = 17 << 1;
    wrong_device[5] = 4;
    assert_eq!(
        sender.transaction(HeaderPacket::new(wrong_device, control(false, false))),
        Err(E::Address)
    );
    assert_eq!(sender.retained(), 1);
}

#[test]
fn receiver_out_ack_corruption_nrdy_and_erdy() {
    let mut receiver = BulkReceiver::new(config(Dir::Out, 4));
    assert_eq!(receiver.ready(1), Err(E::NotFlowControlled));
    let first = receiver
        .receive(&data(Dir::Out, 0, 1024, false), 4)
        .expect("accept data");
    assert_eq!(response_fields(&first.response), (1, 1, 3, false, false));
    assert_eq!(first.data.expect("delivered data").bytes().len(), 1024);
    assert!(!first.transfer_complete);
    let corrupt_header = header(Dir::Out, 8, 1 | (1024 << 16));
    let corrupt = ReceivedTransfer::Rejected {
        header: corrupt_header,
        error: TransferError::Packet(PacketError::PayloadCrc),
    };
    let retry = receiver
        .receive(&corrupt, 3)
        .expect("corruption generates retry");
    assert_eq!(response_fields(&retry.response), (1, 1, 3, true, false));
    assert_eq!(retry.data, None);
    let unavailable = receiver
        .receive(&data(Dir::Out, 1, 0, false), 0)
        .expect("no storage");
    assert_eq!(response_fields(&unavailable.response).0, 2);
    assert_eq!(receiver.ready(5), Err(E::Buffers(5)));
    assert_eq!(receiver.ready(0), Err(E::Buffers(0)));
    assert_eq!(
        response_fields(&receiver.ready(2).expect("ERDY")),
        (3, 0, 2, false, false)
    );
    let final_packet = receiver
        .receive(&data(Dir::Out, 1, 0, false), 1)
        .expect("ZLP");
    assert_eq!(
        response_fields(&final_packet.response),
        (1, 2, 0, false, false)
    );
    assert!(final_packet.transfer_complete);
    receiver.ready(1).expect("ACK NumP=0 also flow controls");
}

#[test]
fn host_receiver_errors_short_eob_and_sequence_wrap() {
    let mut receiver = BulkReceiver::new(config(Dir::In, 4));
    assert_eq!(receiver.ready(1), Err(E::Direction));
    let dp = data(Dir::In, 0, 1024, false);
    assert_eq!(receiver.receive(&dp, 5), Err(E::Buffers(5)));
    let unavailable = receiver.receive(&dp, 0).expect("host has no buffer");
    assert_eq!(
        response_fields(&unavailable.response),
        (1, 0, 1, true, true)
    );
    assert_eq!(
        receiver.receive(&data(Dir::Out, 0, 1024, false), 1),
        Err(E::Address)
    );
    assert_eq!(
        receiver.receive(&data(Dir::In, 1, 1024, false), 1),
        Err(E::Sequence(1))
    );
    for bad in [
        header(Dir::In, 4, 1),
        header(Dir::In, 8, 1 << 15),
        header(Dir::In, 8, 1025 << 16),
    ] {
        let rejected = ReceivedTransfer::Rejected {
            header: bad,
            error: TransferError::MissingPayload,
        };
        assert_eq!(receiver.receive(&rejected, 1), Err(E::Packet));
    }
    let deferred = HeaderPacket::new(*header(Dir::In, 8, 0).information(), control(false, true));
    let deferred_delivery =
        ReceivedTransfer::Packet(Gen1Transfer::new(deferred, None).expect("DF header only"));
    assert_eq!(receiver.receive(&deferred_delivery, 1), Err(E::Packet));
    let missing = HeaderPacket::new(*header(Dir::In, 8, 0).information(), control(true, false));
    let delayed =
        ReceivedTransfer::Packet(Gen1Transfer::new(missing, None).expect("DL without DPP"));
    assert_eq!(
        response_fields(
            &receiver
                .receive(&delayed, 4)
                .expect("retry missing payload")
                .response
        ),
        (1, 0, 4, true, false)
    );
    for number in 0..34 {
        let sequence = number & 31;
        let length = if number == 1 { 0 } else { 1024 };
        let eob = number == 2;
        let result = receiver
            .receive(&data(Dir::In, sequence, length, eob), 4)
            .expect("host receives");
        assert_eq!(
            response_fields(&result.response),
            (
                1,
                (sequence + 1) & 31,
                if length == 0 || eob { 0 } else { 3 },
                false,
                false
            )
        );
        assert_eq!(result.transfer_complete, length == 0);
    }
    let mut out = BulkReceiver::new(config(Dir::Out, 1));
    assert_eq!(
        out.receive(&data(Dir::Out, 0, 1024, true), 1),
        Err(E::Packet)
    );
}

#[test]
fn host_in_grant_roundtrips_through_burst_engine_and_prefix_ack_does_not_release_a_short_packet() {
    let mut receiver = BulkReceiver::new(config(Dir::In, 4));
    assert_eq!(receiver.request_in(0), Err(E::Buffers(0)));
    assert_eq!(receiver.request_in(5), Err(E::Buffers(5)));
    let mut out = BulkReceiver::new(config(Dir::Out, 4));
    assert_eq!(out.request_in(1), Err(E::Direction));
    let mut sender = BulkSender::new(config(Dir::In, 4));
    sender.enqueue(&[1; 1024]).expect("full packet");
    sender.enqueue(&[]).expect("short terminator");
    sender.enqueue(&[3; 1024]).expect("next transfer");
    sender
        .transaction(receiver.request_in(4).expect("host IN grant").header())
        .expect("grant parsed");
    let first = sender
        .next_packet(false)
        .expect("schedule")
        .expect("first DP");
    let short = sender.next_packet(false).expect("schedule").expect("ZLP");
    let first_result = receiver
        .receive(&ReceivedTransfer::Packet(first), 4)
        .expect("host receives full DP");
    sender
        .transaction(first_result.response.header())
        .expect("first endpoint ACK");
    assert_eq!(
        sender
            .next_packet(false)
            .expect("earlier ACK must not reopen a still-outstanding short packet"),
        None
    );
    let short_result = receiver
        .receive(&ReceivedTransfer::Packet(short), 4)
        .expect("host receives short packet");
    sender
        .transaction(short_result.response.header())
        .expect("short ACK");
    assert_eq!(sender.next_packet(false).expect("transfer has ended"), None);
    sender
        .transaction(
            receiver
                .request_in(4)
                .expect("new application transfer")
                .header(),
        )
        .expect("new grant");
    assert!(sender.next_packet(false).expect("schedule").is_some());
}

#[test]
fn receiver_does_not_advertise_an_illegal_nonzero_nump_decrease() {
    let mut receiver = BulkReceiver::new(config(Dir::Out, 8));
    let first = receiver
        .receive(&data(Dir::Out, 0, 1024, false), 8)
        .expect("initial storage");
    assert_eq!(response_fields(&first.response).2, 7);
    let shrunk = receiver
        .receive(&data(Dir::Out, 1, 1024, false), 3)
        .expect("storage shrank");
    assert_eq!(
        response_fields(&shrunk.response).2,
        0,
        "NumP may fall to zero but not from seven to two"
    );
    receiver.ready(8).expect("storage restored");
    let corrupt = ReceivedTransfer::Rejected {
        header: header(Dir::Out, 8, 2 | (1024 << 16)),
        error: TransferError::MissingPayload,
    };
    let retry = receiver
        .receive(&corrupt, 1)
        .expect("device retry response");
    assert_eq!(response_fields(&retry.response), (1, 2, 0, true, false));
    let mut host = BulkReceiver::new(config(Dir::In, 8));
    host.request_in(8).expect("host requests burst");
    let bad_in = ReceivedTransfer::Rejected {
        header: header(Dir::In, 8, 1024 << 16),
        error: TransferError::MissingPayload,
    };
    assert_eq!(
        response_fields(
            &host
                .receive(&bad_in, 1)
                .expect("host retry exception")
                .response
        ),
        (1, 0, 1, true, false)
    );
}

#[test]
fn empty_in_request_nrdy_erdy_and_host_override_preserve_endpoint_sequence() {
    let mut sender = BulkSender::new(config(Dir::In, 4));
    let mut receiver = BulkReceiver::new(config(Dir::In, 4));
    assert_eq!(sender.not_ready_in(), Err(E::NotRequested));
    sender
        .transaction(receiver.request_in(4).expect("host request").header())
        .expect("grant");
    assert_eq!(sender.next_packet(false).expect("no available data"), None);
    let nrdy = sender.not_ready_in().expect("empty request returns NRDY");
    assert_eq!(response_fields(&nrdy), (2, 0, 0, false, false));
    assert_eq!(receiver.transaction(nrdy.header()), Ok(None));
    assert_eq!(sender.not_ready_in(), Err(E::NotRequested));
    sender.enqueue(&[5; 1024]).expect("application now ready");
    assert_eq!(sender.next_packet(false).expect("flow control"), None);
    let erdy = sender.ready_in(1).expect("announce IN readiness");
    assert_eq!(receiver.transaction(erdy.header()), Ok(Some(1)));
    assert_eq!(receiver.transaction(erdy.header()), Ok(None));
    assert_eq!(
        sender.next_packet(false).expect("ERDY is not a grant"),
        None
    );
    sender
        .transaction(receiver.request_in(2).expect("host resumes").header())
        .expect("grant");
    let packet = sender.next_packet(false).expect("schedule").expect("data");
    assert_eq!(packet.header().information()[4] & 31, 0);
    assert_eq!(sender.not_ready_in(), Err(E::Outstanding));
    let received = receiver
        .receive(&ReceivedTransfer::Packet(packet), 2)
        .expect("host receives");
    sender
        .transaction(received.response.header())
        .expect("last data must be acknowledged before NRDY");
    let paused = sender.not_ready_in().expect("remaining grant has no data");
    receiver.transaction(paused.header()).expect("NRDY");
    sender.enqueue(&[]).expect("queued next data is retained");
    sender
        .transaction(
            receiver
                .request_in(1)
                .expect("host overrides NRDY")
                .header(),
        )
        .expect("host may resume without ERDY");
    let short = sender.next_packet(false).expect("schedule").expect("ZLP");
    assert_eq!(short.header().information()[4] & 31, 1);
    assert_eq!(sender.retained(), 1);
}

#[test]
fn in_readiness_transactions_reject_wrong_packets_without_mutation() {
    let mut out = BulkSender::new(config(Dir::Out, 4));
    assert_eq!(out.not_ready_in(), Err(E::Direction));
    let mut out_receiver = BulkReceiver::new(config(Dir::Out, 4));
    assert_eq!(
        out_receiver.transaction(header(Dir::Out, 4, 2)),
        Err(E::Direction)
    );
    let mut receiver = BulkReceiver::new(config(Dir::In, 4));
    assert_eq!(
        receiver.transaction(header(Dir::In, 4, 3 | (2 << 16))),
        Ok(None),
        "unsolicited ERDY cannot invent a request"
    );
    assert_eq!(receiver.transaction(header(Dir::In, 8, 0)), Err(E::Packet));
    assert_eq!(
        receiver.transaction(header(Dir::Out, 4, 2)),
        Err(E::Address)
    );
    assert_eq!(
        receiver.transaction(ack(Dir::In, 0, 1, false)),
        Err(E::Packet)
    );
    let deferred = HeaderPacket::new(*header(Dir::In, 4, 2).information(), control(false, true));
    assert_eq!(receiver.transaction(deferred), Err(E::Packet));
    receiver
        .transaction(header(Dir::In, 4, 2))
        .expect("flow controlled by NRDY");
    assert_eq!(
        receiver.transaction(header(Dir::In, 4, 3 | (5 << 16))),
        Err(E::Buffers(5))
    );
    assert_eq!(
        receiver.transaction(header(Dir::In, 4, 3 | (4 << 16))),
        Ok(Some(4)),
        "malformed transactions must not release flow control"
    );
    receiver
        .receive(&data(Dir::In, 0, 1024, true), 4)
        .expect("EOB also enters flow control");
    assert_eq!(
        receiver.transaction(header(Dir::In, 4, 3 | (1 << 16))),
        Ok(Some(1))
    );
}

#[test]
fn error_messages_retain_typed_causes() {
    use std::error::Error;
    let errors = [
        E::Configuration,
        E::Packet,
        E::Address,
        E::Sequence(1),
        E::Buffers(17),
        E::QueueFull,
        E::Direction,
        E::NotFlowControlled,
        E::Outstanding,
        E::NotRequested,
        E::Transfer(TransferError::MissingPayload),
    ];
    for error in errors {
        assert!(
            !error.to_string().is_empty(),
            "public errors must be actionable"
        );
    }
    assert!(
        E::Transfer(TransferError::MissingPayload)
            .source()
            .is_some(),
        "preserve transfer cause"
    );
}
