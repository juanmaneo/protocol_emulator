// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Public driver API against a byte-stream board peer, never private driver state.
#![allow(clippy::expect_used)] // Test setup and observed transport are assertions.
use protocol_emulator::qdf::{
    Header, HostError, HostPublisher, InstrumentDefinition, Packet, Publisher, Quaternion, TtHost,
    crc16_ccitt_false,
};
use protocol_emulator::qdf_firmware::compile_qdf_transmitter;
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    DelayRead,
    Write,
    Flush,
    Read,
    Crc,
    Marker,
    Opcode,
    Sequence,
    Reserved,
    Bridge,
    Echo,
    Status,
    Busy,
}
#[derive(Debug, Default)]
struct Peer {
    calls: usize,
    fault: Option<(usize, Fault)>,
    response: Vec<u8>,
    cells: [u16; 10],
    image: Vec<u16>,
    partial: Vec<u8>,
    packets: Vec<Vec<u8>>,
}
#[derive(Clone, Debug, Default)]
struct Stream(Rc<RefCell<Peer>>);
impl Read for Stream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let mut peer = self.0.borrow_mut();
        if peer.fault == Some((peer.calls, Fault::DelayRead)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if peer.fault == Some((peer.calls, Fault::Read)) {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        let size = bytes.len().min(peer.response.len());
        bytes[..size].copy_from_slice(&peer.response[..size]);
        peer.response.drain(..size);
        Ok(size)
    }
}
impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut peer = self.0.borrow_mut();
        peer.calls += 1;
        let fault = peer
            .fault
            .filter(|(call, _)| *call == peer.calls)
            .map(|(_, kind)| kind);
        if fault == Some(Fault::Write) {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        assert_eq!(bytes.len(), 10, "one complete UART request");
        assert_eq!(bytes[0], 0xa5, "request marker");
        assert_eq!(
            crc16_ccitt_false(&bytes[..8]),
            u16::from_le_bytes([bytes[8], bytes[9]]),
            "request CRC"
        );
        let data = u32::from_le_bytes(bytes[4..8].try_into().expect("four data bytes"));
        let mut value = 0_u16;
        match bytes[1] {
            1 => {
                peer.image
                    .push(u16::try_from(data & 0xffff).expect("masked"));
            }
            2 | 4 => {}
            3 => {
                let address = usize::try_from((data >> 16) & 63).expect("six bits");
                if data & (1 << 22) != 0 {
                    value = u16::try_from(data & 0xffff).expect("masked");
                    peer.cells[address] = value;
                    if fault == Some(Fault::Echo) {
                        value ^= 1;
                    }
                } else {
                    value = peer.cells[address];
                    if fault == Some(Fault::Status) {
                        value = 3;
                    }
                }
            }
            5 => {
                if data == 1 {
                    for word_index in 0..3 {
                        let mut word = u32::from(peer.cells[word_index * 2])
                            | (u32::from(peer.cells[word_index * 2 + 1]) << 16);
                        while word > 1 {
                            peer.partial
                                .push(u8::try_from(word & 0xff).expect("masked").reverse_bits());
                            word >>= 8;
                        }
                    }
                    if peer.cells[6] == 1 {
                        let packet = std::mem::take(&mut peer.partial);
                        peer.packets.push(packet);
                    }
                    peer.cells[8] = 2;
                } else {
                    peer.cells[8] = 1;
                }
            }
            _ => unreachable!("public driver only emits supported opcodes"),
        }
        if bytes[1] == 4 {
            peer.cells[8] = 1;
        }
        if fault == Some(Fault::Busy) {
            peer.cells[8] = 0;
            value = 0;
        }
        let mut response = [0; 10];
        response[..4].copy_from_slice(&bytes[..4]);
        response[0] = 0x5a;
        response[4..6].copy_from_slice(&value.to_le_bytes());
        match fault {
            Some(Fault::Marker) => response[0] ^= 1,
            Some(Fault::Opcode) => response[1] ^= 1,
            Some(Fault::Sequence) => response[2] ^= 1,
            Some(Fault::Reserved) => response[6] = 1,
            Some(Fault::Bridge) => response[7] = 3,
            _ => {}
        }
        let crc = crc16_ccitt_false(&response[..8]);
        response[8..].copy_from_slice(&crc.to_le_bytes());
        if fault == Some(Fault::Crc) {
            response[9] ^= 1;
        }
        peer.response = response.to_vec();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        let peer = self.0.borrow();
        if peer.fault == Some((peer.calls, Fault::Flush)) {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        } else {
            Ok(())
        }
    }
}
fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(2)
}
fn packet() -> Vec<u8> {
    Packet::new(
        Header {
            channel: 1,
            seq_num: 99,
            send_time: 0,
        },
        vec![],
    )
    .expect("heartbeat")
    .encode()
}
fn initialized() -> (TtHost<Stream>, Stream) {
    let stream = Stream::default();
    let mut host = TtHost::new(stream.clone());
    host.initialize(&compile_qdf_transmitter().expect("firmware"))
        .expect("initialize");
    assert_eq!(stream.0.borrow().image.len(), 64, "full padded IMEM");
    assert_eq!(stream.0.borrow().image[63], 0xe000, "NOP padding");
    (host, stream)
}
#[test]
fn driver_validation_and_state_are_transactional() {
    let stream = Stream::default();
    let mut host = TtHost::new(stream.clone());
    for program in [&[][..], &[0; 65][..]] {
        assert!(
            matches!(host.initialize(program), Err(HostError::ProgramLength(_))),
            "bad program length"
        );
    }
    assert!(
        matches!(host.transmit(&packet(), deadline()), Err(HostError::State)),
        "must initialize"
    );
    host.initialize(&[0xe000; 64])
        .expect("full program accepted");
    assert!(
        matches!(host.initialize(&[0]), Err(HostError::State)),
        "no second boot"
    );
    let before = stream.0.borrow().calls;
    assert!(
        matches!(host.transmit(&[], deadline()), Err(HostError::Envelope(_))),
        "reject envelope before I/O"
    );
    let mut malformed = packet();
    malformed[2] = 1;
    let size = malformed.len();
    let crc = crc16_ccitt_false(&malformed[..size - 2]);
    malformed[size - 2..].copy_from_slice(&crc.to_le_bytes());
    assert!(
        matches!(
            host.transmit(&malformed, deadline()),
            Err(HostError::Packet(_))
        ),
        "semantic decode before I/O"
    );
    assert_eq!(
        stream.0.borrow().calls,
        before,
        "no transport side effects on validation"
    );
    host.transmit(&packet(), deadline())
        .expect("valid packet after rejected operations");
}
#[test]
fn init_faults_preserve_typed_causes_and_poison() {
    for (call, fault) in [
        (1, Fault::Write),
        (1, Fault::Flush),
        (1, Fault::Read),
        (1, Fault::Crc),
        (1, Fault::Marker),
        (1, Fault::Opcode),
        (1, Fault::Sequence),
        (1, Fault::Reserved),
        (1, Fault::Bridge),
        (65, Fault::Read),
        (66, Fault::Read),
        (66, Fault::Echo),
        (67, Fault::Read),
        (68, Fault::Read),
    ] {
        let stream = Stream::default();
        stream.0.borrow_mut().fault = Some((call, fault));
        let mut host = TtHost::new(stream.clone());
        let error = host.initialize(&[0]).expect_err("injected wire fault");
        match fault {
            Fault::Echo => assert!(matches!(error, HostError::Echo { .. })),
            Fault::Bridge => assert!(matches!(error, HostError::Bridge(3))),
            Fault::Read | Fault::Write | Fault::Flush => assert!(matches!(error, HostError::Io(_))),
            _ => assert!(matches!(error, HostError::Response)),
        }
        assert!(
            matches!(host.initialize(&[0]), Err(HostError::State)),
            "faulted instance never reused"
        );
    }
}
#[test]
fn refill_faults_never_replay_or_claim_completion() {
    // 69/70 initial status reads, 71..78 writes, 79 request high,
    // 80/81 ACCEPTED reads, 82 request low (for first nine-byte chunk).
    for (relative, fault) in [
        (1, Fault::Read),
        (2, Fault::Read),
        (1, Fault::Status),
        (2, Fault::Status),
        (3, Fault::Read),
        (3, Fault::Echo),
        (11, Fault::Read),
        (12, Fault::Read),
        (14, Fault::Read),
        (29, Fault::Read),
    ] {
        let (mut host, stream) = initialized();
        let call = stream.0.borrow().calls + relative;
        stream.0.borrow_mut().fault = Some((call, fault));
        let error = host
            .transmit(&packet(), deadline())
            .expect_err("refill fault");
        match fault {
            Fault::Status => assert!(matches!(error, HostError::Status(_))),
            Fault::Echo => assert!(matches!(error, HostError::Echo { .. })),
            _ => assert!(matches!(error, HostError::Io(_))),
        }
        let after = stream.0.borrow().calls;
        assert!(
            matches!(host.transmit(&packet(), deadline()), Err(HostError::State)),
            "uncertain delivery cannot retry"
        );
        assert_eq!(stream.0.borrow().calls, after, "no replay traffic");
    }
}
#[test]
fn real_monotonic_timeout_and_retained_packet() {
    let (host, stream) = initialized();
    let mut service = HostPublisher::new(Publisher::new(1, 8, Duration::ZERO), host);
    assert_eq!(service.pending_packet(), None);
    assert_eq!(service.next_deadline(), Duration::from_secs(1));
    assert_eq!(
        service
            .service(Duration::ZERO, 0, deadline())
            .expect("idle"),
        None
    );
    assert!(
        matches!(
            service.service(Duration::from_secs(1), 0, Instant::now()),
            Err(HostError::Deadline)
        ),
        "expired deadline"
    );
    let retained = service
        .pending_packet()
        .expect("committed bytes retained")
        .to_vec();
    assert_eq!(
        Packet::decode(&retained)
            .expect("valid original")
            .header()
            .seq_num,
        8
    );
    let before = stream.0.borrow().calls;
    assert!(
        matches!(
            service.service(Duration::from_secs(20), 0, deadline()),
            Err(HostError::State)
        ),
        "stopped service"
    );
    assert_eq!(
        service.pending_packet(),
        Some(retained.as_slice()),
        "evidence immutable"
    );
    assert_eq!(stream.0.borrow().calls, before);
}
#[test]
fn deadline_expiring_after_ready_cannot_begin_a_write() {
    let (mut host, stream) = initialized();
    let call = stream.0.borrow().calls + 2;
    stream.0.borrow_mut().fault = Some((call, Fault::DelayRead));
    assert!(
        matches!(
            host.transmit(&packet(), Instant::now() + Duration::from_millis(10)),
            Err(HostError::Deadline)
        ),
        "READY read may consume the entire deadline"
    );
    assert_eq!(
        stream.0.borrow().calls,
        call,
        "no write after the delayed status response"
    );
}
#[test]
fn stuck_status_has_bounded_wait() {
    let (mut host, stream) = initialized();
    let call = stream.0.borrow().calls + 1;
    stream.0.borrow_mut().fault = Some((call, Fault::Busy));
    assert!(
        matches!(
            host.transmit(&packet(), Instant::now() + Duration::from_millis(3)),
            Err(HostError::Deadline)
        ),
        "BUSY cannot spin forever"
    );
}
#[test]
fn service_two_full_books_delayed_drain_wrap_and_no_history_burst() {
    let (host, stream) = initialized();
    let mut service = HostPublisher::new(Publisher::new(1, u32::MAX, Duration::ZERO), host);
    let levels = std::array::from_fn(|index| {
        let depth = u32::try_from(index).expect("ten levels");
        Quaternion::new(
            u32::MAX - 20 - depth,
            u32::MAX,
            u32::MAX - 20 + 2 * depth,
            u32::MAX,
        )
        .expect("quaternion")
    });
    for id in 1..=2 {
        service
            .set_book(
                InstrumentDefinition::new(id, "HOST", -2, 1).expect("definition"),
                if id == 2 {
                    levels
                } else {
                    std::array::from_fn(|index| {
                        let depth = u32::try_from(index).expect("ten levels");
                        let quantity = if index == 0 { u32::MAX } else { 1 };
                        Quaternion::new(
                            1_000_000 - depth,
                            quantity,
                            1_000_000 + 2 * depth,
                            quantity,
                        )
                        .expect("quaternion")
                    })
                },
            )
            .expect("book");
    }
    let mut bad = levels;
    bad[1] = bad[0];
    assert!(
        matches!(
            service.set_book(
                InstrumentDefinition::new(1, "HOST", -2, 1).expect("definition"),
                bad
            ),
            Err(HostError::Publisher(_))
        ),
        "invalid update atomic"
    );
    assert_eq!(
        service
            .service(Duration::ZERO, 0, deadline())
            .expect("prefix")
            .expect("due")
            .bytes,
        512
    );
    assert_eq!(
        service
            .service(Duration::from_secs(2), 0, deadline())
            .expect("tail")
            .expect("due")
            .bytes,
        48
    );
    assert!(
        matches!(
            service.service(Duration::from_secs(1), 0, deadline()),
            Err(HostError::Publisher(_))
        ),
        "monotonic contract preserved"
    );
    assert_eq!(
        service
            .service(Duration::from_secs(5), 0, deadline())
            .expect("refresh")
            .expect("due")
            .bytes,
        512
    );
    service
        .service(Duration::from_secs(5), 0, deadline())
        .expect("refresh tail");
    let late = service
        .service(Duration::from_secs(20), 0, deadline())
        .expect("coalesced")
        .expect("due");
    assert!(
        late.late_by >= Duration::from_secs(10),
        "missed service is reported, not hidden"
    );
    service
        .service(Duration::from_secs(20), 0, deadline())
        .expect("coalesced tail");
    assert_eq!(
        service
            .service(Duration::from_secs(20), 0, deadline())
            .expect("idle after drain"),
        None
    );
    let peer = stream.0.borrow();
    assert_eq!(
        peer.packets.iter().map(Vec::len).collect::<Vec<_>>(),
        [512, 48, 512, 48, 512, 48]
    );
    for (index, bytes) in peer.packets.iter().enumerate() {
        let decoded =
            Packet::decode(bytes).expect("exact CRC and message atomicity survive refill");
        assert_eq!(
            decoded.header().seq_num,
            u32::MAX.wrapping_add(u32::try_from(index).expect("six packets"))
        );
    }
}
#[test]
fn uninitialized_service_does_not_consume_sequence() {
    let mut service = HostPublisher::new(
        Publisher::new(1, 1, Duration::ZERO),
        TtHost::new(Stream::default()),
    );
    assert!(matches!(
        service.service(Duration::from_secs(1), 0, deadline()),
        Err(HostError::State)
    ));
    assert_eq!(service.pending_packet(), None);
}
