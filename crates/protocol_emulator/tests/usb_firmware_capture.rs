// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Exercises register-staged Full-Speed capture through the real Brick and SRAM port.

// Test setup and helpers use expect/panic to report assertion failures.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::brick::{Brick, EtpuJob, FabricConfig};
use protocol_emulator::cpu::Access;
use protocol_emulator::usb::firmware::{
    FULL_SPEED_RX_ARMED_PIN, FULL_SPEED_RX_CAPTURE_SLOTS, FULL_SPEED_RX_COMPLETE,
    FULL_SPEED_RX_STATUS_ADDRESS, FULL_SPEED_RX_WORDS, FirmwareReceiveError,
    compile_full_speed_receiver, decode_full_speed_rx_capture, unpack_full_speed_rx_capture,
};
use protocol_emulator::usb::{DataPid, HandshakePid, PacketError, TokenPid, UsbPacket};

const BIT_CLOCKS: usize = 8;
const ARMED: u8 = 1 << FULL_SPEED_RX_ARMED_PIN;

fn install_receiver(brick: &mut Brick) {
    let program = compile_full_speed_receiver().expect("the receiver source must assemble");
    assert_eq!(program.len(), 63, "the sampler must fit the 64-word IMEM");
    brick
        .load(&program)
        .expect("the receiver must fit Brick IMEM");
    for addr in 0..FULL_SPEED_RX_STATUS_ADDRESS {
        brick.set_word(addr, 0xfeed_beef);
    }
    brick.set_word(FULL_SPEED_RX_STATUS_ADDRESS, 0);
    brick.set_pins_in(1);
}

fn wait_armed(brick: &mut Brick) {
    brick.set_pins_in(1);
    for _ in 0..128 {
        brick.step().expect("receiver startup must not trap");
        if brick.pins_out() == ARMED {
            break;
        }
    }
    assert_eq!(brick.pins_out(), ARMED, "output 7 must announce arming");
    for _ in 0..8 {
        brick.step().expect("idle wait must not trap");
    }
    assert_eq!(brick.word(FULL_SPEED_RX_STATUS_ADDRESS), 0);
}

fn receiver() -> Brick {
    let mut brick = Brick::new();
    install_receiver(&mut brick);
    wait_armed(&mut brick);
    brick
}

#[derive(Debug)]
struct Capture {
    words: [u32; FULL_SPEED_RX_WORDS],
    store_cycles: Vec<u64>,
    etpu_completions: usize,
}

fn capture(
    brick: &mut Brick,
    slots: &[u8],
    phase_probe: bool,
    mut background: impl FnMut(&mut Brick),
) -> Capture {
    assert_eq!(slots.first(), Some(&2), "the start edge must be K");
    let mut starts = [None; FULL_SPEED_RX_WORDS];
    let mut durations = Vec::new();
    let mut etpu_completions = 0;
    let mut completed = false;
    for clock in 0..4096 {
        let index = clock / BIT_CLOCKS;
        let slot = slots.get(index).copied().unwrap_or(1);
        let pins = if phase_probe && clock % BIT_CLOCKS != 4 && clock != 0 {
            slot ^ 3
        } else {
            slot
        };
        let unrelated = u8::try_from((clock % 64) << 2).expect("upper input bits fit");
        brick.set_pins_in(pins | unrelated);
        background(brick);
        brick.step().expect("capture must not trap");
        etpu_completions += usize::from(brick.etpu_done());
        assert_eq!(
            brick.pins_out(),
            ARMED,
            "the capture must not drive USB pins"
        );
        if let Some(request) = brick.cpu().memory().request() {
            assert!(
                clock >= FULL_SPEED_RX_CAPTURE_SLOTS * BIT_CLOCKS,
                "no CPU SRAM request may overlap any sampled bit slot"
            );
            assert!(request.write, "capture never loads SRAM");
            if request.addr < FULL_SPEED_RX_STATUS_ADDRESS * 2 && request.addr % 2 == 0 {
                starts[usize::from(request.addr / 2)].get_or_insert(brick.cycles());
            }
        }
        if let Some(Access::Store { addr, .. }) = brick.cpu().last_access()
            && addr < FULL_SPEED_RX_STATUS_ADDRESS
        {
            let start = starts[usize::from(addr)].expect("each store must first request SRAM");
            durations.push(brick.cycles() - start + 1);
        }
        if brick.word(FULL_SPEED_RX_STATUS_ADDRESS) == FULL_SPEED_RX_COMPLETE {
            completed = true;
            break;
        }
    }
    assert!(
        completed,
        "the bounded capture must eventually be published"
    );
    assert_eq!(
        durations.len(),
        FULL_SPEED_RX_WORDS,
        "publish follows all six complete stores"
    );
    let words =
        std::array::from_fn(|index| brick.word(u8::try_from(index).expect("capture address fits")));
    Capture {
        words,
        store_cycles: durations,
        etpu_completions,
    }
}

#[test]
fn samples_both_pins_at_each_bit_center_including_register_boundaries() {
    let mut slots: Vec<_> = (0..FULL_SPEED_RX_CAPTURE_SLOTS)
        .map(|index| u8::try_from((index * 3 + index / 7) % 4).expect("pin state fits"))
        .collect();
    slots[0] = 2;
    let mut brick = receiver();
    let result = capture(&mut brick, &slots, true, |_| {});
    assert_eq!(
        unpack_full_speed_rx_capture(&result.words).as_slice(),
        slots,
        "each input must be sampled at phase four, exactly eight clocks apart"
    );
    assert!(
        result.words.iter().all(|word| word & 0x8000_0001 == 0),
        "each packed word leaves bits 31 and 0 clear"
    );
    assert_eq!(result.store_cycles, [5; FULL_SPEED_RX_WORDS]);
    assert_eq!(result.etpu_completions, 0);
}

#[derive(Debug)]
struct Wire {
    slots: Vec<u8>,
    stuffed: Vec<usize>,
}

fn byte_bits(byte: u8) -> impl Iterator<Item = bool> {
    (0..8).map(move |shift| byte & (1 << shift) != 0)
}

// Wire fixtures use an MSB-first polynomial CRC, not the codec's reflected recurrence.
fn reference_crc16(payload: &[u8]) -> u16 {
    let mut remainder = 0xffff_u16;
    for byte in payload {
        for shift in 0..8 {
            let feedback = (remainder >> 15) ^ u16::from((byte >> shift) & 1);
            remainder <<= 1;
            if feedback != 0 {
                remainder ^= 0x8005;
            }
        }
    }
    !remainder.reverse_bits()
}

fn reference_crc5(fields: u16) -> u8 {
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

fn wire(pid: u8, fields: impl IntoIterator<Item = bool>) -> Wire {
    let mut slots = vec![2, 1, 2, 1, 2, 1, 2, 2];
    let mut stuffed = Vec::new();
    let mut pins = 2;
    let mut ones = 0;
    for bit in byte_bits(pid).chain(fields) {
        if bit {
            ones += 1;
        } else {
            pins ^= 3;
            ones = 0;
        }
        slots.push(pins);
        if ones == 6 {
            pins ^= 3;
            stuffed.push(slots.len());
            slots.push(pins);
            ones = 0;
        }
    }
    slots.extend([0, 0, 1]);
    Wire { slots, stuffed }
}

fn data_wire(pid: u8, payload: &[u8], corrupt_crc: u16) -> Wire {
    let crc = (reference_crc16(payload) ^ corrupt_crc).to_le_bytes();
    wire(pid, payload.iter().copied().chain(crc).flat_map(byte_bits))
}

fn token_wire(pid: u8, fields: u16, corrupt_crc: u8) -> Wire {
    let crc = reference_crc5(fields) ^ corrupt_crc;
    wire(
        pid,
        (0..11)
            .map(|shift| fields & (1 << shift) != 0)
            .chain((0..5).map(|shift| crc & (1 << shift) != 0)),
    )
}

fn capture_packet(slots: &[u8]) -> Capture {
    let mut brick = receiver();
    let result = capture(&mut brick, slots, false, |_| {});
    let expected: [u8; FULL_SPEED_RX_CAPTURE_SLOTS] =
        std::array::from_fn(|index| slots.get(index).copied().unwrap_or(1));
    assert_eq!(
        unpack_full_speed_rx_capture(&result.words),
        expected,
        "real SRAM must retain the received prefix, including malformed pin states"
    );
    result
}

fn receive(slots: &[u8]) -> Result<UsbPacket, FirmwareReceiveError> {
    decode_full_speed_rx_capture(&capture_packet(slots).words)
}

#[test]
fn independent_crc_fixtures_match_usb_check_values() {
    assert_eq!(reference_crc16(&[]), 0, "empty DATA CRC");
    assert_eq!(reference_crc16(b"123456789"), 0xb4c8, "CRC-16/USB check");
    assert_eq!(reference_crc5(0), 2, "zero-address endpoint-zero token CRC");
}

#[test]
fn one_image_captures_runtime_handshakes_tokens_sof_and_stuffed_data() {
    for (pid, byte) in [
        (HandshakePid::Ack, 0xd2),
        (HandshakePid::Nak, 0x5a),
        (HandshakePid::Stall, 0x1e),
    ] {
        assert_eq!(
            receive(&wire(byte, []).slots),
            Ok(UsbPacket::handshake(pid)),
            "the firmware must capture the runtime-selected handshake"
        );
    }
    for (pid, byte) in [
        (TokenPid::Out, 0xe1),
        (TokenPid::In, 0x69),
        (TokenPid::Setup, 0x2d),
    ] {
        for (address, endpoint) in [(0, 0), (7, 2), (127, 15)] {
            let fields = u16::from(address) | (u16::from(endpoint) << 7);
            assert_eq!(
                receive(&token_wire(byte, fields, 0).slots),
                Ok(UsbPacket::token(pid, address, endpoint).expect("token fields fit")),
                "host validation of the CPU capture must check all token fields and CRC5"
            );
        }
    }
    for frame in [0, 0x456, 0x7ff] {
        assert_eq!(
            receive(&token_wire(0xa5, frame, 0).slots),
            Ok(UsbPacket::sof(frame).expect("frame fits")),
            "SOF uses the same capture image, not a precompiled waveform"
        );
    }
    for (pid, byte) in [(DataPid::Data0, 0xc3), (DataPid::Data1, 0x4b)] {
        for payload in [
            vec![],
            vec![0],
            vec![0xff],
            vec![0xff; 2],
            vec![0xff; 5],
            vec![0xa5, 0x5a, 0, 0x7e, 0x81],
        ] {
            assert_eq!(
                receive(&data_wire(byte, &payload, 0).slots),
                Ok(UsbPacket::data(pid, payload)),
                "host validation must recover DATA0/DATA1, stuffing and CRC16 from real CPU samples"
            );
        }
    }
}

#[test]
fn host_validation_rejects_bad_pid_and_unsupported_pid_in_real_captures() {
    assert_eq!(
        receive(&wire(0xd3, []).slots),
        Err(FirmwareReceiveError::Packet(
            PacketError::InvalidPidComplement(0xd3)
        )),
        "a sampled PID with a bad complement must not be accepted"
    );
    assert_eq!(
        receive(&wire(0xf0, []).slots),
        Err(FirmwareReceiveError::Packet(PacketError::UnsupportedPid(0))),
        "a complemented but unsupported PID must not be accepted"
    );
}

#[test]
fn host_validation_rejects_bad_crc5_and_crc16_in_real_captures() {
    assert!(
        matches!(
            receive(&token_wire(0xe1, 0x287, 1).slots),
            Err(FirmwareReceiveError::Packet(
                PacketError::Crc5Mismatch { .. }
            ))
        ),
        "corrupted token CRC5 must survive capture and fail validation"
    );
    assert!(
        matches!(
            receive(&data_wire(0xc3, &[0xff, 0x5a, 0xa5], 1).slots),
            Err(FirmwareReceiveError::Packet(
                PacketError::Crc16Mismatch { .. }
            ))
        ),
        "corrupted DATA CRC16 must survive capture and fail validation"
    );
}

#[test]
fn host_validation_rejects_nonzero_and_missing_stuffed_bits_in_real_captures() {
    let mut corrupted = data_wire(0xc3, &[0xff; 4], 0);
    let index = corrupted.stuffed[0];
    corrupted.slots[index] = corrupted.slots[index - 1];
    assert_eq!(
        receive(&corrupted.slots),
        Err(FirmwareReceiveError::Packet(PacketError::InvalidStuffedBit)),
        "a stuffed slot that does not toggle must be rejected"
    );

    let mut missing = vec![2, 1, 2, 1, 2, 1, 2, 2];
    let mut pins = 2;
    // DATA0's PID ends in two ones; four more require a stuffed zero before EOP.
    for bit in byte_bits(0xc3).chain([true; 4]) {
        if !bit {
            pins ^= 3;
        }
        missing.push(pins);
    }
    missing.extend([0, 0, 1]);
    assert_eq!(
        receive(&missing),
        Err(FirmwareReceiveError::Packet(PacketError::MissingStuffedBit)),
        "EOP cannot replace a required stuffed zero"
    );
}

#[test]
fn malformed_sync_se0_and_se1_are_not_normalized_into_valid_packets() {
    let ack = wire(0xd2, []).slots;
    let mut bad_sync = ack.clone();
    bad_sync[2] ^= 3;
    assert_eq!(
        receive(&bad_sync),
        Err(FirmwareReceiveError::Packet(PacketError::InvalidSync)),
        "sampling is not permission to ignore an invalid SYNC"
    );
    let mut se1 = ack.clone();
    se1[3] = 3;
    assert_eq!(
        receive(&se1),
        Err(FirmwareReceiveError::InvalidLineState { index: 3, pins: 3 }),
        "both differential inputs high must remain distinguishable from J and K"
    );
    for eop in [[0, 1, 1], [0, 0, 2], [0, 0, 0]] {
        let mut malformed = ack[..ack.len() - 3].to_vec();
        malformed.extend(eop);
        assert_eq!(
            receive(&malformed),
            Err(FirmwareReceiveError::Packet(PacketError::InvalidFraming)),
            "EOP must be exactly two sampled SE0 slots followed by J: {eop:?}"
        );
    }
    for offset in [1, 2] {
        let mut malformed = ack.clone();
        let index = malformed.len() - 3 + offset;
        malformed[index] = 3;
        assert_eq!(
            receive(&malformed),
            Err(FirmwareReceiveError::InvalidLineState { index, pins: 3 }),
            "SE1 inside EOP must be reported rather than hidden by framing validation"
        );
    }
}

#[test]
fn host_validation_stops_at_first_eop_and_ignores_later_bus_activity() {
    let mut slots = wire(0xd2, []).slots;
    slots.extend([3, 0, 2, 1, 3, 3]);
    assert_eq!(
        receive(&slots),
        Ok(UsbPacket::handshake(HandshakePid::Ack)),
        "later traffic in the fixed window is not part of the first packet"
    );
}

#[test]
fn complete_eop_in_final_slot_fits_but_partial_or_absent_eop_overflows() {
    let payload = [0, 0xfe, 0xff, 0xff, 0xff, 0xff];
    let boundary = data_wire(0xc3, &payload, 0).slots;
    assert_eq!(
        boundary.len(),
        FULL_SPEED_RX_CAPTURE_SLOTS,
        "exact-capacity fixture"
    );
    assert_eq!(
        receive(&boundary),
        Ok(UsbPacket::data(DataPid::Data0, payload.to_vec())),
        "the final J may occupy the very last capture slot"
    );
    for extra in 1..=3 {
        let mut truncated = boundary.clone();
        truncated.splice(boundary.len() - 3..boundary.len() - 3, vec![1; extra]);
        assert_eq!(
            receive(&truncated),
            Err(FirmwareReceiveError::CaptureWindowExceeded {
                capacity: FULL_SPEED_RX_CAPTURE_SLOTS,
            }),
            "capture must not invent the missing EOP slot(s): {extra} beyond capacity"
        );
    }
    let mut malformed = boundary.clone();
    malformed.splice(boundary.len() - 3..boundary.len() - 3, [1]);
    malformed[FULL_SPEED_RX_CAPTURE_SLOTS - 1] = 1;
    assert_eq!(
        receive(&malformed),
        Err(FirmwareReceiveError::Packet(PacketError::InvalidFraming)),
        "a known-invalid second EOP slot is framing failure, not overflow"
    );
}

#[test]
fn overlong_packet_is_bounded_without_writing_past_the_capture_mailbox() {
    let slots = data_wire(0xc3, &[0xff; 8], 0).slots;
    assert!(
        slots.len() > FULL_SPEED_RX_CAPTURE_SLOTS,
        "overflow fixture"
    );
    let mut brick = receiver();
    brick.set_word(FULL_SPEED_RX_STATUS_ADDRESS + 1, 0xcafe_babe);
    let result = capture(&mut brick, &slots, false, |_| {});
    assert_eq!(
        unpack_full_speed_rx_capture(&result.words).as_slice(),
        &slots[..FULL_SPEED_RX_CAPTURE_SLOTS],
        "overflow must retain the entire bounded prefix without wrapping"
    );
    assert_eq!(
        decode_full_speed_rx_capture(&result.words),
        Err(FirmwareReceiveError::CaptureWindowExceeded {
            capacity: FULL_SPEED_RX_CAPTURE_SLOTS,
        }),
        "COMPLETE reports raw capture, not packet validity or a synthesized EOP"
    );
    assert_eq!(
        brick.word(FULL_SPEED_RX_STATUS_ADDRESS + 1),
        0xcafe_babe,
        "the first word beyond the capture mailbox must remain untouched"
    );
}

#[test]
fn receiver_waits_for_idle_then_start_and_does_not_rearm_after_completion() {
    let mut brick = Brick::new();
    install_receiver(&mut brick);
    brick.set_pins_in(2);
    for _ in 0..200 {
        brick
            .step()
            .expect("waiting for initial idle must not trap");
        assert_eq!(
            brick.cpu().memory().request(),
            None,
            "K before idle cannot start sampling"
        );
        assert_eq!(brick.word(FULL_SPEED_RX_STATUS_ADDRESS), 0);
    }
    wait_armed(&mut brick);
    for _ in 0..1000 {
        brick.step().expect("waiting for a start must not trap");
        assert_eq!(
            brick.cpu().memory().request(),
            None,
            "idle cannot publish a capture"
        );
        assert_eq!(brick.word(FULL_SPEED_RX_STATUS_ADDRESS), 0);
    }
    let result = capture(&mut brick, &wire(0xd2, []).slots, false, |_| {});
    for _ in 0..16 {
        brick.step().expect("the status store must drain");
    }
    for clock in 0..1000 {
        brick.set_pins_in(if clock % 16 < 8 { 2 } else { 1 });
        brick.step().expect("the one-shot park loop must not trap");
        assert_eq!(
            brick.cpu().last_access(),
            None,
            "subsequent traffic must not overwrite the capture"
        );
        assert_eq!(brick.cpu().memory().request(), None);
        assert_eq!(
            brick.word(FULL_SPEED_RX_STATUS_ADDRESS),
            FULL_SPEED_RX_COMPLETE
        );
    }
    let retained =
        std::array::from_fn(|index| brick.word(u8::try_from(index).expect("address fits")));
    assert_eq!(
        result.words, retained,
        "one-shot capture is retained until reset"
    );
}

#[test]
fn real_etpu_and_serial_contention_delay_stores_but_not_sampling() {
    let job = EtpuJob {
        base: 32,
        stream_addr: 34,
        stream_count: 16,
        result_addr: 60,
    };
    let mut brick = Brick::with_job(job);
    install_receiver(&mut brick);
    let mut config = FabricConfig::default();
    config.route_ext(0, 1);
    config.route_int(0, 2);
    config.route_int(1, 3);
    config.route_int(2, 4);
    brick
        .load_config(&config)
        .expect("fabric configuration must run without a trap");
    // Physical word 58 is outside both the capture mailbox and the eTPU result.
    let command = (1_u32 << 22) | (58 << 16) | 0xbeef;
    for shift in (0..23).rev() {
        let bit = u8::try_from((command >> shift) & 1).expect("serial bit fits");
        brick.set_ext_in(4 | (bit << 1));
        brick.step().expect("serial command staging must not trap");
    }
    brick.set_ext_in(0);
    brick.step().expect("serial shift must finish before GO");
    wait_armed(&mut brick);
    let payload = [0xff; 5];
    let slots = data_wire(0x4b, &payload, 0).slots;
    let result = capture(&mut brick, &slots, false, |target| {
        let clock = target.cycles();
        let etpu_start = u8::from(clock % 16 == 0);
        let serial_go = if clock % 8 < 4 { 8 } else { 0 };
        target.set_ext_in(etpu_start | serial_go);
    });
    assert_eq!(
        decode_full_speed_rx_capture(&result.words),
        Ok(UsbPacket::data(DataPid::Data1, payload.to_vec())),
        "concurrent SRAM traffic must not corrupt a sampled packet"
    );
    assert!(
        result.etpu_completions > 0,
        "the real eTPU must have run competing jobs"
    );
    assert_eq!(
        brick.sram(58),
        0xbeef,
        "the real serial client must have written SRAM"
    );
    assert!(
        result.store_cycles.iter().any(|cycles| *cycles > 5),
        "the arbiter must actually stall at least one capture store"
    );
    println!(
        "contended capture store EX cycles: {:?}; eTPU completions: {}",
        result.store_cycles, result.etpu_completions
    );
}
