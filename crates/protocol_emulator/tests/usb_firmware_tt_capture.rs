// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Production TT/PDK capture via loader, USB input pins and serial SRAM host pins only.

// Test fixtures and external-tool diagnostics must fail loudly on invalid setup.
#![allow(clippy::expect_used)]

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use protocol_emulator::usb::firmware::{
    FULL_SPEED_RX_CAPTURE_SLOTS, FULL_SPEED_RX_WORDS, FirmwareReceiveError,
    decode_full_speed_rx_capture, unpack_full_speed_rx_capture,
};
use protocol_emulator::usb::{DataPid, HandshakePid, PacketError, TokenPid, UsbPacket};

struct Case {
    name: &'static str,
    pins: Vec<u8>,
    phase_probe: bool,
    expected: Option<Result<UsbPacket, FirmwareReceiveError>>,
}

const fn case(
    name: &'static str,
    pins: Vec<u8>,
    expected: Result<UsbPacket, FirmwareReceiveError>,
) -> Case {
    Case {
        name,
        pins,
        phase_probe: false,
        expected: Some(expected),
    }
}

fn byte_bits(byte: u8) -> impl Iterator<Item = bool> {
    (0..8).map(move |shift| byte & (1 << shift) != 0)
}

// Independent bitwise fixtures: do not use the packet encoder to generate its own test input.
fn crc16(payload: &[u8]) -> u16 {
    let mut remainder = 0xffff_u16;
    for bit in payload.iter().copied().flat_map(byte_bits) {
        let feedback = (remainder >> 15) ^ u16::from(bit);
        remainder <<= 1;
        if feedback != 0 {
            remainder ^= 0x8005;
        }
    }
    !remainder.reverse_bits()
}

fn crc5(fields: u16) -> u8 {
    let mut remainder = 0x1f_u8;
    for shift in 0..11 {
        let feedback = (remainder & 1) ^ u8::from(fields & (1 << shift) != 0);
        remainder >>= 1;
        if feedback != 0 {
            remainder ^= 0x14;
        }
    }
    remainder ^ 0x1f
}

fn wire(pid: u8, fields: impl IntoIterator<Item = bool>) -> (Vec<u8>, Vec<usize>) {
    let mut pins = vec![2, 1, 2, 1, 2, 1, 2, 2];
    let mut stuffed = Vec::new();
    let mut state = 2;
    let mut ones = 0;
    for bit in byte_bits(pid).chain(fields) {
        if bit {
            ones += 1;
        } else {
            state ^= 3;
            ones = 0;
        }
        pins.push(state);
        if ones == 6 {
            state ^= 3;
            stuffed.push(pins.len());
            pins.push(state);
            ones = 0;
        }
    }
    pins.extend([0, 0, 1]);
    (pins, stuffed)
}

fn data(pid: u8, payload: &[u8], corrupt: u16) -> (Vec<u8>, Vec<usize>) {
    wire(
        pid,
        payload
            .iter()
            .copied()
            .chain((crc16(payload) ^ corrupt).to_le_bytes())
            .flat_map(byte_bits),
    )
}

fn token(pid: u8, fields: u16, corrupt: u8) -> Vec<u8> {
    let crc = crc5(fields) ^ corrupt;
    wire(
        pid,
        (0..11)
            .map(|shift| fields & (1 << shift) != 0)
            .chain((0..5).map(|shift| crc & (1 << shift) != 0)),
    )
    .0
}

fn cases() -> Vec<Case> {
    let mut phase_pins = (0..FULL_SPEED_RX_CAPTURE_SLOTS)
        .map(|index| u8::try_from((index * 3 + index / 7) % 4).expect("two-bit state"))
        .collect::<Vec<_>>();
    phase_pins[0] = 2;
    let mut vectors = vec![Case {
        name: "exact_center_all_register_boundaries",
        pins: phase_pins,
        phase_probe: true,
        expected: None,
    }];
    for (name, pid, byte) in [
        ("ack", HandshakePid::Ack, 0xd2),
        ("nak", HandshakePid::Nak, 0x5a),
        ("stall", HandshakePid::Stall, 0x1e),
    ] {
        vectors.push(case(name, wire(byte, []).0, Ok(UsbPacket::handshake(pid))));
    }
    for (name, pid, byte) in [
        ("out", TokenPid::Out, 0xe1),
        ("in", TokenPid::In, 0x69),
        ("setup", TokenPid::Setup, 0x2d),
    ] {
        vectors.push(case(
            name,
            token(byte, 127 | (15 << 7), 0),
            Ok(UsbPacket::token(pid, 127, 15).expect("valid token fields")),
        ));
    }
    vectors.push(case(
        "sof",
        token(0xa5, 0x456, 0),
        Ok(UsbPacket::sof(0x456).expect("valid frame")),
    ));
    for (name, pid, byte, payload) in [
        ("data0_empty", DataPid::Data0, 0xc3, vec![]),
        ("data0_stuffed", DataPid::Data0, 0xc3, vec![0xff; 5]),
        ("data1", DataPid::Data1, 0x4b, vec![0xa5, 0, 0x7e, 0x81]),
        (
            "exactly_90_slots",
            DataPid::Data0,
            0xc3,
            vec![0, 0xfe, 0xff, 0xff, 0xff, 0xff],
        ),
    ] {
        vectors.push(case(
            name,
            data(byte, &payload, 0).0,
            Ok(UsbPacket::data(pid, payload)),
        ));
    }
    vectors.push(case(
        "bad_pid_complement",
        wire(0xd3, []).0,
        Err(PacketError::InvalidPidComplement(0xd3).into()),
    ));
    vectors.push(case(
        "unsupported_pid",
        wire(0xf0, []).0,
        Err(PacketError::UnsupportedPid(0).into()),
    ));
    let token_crc = crc5(0x287).reverse_bits() >> 3;
    vectors.push(case(
        "bad_crc5",
        token(0xe1, 0x287, 1),
        Err(PacketError::Crc5Mismatch {
            received: token_crc ^ 0x10,
            expected: token_crc,
        }
        .into()),
    ));
    let payload_crc = crc16(&[0xff; 4]);
    vectors.push(case(
        "bad_crc16",
        data(0xc3, &[0xff; 4], 1).0,
        Err(PacketError::Crc16Mismatch {
            received: payload_crc ^ 1,
            expected: payload_crc,
        }
        .into()),
    ));
    let (mut bad_stuff, positions) = data(0xc3, &[0xff; 4], 0);
    bad_stuff[positions[0]] = bad_stuff[positions[0] - 1];
    vectors.push(case(
        "bad_stuffed_bit",
        bad_stuff,
        Err(PacketError::InvalidStuffedBit.into()),
    ));
    // PID ends in two ones; four unstuffed payload ones require a zero before EOP.
    let mut missing = wire(0xc3, []).0;
    missing.truncate(16);
    missing.extend([missing[15]; 4]);
    missing.extend([0, 0, 1]);
    vectors.push(case(
        "missing_stuffed_bit",
        missing,
        Err(PacketError::MissingStuffedBit.into()),
    ));
    let ack = wire(0xd2, []).0;
    let mut bad_sync = ack.clone();
    bad_sync[2] ^= 3;
    vectors.push(case(
        "bad_sync",
        bad_sync,
        Err(PacketError::InvalidSync.into()),
    ));
    for (name, index) in [("se1_in_packet", 3), ("se1_in_eop", 17)] {
        let mut se1 = ack.clone();
        se1[index] = 3;
        vectors.push(case(
            name,
            se1,
            Err(FirmwareReceiveError::InvalidLineState { index, pins: 3 }),
        ));
    }
    for (name, eop) in [
        ("short_se0", [0, 1, 1]),
        ("wrong_eop_j", [0, 0, 2]),
        ("long_se0", [0, 0, 0]),
    ] {
        let mut malformed = ack[..ack.len() - 3].to_vec();
        malformed.extend(eop);
        vectors.push(case(
            name,
            malformed,
            Err(PacketError::InvalidFraming.into()),
        ));
    }
    let mut after_eop = ack;
    after_eop.extend([3, 0, 2, 3]);
    vectors.push(case(
        "ignore_after_first_eop",
        after_eop,
        Ok(UsbPacket::handshake(HandshakePid::Ack)),
    ));
    let boundary = data(0xc3, &[0, 0xfe, 0xff, 0xff, 0xff, 0xff], 0).0;
    for (name, extra) in [("partial_eop_j", 1), ("partial_eop_se0", 2), ("no_eop", 3)] {
        let mut truncated = boundary.clone();
        truncated.splice(boundary.len() - 3..boundary.len() - 3, vec![1; extra]);
        vectors.push(case(
            name,
            truncated,
            Err(FirmwareReceiveError::CaptureWindowExceeded {
                capacity: FULL_SPEED_RX_CAPTURE_SLOTS,
            }),
        ));
    }
    vectors.push(case(
        "overflow_data",
        data(0xc3, &[0xff; 8], 0).0,
        Err(FirmwareReceiveError::CaptureWindowExceeded {
            capacity: FULL_SPEED_RX_CAPTURE_SLOTS,
        }),
    ));
    vectors
}

fn expected_samples(vector: &Case) -> [u8; FULL_SPEED_RX_CAPTURE_SLOTS] {
    std::array::from_fn(|index| vector.pins.get(index).copied().unwrap_or(1))
}

fn packed_samples(samples: &[u8; FULL_SPEED_RX_CAPTURE_SLOTS]) -> [u32; FULL_SPEED_RX_WORDS] {
    std::array::from_fn(|index| {
        samples[index * 15..(index + 1) * 15]
            .iter()
            .fold(0, |word, &pins| (word << 2) | (u32::from(pins) << 1))
    })
}

#[test]
fn tt_capture_vectors_have_independent_crc_and_precise_expected_errors() {
    assert_eq!(crc16(b"123456789"), 0xb4c8, "CRC-16/USB reference check");
    assert_eq!(crc5(0), 2, "address-zero token reference check");
    for vector in cases() {
        if let Some(expected) = &vector.expected {
            assert_eq!(
                &decode_full_speed_rx_capture(&packed_samples(&expected_samples(&vector))),
                expected,
                "{} stimulus must exercise its advertised packet/error",
                vector.name
            );
        }
    }
}

#[test]
#[ignore = "requires iverilog/vvp and installed IHP PDK; mandatory in sv-check and cocotb prerequisites"]
fn production_tt_captures_usb_via_loader_and_serial_sram_pins() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root");
    let work = root.join("target/tt-usb-fs-capture");
    fs::create_dir_all(&work).expect("isolated RTL artifacts");
    let vectors = cases();
    let mut stimulus = format!("{}\n", vectors.len());
    for vector in &vectors {
        writeln!(
            stimulus,
            "{} {}",
            vector.pins.len(),
            u8::from(vector.phase_probe)
        )
        .expect("format vector header");
        for pins in &vector.pins {
            writeln!(stimulus, "{pins}").expect("format input pins");
        }
    }
    let input = work.join("vectors.txt");
    let output = work.join("captures.txt");
    fs::write(&input, stimulus).expect("retain reproducible pin stimulus");
    let run = Command::new("sh")
        .current_dir(&root)
        .arg("tiny_tapeout/test/run_usb_fs_capture.sh")
        .arg(&input)
        .arg(&output)
        .output()
        .expect("run the required manifest-driven Icarus/PDK regression");
    assert!(
        run.status.success(),
        "production TT capture failed:\n{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8(run.stdout).expect("runner log is UTF-8");
    assert!(
        stdout.lines().any(|line| line == "PASS"),
        "no RTL PASS verdict"
    );
    println!("{stdout}");
    let captures = fs::read_to_string(output).expect("serial SRAM capture responses");
    let rows = captures.lines().collect::<Vec<_>>();
    assert_eq!(
        rows.len(),
        vectors.len(),
        "every vector must execute on RTL"
    );
    for (index, (row, vector)) in rows.iter().zip(&vectors).enumerate() {
        let fields = row.split_whitespace().collect::<Vec<_>>();
        assert_eq!(
            fields.len(),
            FULL_SPEED_RX_WORDS + 1,
            "{} result width",
            vector.name
        );
        assert_eq!(fields[0].parse::<usize>().expect("case index"), index);
        let words = std::array::from_fn(|word| {
            u32::from_str_radix(fields[word + 1], 16).expect("known serial SRAM word")
        });
        assert_eq!(
            unpack_full_speed_rx_capture(&words),
            expected_samples(vector),
            "{}: RTL serial-host samples differ from the pin stimulus",
            vector.name
        );
        if let Some(expected) = &vector.expected {
            assert_eq!(
                &decode_full_speed_rx_capture(&words),
                expected,
                "{}: host validation of the real RTL capture",
                vector.name
            );
            println!(
                "{}: exact raw capture and host validation verified",
                vector.name
            );
        } else {
            println!("{}: exact raw sampling phase verified", vector.name);
        }
    }
}
