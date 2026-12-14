// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Independently decode actual Brick pin edges, including SRAM/feeder stalls.

// Test setup failures are assertions, permitted by the repository's Rust rules.
#![allow(clippy::expect_used)]

use protocol_emulator::asm::assemble;
use protocol_emulator::brick::Brick;
use protocol_emulator::cpu::Access;
use protocol_emulator::isa::{IMEM_WORDS, Instr, decode};
use protocol_emulator::qdf::{
    BookKey, BookReceiver, BookStatus, CodecError, MAX_PACKET_LEN, MIN_PACKET_LEN, Packet,
    WireCapture, WireSample,
};
use protocol_emulator::qdf_firmware::{
    QDF_TX_ACCEPTED, QDF_TX_ASSEMBLY, QDF_TX_BUSY, QDF_TX_CHUNK_BYTES, QDF_TX_LAST_ADDRESS,
    QDF_TX_MIN_CLOCKS, QDF_TX_READY, QDF_TX_REQUEST_PIN, QDF_TX_STATUS_ADDRESS, QdfTxError,
    QdfTxPacket, compile_qdf_transmitter,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VECTORS: [&str; 3] = [
    "2f000201e903000000f0d9ce1a1f00000e492a0041434d4520202020fe640f4c2a00dc05000001008d4f05020439b8",
    "12000001ea03000000ba740a1b1f0000b05e",
    "16000101eb03000000840f461b1f000004432a0097a2",
];
const SIDECARS: [&str; 3] = [
    include_str!("../../../examples/qdf_1001.mem"),
    include_str!("../../../examples/qdf_1002.mem"),
    include_str!("../../../examples/qdf_1003.mem"),
];

fn hex_bytes(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let digits = std::str::from_utf8(pair).expect("test hex is ASCII");
            u8::from_str_radix(digits, 16).expect("test hex must parse")
        })
        .collect()
}

// Polynomial long division, independent of the production byte-wise recurrence.
fn reference_crc(bytes: &[u8]) -> u16 {
    let mut remainder = 0xffff_u32;
    for byte in bytes {
        for shift in (0..8).rev() {
            let feedback = (remainder >> 15) ^ u32::from((byte >> shift) & 1);
            remainder = (remainder << 1) & 0xffff;
            if feedback != 0 {
                remainder ^= 0x1021;
            }
        }
    }
    u16::try_from(remainder).expect("CRC is 16 bits")
}

fn append_crc(bytes: &mut Vec<u8>) {
    bytes.extend_from_slice(&reference_crc(bytes).to_le_bytes());
}

struct Session {
    brick: Brick,
    trace: Vec<(u64, u8)>,
    loads: Vec<(u8, u32, u64)>,
    pending_load: Option<u64>,
}

impl Session {
    fn new() -> Self {
        let program = compile_qdf_transmitter().expect("public assembler must compile firmware");
        let mut brick = Brick::new();
        brick.load(&program).expect("firmware must fit real IMEM");
        for address in 5..32 {
            brick.set_word(address, 0xdead_0000 | u32::from(address));
        }
        Self {
            brick,
            trace: Vec::new(),
            loads: Vec::new(),
            pending_load: None,
        }
    }

    fn step(&mut self) {
        self.brick.step().expect("valid firmware must not trap");
        let cycle = self.brick.cycles();
        self.trace.push((cycle, self.brick.pins_out()));
        if self
            .brick
            .cpu()
            .memory()
            .request()
            .is_some_and(|request| !request.write)
            && self.pending_load.is_none()
        {
            self.pending_load = Some(cycle);
        }
        match self.brick.cpu().last_access() {
            Some(Access::Load { addr, value }) => {
                let first = self.pending_load.take().expect("load must use SRAM port");
                self.loads.push((addr, value, cycle - first + 1));
            }
            Some(Access::Store { addr, .. }) => {
                assert_eq!(addr, QDF_TX_STATUS_ADDRESS, "only status may be stored");
            }
            None => {}
        }
    }

    fn wait(&mut self, status: u32) {
        for _ in 0..20_000 {
            self.step();
            if self.brick.word(QDF_TX_STATUS_ADDRESS) == status {
                return;
            }
        }
        assert_eq!(
            self.brick.word(QDF_TX_STATUS_ADDRESS),
            status,
            "mailbox must reach requested status within its bounded instruction budget"
        );
    }

    fn send(&mut self, bytes: &[u8], pause: usize) {
        let packet = QdfTxPacket::new(bytes).expect("input must have a valid envelope");
        for chunk in packet.chunks() {
            self.brick.set_pins_in(0);
            self.wait(QDF_TX_READY);
            let held_pins = self.brick.pins_out();
            for _ in 0..pause {
                self.step();
                assert_eq!(
                    self.brick.pins_out(),
                    held_pins,
                    "waiting for a refill must not clock data"
                );
            }
            for (address, word) in (0..QDF_TX_STATUS_ADDRESS).zip(chunk.words()) {
                self.brick.set_word(address, *word);
            }
            self.brick.set_pins_in(1 << QDF_TX_REQUEST_PIN);
            self.wait(QDF_TX_BUSY);
            self.wait(QDF_TX_ACCEPTED);
            let accepted_pins = self.brick.pins_out();
            assert_eq!(accepted_pins & 2, 0, "chunk completion must leave SCK low");
            assert_eq!(
                accepted_pins & 4 != 0,
                chunk.words()[usize::from(QDF_TX_LAST_ADDRESS)] != 0,
                "only the final chunk may release CS"
            );
            for (address, word) in (0..QDF_TX_STATUS_ADDRESS).zip(chunk.words()) {
                assert_eq!(
                    self.brick.word(address),
                    *word,
                    "CPU must not mutate mailbox data"
                );
            }
            for _ in 0..97 {
                self.step();
                assert_eq!(
                    self.brick.pins_out(),
                    accepted_pins,
                    "a held request must not replay"
                );
                assert_eq!(self.brick.word(QDF_TX_STATUS_ADDRESS), QDF_TX_ACCEPTED);
            }
        }
        self.brick.set_pins_in(0);
        self.wait(QDF_TX_READY);
    }

    fn assert_memory(&self) {
        assert!(
            !self.loads.is_empty(),
            "serializer must really load shared SRAM"
        );
        for &(address, _, latency) in &self.loads {
            assert!(
                address <= QDF_TX_LAST_ADDRESS,
                "all loads must be fixed-address mailbox reads"
            );
            assert!(
                latency >= 5,
                "load must stall through the real Brick memory port"
            );
        }
        for address in 5..32 {
            assert_eq!(self.brick.word(address), 0xdead_0000 | u32::from(address));
        }
    }
}

fn decode_trace(trace: &[(u64, u8)]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    let mut capture = WireCapture::new();
    let mut previous = 0;
    let mut initialized = false;
    let mut active = false;
    let mut idle_since = 0;
    let mut setup_since = 0;
    let mut rising_at = 0;
    let mut falling_at = 0;
    let mut data_at = 0;
    for &(cycle, pins) in trace {
        assert_eq!(
            pins & !7,
            0,
            "unused outputs must stay low at clock {cycle}"
        );
        if !initialized {
            if pins == 4 {
                initialized = true;
                idle_since = cycle;
            }
            previous = pins;
            continue;
        }
        if previous & 4 != 0 && pins & 4 == 0 {
            assert!(!active, "CS may assert only between packets");
            assert!(
                cycle - idle_since >= QDF_TX_MIN_CLOCKS,
                "CS idle must last >=50 clocks"
            );
            active = true;
            setup_since = cycle;
            falling_at = cycle;
            data_at = cycle;
        }
        if previous & 1 != pins & 1 {
            assert_eq!(pins & 2, 0, "DATA may change only with SCK low");
            data_at = cycle;
        }
        if previous & 2 == 0 && pins & 2 != 0 {
            assert!(
                active && pins & 4 == 0,
                "rising SCK must be inside a packet"
            );
            assert!(
                cycle - falling_at >= QDF_TX_MIN_CLOCKS,
                "SCK low must last >=50 clocks"
            );
            assert!(
                cycle - setup_since >= QDF_TX_MIN_CLOCKS,
                "CS setup must last >=50 clocks"
            );
            assert!(
                cycle - data_at >= QDF_TX_MIN_CLOCKS,
                "DATA setup is conservatively >=50 clocks"
            );
            rising_at = cycle;
        }
        if previous & 2 != 0 && pins & 2 == 0 {
            assert!(
                cycle - rising_at >= QDF_TX_MIN_CLOCKS,
                "SCK high must last >=50 clocks"
            );
            falling_at = cycle;
        }
        if previous & 4 == 0 && pins & 4 != 0 {
            assert!(active, "CS release must finish a packet");
            assert_eq!(pins, 4, "idle must be CS high, DATA/SCK low");

            assert!(
                cycle - falling_at >= QDF_TX_MIN_CLOCKS,
                "CS hold must last >=50 clocks"
            );
            active = false;
            idle_since = cycle;
        }
        if let Some(bytes) = capture
            .sample(WireSample {
                cs: pins & 4 != 0,
                sck: pins & 2 != 0,
                data: pins & 1 != 0,
            })
            .expect("real Brick waveform must satisfy QDF byte and CS framing")
        {
            assert!(!bytes.is_empty(), "a packet must carry data");
            packets.push(bytes);
        }
        previous = pins;
    }
    assert!(!active, "every packet must finish before the trace ends");
    packets
}

fn assert_literal_packets(packets: &[Vec<u8>]) {
    let expected: Vec<_> = VECTORS.iter().map(|text| hex_bytes(text)).collect();
    assert_eq!(
        packets, expected,
        "capture must preserve all three literal packets"
    );
    let mut receiver = BookReceiver::new();
    let mut reports = Vec::new();
    for (sequence, bytes) in (1001..=1003).zip(packets) {
        let packet = Packet::decode(bytes).expect("captured literal must pass the full QDF codec");
        assert_eq!(packet.header().seq_num, sequence);
        assert_eq!(packet.header().channel, 1);
        reports.push(
            receiver
                .receive(bytes)
                .expect("captured packet must update the book"),
        );
    }
    assert!(reports.iter().all(|report| report.sequence_gap.is_none()));
    assert!(
        reports
            .iter()
            .all(|report| report.rejected_levels.is_empty())
    );
    assert_eq!(
        reports[0].events.len(),
        1,
        "initial I+L must publish one event"
    );
    let snapshot = &reports[0].events[0].snapshot;
    assert_eq!(snapshot.levels[0].bid(), Some((10_125, 5)));
    assert_eq!(snapshot.levels[0].ask(), Some((10_127, 4)));
    assert_eq!(snapshot.event_time_ns(), 34_200_000_001_500);
    assert!(
        reports[1].events.is_empty(),
        "heartbeat must not publish an event"
    );
    assert!(
        reports[2].events.is_empty(),
        "C alone must not publish an event"
    );
    let book = receiver
        .book(BookKey {
            channel: 1,
            instrument_id: 42,
        })
        .expect("definition must persist");
    assert_eq!(book.status(), BookStatus::Live);
    assert_eq!(
        book.snapshot(),
        Some(snapshot),
        "C must retain the last published snapshot until a completed event"
    );
    assert_eq!(receiver.last_sequence(1), Some(1003));
}

fn runner_target() -> PathBuf {
    let base = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || std::env::temp_dir().join("qdf-firmware-target"),
        PathBuf::from,
    );
    // A separate target avoids holding the outer cargo test build lock while invoking cargo.
    base.join("qdf-runner-cli")
}

fn run_runner(paths: &[PathBuf]) -> Output {
    // Cargo exposes CARGO_BIN_EXE for binaries, not examples; invoke the actual example CLI.
    Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("CARGO_TARGET_DIR", runner_target())
        .args([
            "run",
            "--quiet",
            "--offline",
            "--locked",
            "-p",
            "protocol_emulator",
            "--example",
            "qdf_runner",
            "--",
        ])
        .args(paths)
        .output()
        .expect("example CLI must run")
}

#[test]
fn image_and_sidecars_are_reproducible_exact_spec_vectors() {
    let listing = assemble(QDF_TX_ASSEMBLY).expect("assembly must parse");
    let program = compile_qdf_transmitter().expect("compilation must succeed");
    assert_eq!(program.len(), 43, "bounded serializer must remain compact");
    assert!(
        program.len() <= IMEM_WORDS,
        "no instruction memory expansion"
    );
    assert_eq!(
        program,
        listing.iter().map(|line| line.word).collect::<Vec<_>>()
    );
    let checked_hex: Vec<u16> = include_str!("../../../examples/qdf_stream.hex")
        .lines()
        .map(|line| u16::from_str_radix(line, 16).expect("checked-in instruction hex"))
        .collect();
    assert_eq!(
        program, checked_hex,
        "hex must come from the public assembler"
    );
    for word in &program {
        match decode(*word).expect("all instructions must be legal") {
            Instr::Load { addr, .. } => assert!(addr <= 3),
            Instr::Store { addr, .. } => assert_eq!(addr, 4),
            _ => {}
        }
    }
    let spec = include_str!("../../../docs/quaternion_depth_feed_spec.md");
    let vectors_section = spec
        .split("## 9. Test vectors")
        .nth(1)
        .expect("spec vectors section");
    let compact_spec: String = vectors_section
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    for (text, sidecar) in VECTORS.iter().zip(SIDECARS) {
        assert!(
            compact_spec.contains(text),
            "fixture must exactly match the published vector"
        );
        let expected = hex_bytes(text);
        let mut loaded: Vec<u8> = sidecar
            .lines()
            .flat_map(|line| {
                u32::from_str_radix(line, 16)
                    .expect("u32 memory word")
                    .to_le_bytes()
            })
            .collect();
        assert!(loaded[expected.len()..].iter().all(|byte| *byte == 0));
        loaded.truncate(expected.len());
        assert_eq!(
            loaded, expected,
            "sidecar must preserve all bytes including CRC"
        );
        let offset = expected.len() - 2;
        assert_eq!(
            reference_crc(&expected[..offset]).to_le_bytes(),
            expected[offset..]
        );
    }
    assert_eq!(reference_crc(b"123456789"), 0x29b1);
}

#[test]
fn all_three_packets_decode_on_real_brick_with_minimum_phase_durations() {
    let expected: Vec<_> = VECTORS.iter().map(|text| hex_bytes(text)).collect();
    let mut session = Session::new();
    for bytes in &expected {
        session.send(bytes, 251);
    }
    assert_literal_packets(&decode_trace(&session.trace));
    session.assert_memory();
    assert!(
        session.loads.iter().any(|(address, _, _)| *address == 2),
        "all three data slots must be used"
    );
}

#[test]
fn maximum_packet_streams_with_long_refills_in_bounded_sram() {
    let mut bytes = vec![0; 16];
    bytes[..2].copy_from_slice(&512_u16.to_le_bytes());
    bytes[2] = 2;
    bytes[3] = 7;
    bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    // Two well-framed unknown messages exercise arbitrary binary data without depending on a codec.
    for kind in *b"XY" {
        bytes.extend([247, kind]);
        bytes.extend((0..245_u16).map(|value| u8::try_from(value).expect("bounded byte")));
    }
    append_crc(&mut bytes);
    assert_eq!(bytes.len(), MAX_PACKET_LEN);
    Packet::decode(&bytes).expect("maximum-sized fixture must also be a valid QDF packet");
    let packet = QdfTxPacket::new(&bytes).expect("maximum-sized envelope is valid");
    assert_eq!(
        packet.chunks().len(),
        57,
        "512 bytes exceed 128-byte SRAM and must stream"
    );
    let mut session = Session::new();
    session.send(&bytes, 4096);
    assert_eq!(decode_trace(&session.trace), [bytes]);
    session.assert_memory();
    assert_eq!(QDF_TX_CHUNK_BYTES, 9);
}

#[test]
fn serializer_only_partial_chunks_include_a_malformed_19_byte_envelope() {
    for length in 18..=35_u16 {
        let mut bytes = vec![0xff; usize::from(length) - 2];
        bytes[..2].copy_from_slice(&length.to_le_bytes());
        bytes[2..16].fill(0);
        if length > 18 {
            bytes[2] = 1;
            bytes[16] = u8::try_from(length - 18).expect("short message");
        }
        append_crc(&mut bytes);
        if length == 19 {
            // One payload byte cannot hold a message prefix. Keep this intentionally malformed
            // envelope to cover the serializer's one-byte tail; a publisher must reject it.
            assert!(matches!(
                Packet::decode(&bytes),
                Err(CodecError::MessageFraming { .. })
            ));
        } else {
            Packet::decode(&bytes).expect("other partial-chunk fixtures must be valid packets");
        }
        let mut session = Session::new();
        session.send(&bytes, 0);
        assert_eq!(
            decode_trace(&session.trace),
            [bytes],
            "final partial mailbox at length {length}"
        );
    }
}

#[test]
fn reset_with_request_high_waits_for_a_fresh_low_then_high_handshake() {
    let mut session = Session::new();
    session.brick.set_pins_in(1 << QDF_TX_REQUEST_PIN);
    for _ in 0..256 {
        session.step();
    }
    assert_eq!(session.brick.pins_out(), 4, "startup must drive idle");
    assert_eq!(session.brick.word(QDF_TX_STATUS_ADDRESS), QDF_TX_BUSY);
    assert!(
        session.loads.is_empty(),
        "a stale high request must not read a mailbox"
    );
    let bytes = hex_bytes(VECTORS[1]);
    session.send(&bytes, 0);
    assert_eq!(decode_trace(&session.trace), [bytes]);
}

#[test]
fn runner_sends_all_three_literals_through_the_integrated_capture_and_codec() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let paths: Vec<_> = ["qdf_1001.mem", "qdf_1002.mem", "qdf_1003.mem"]
        .iter()
        .map(|name| root.join(name))
        .collect();
    let output = run_runner(&paths);
    assert!(
        output.status.success(),
        "runner failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let trace: Vec<_> = std::str::from_utf8(&output.stdout)
        .expect("runner trace is UTF-8")
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            assert_eq!(fields.len(), 3, "runner must emit cycle/PC/pins rows");
            (
                fields[0].parse().expect("decimal cycle"),
                u8::from_str_radix(fields[2], 16).expect("hexadecimal pins"),
            )
        })
        .collect();
    assert_literal_packets(&decode_trace(&trace));
}

#[test]
fn runner_rejects_malformed_messages_before_transmitting_even_an_earlier_valid_packet() {
    let mut short_message = vec![0; 17];
    short_message[0] = 19;
    short_message[2] = 1;
    short_message[16] = 1;
    append_crc(&mut short_message);
    let mut wrong_count = hex_bytes(VECTORS[1]);
    wrong_count[2] = 1;
    wrong_count.truncate(16);
    append_crc(&mut wrong_count);
    let mut invalid_level = hex_bytes(VECTORS[0]);
    invalid_level[38] = 2;
    invalid_level.truncate(45);
    append_crc(&mut invalid_level);
    let directory = runner_target().join(format!("invalid-inputs-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temporary target input directory");
    let valid_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/qdf_1001.mem");
    for (index, bytes) in [short_message, wrong_count, invalid_level]
        .iter()
        .enumerate()
    {
        QdfTxPacket::new(bytes).expect("malformed messages retain a valid serializer envelope");
        let error = Packet::decode(bytes).expect_err("publisher must reject malformed messages");
        let path = directory.join(format!("malformed-{index}.mem"));
        let memory: String = bytes
            .chunks(4)
            .map(|chunk| {
                let mut word = [0; 4];
                word[..chunk.len()].copy_from_slice(chunk);
                format!("{:08X}\n", u32::from_le_bytes(word))
            })
            .collect();
        std::fs::write(&path, memory).expect("temporary malformed input");
        let output = run_runner(&[valid_path.clone(), path]);
        assert!(
            !output.status.success(),
            "runner must fail on malformed QDF content"
        );
        assert!(
            output.stdout.is_empty(),
            "all input packets must pass before any trace or wire output"
        );
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(
            diagnostic.contains("invalid QDF packet"),
            "runner must identify the failed packet: {diagnostic}"
        );
        assert!(
            diagnostic.contains(&error.to_string()),
            "runner must retain the codec error: {diagnostic}"
        );
    }
}

#[test]
fn invalid_envelopes_fail_before_chunking() {
    for length in [0, 1, MIN_PACKET_LEN - 1, MAX_PACKET_LEN + 1] {
        assert_eq!(
            QdfTxPacket::new(&vec![0; length]),
            Err(QdfTxError::InvalidLength { length })
        );
    }
    let mut bytes = hex_bytes(VECTORS[1]);
    bytes[0] = 19;
    assert_eq!(
        QdfTxPacket::new(&bytes),
        Err(QdfTxError::LengthMismatch {
            declared: 19,
            actual: 18
        })
    );
    bytes[0] = 18;
    bytes[4] ^= 0x80;
    assert_eq!(
        QdfTxPacket::new(&bytes),
        Err(QdfTxError::CrcMismatch {
            expected: reference_crc(&bytes[..16]),
            actual: u16::from_le_bytes([bytes[16], bytes[17]]),
        })
    );
}
