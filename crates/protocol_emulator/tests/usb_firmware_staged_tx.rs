// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Exercises the runtime transmitter through public Brick SRAM, pins and cycle observations.

// Assertions use expect to report invalid test setup, as permitted by the repository's test rules.
#![allow(clippy::expect_used)]

use protocol_emulator::brick::{Brick, EtpuJob, FabricConfig};
use protocol_emulator::cpu::Access;
use protocol_emulator::usb::firmware::{
    FULL_SPEED_TX_BUSY, FULL_SPEED_TX_COMPLETE, FULL_SPEED_TX_MAX_BIT_SLOTS, FULL_SPEED_TX_READY,
    FULL_SPEED_TX_REQUEST_PIN, FULL_SPEED_TX_STATUS_ADDRESS, FULL_SPEED_TX_WORDS,
    FullSpeedTxBuffer, FullSpeedTxError, compile_full_speed_transmitter,
};
use protocol_emulator::usb::{DataPid, HandshakePid, TokenPid, UsbPacket};

const REQUEST: u8 = 1 << FULL_SPEED_TX_REQUEST_PIN;

// The oracle starts from wire PID bytes and uses an MSB-first polynomial CRC implementation,
// independently of UsbPacket's encoder/decoder and its reflected CRC recurrence.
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

fn byte_bits(byte: u8) -> impl Iterator<Item = bool> {
    (0..8).map(move |shift| byte & (1 << shift) != 0)
}

fn reference_slots(pid: u8, fields: impl IntoIterator<Item = bool>) -> Vec<u8> {
    let mut slots = vec![2, 1, 2, 1, 2, 1, 2, 2];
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
            slots.push(pins);
            ones = 0;
        }
    }
    slots.extend([0, 0, 1]);
    slots
}

fn reference_data(pid: u8, payload: &[u8]) -> Vec<u8> {
    let crc = reference_crc16(payload).to_le_bytes();
    reference_slots(pid, payload.iter().chain(&crc).copied().flat_map(byte_bits))
}

fn reference_token(pid: u8, fields: u16) -> Vec<u8> {
    let bits: Vec<_> = (0..11).map(|shift| fields & (1 << shift) != 0).collect();
    let mut remainder = 0x1f_u8;
    for bit in &bits {
        let feedback = (remainder & 1) ^ u8::from(*bit);
        remainder >>= 1;
        if feedback != 0 {
            remainder ^= 0x14;
        }
    }
    let crc = remainder ^ 0x1f;
    reference_slots(
        pid,
        bits.into_iter()
            .chain((0..5).map(|shift| crc & (1 << shift) != 0)),
    )
}

fn wait_ready(brick: &mut Brick) {
    brick.set_pins_in(0);
    for _ in 0..128 {
        brick
            .step()
            .expect("transmitter instructions must not trap");
        if brick.word(FULL_SPEED_TX_STATUS_ADDRESS) == u32::from(FULL_SPEED_TX_READY) {
            return;
        }
    }
    assert_eq!(
        brick.word(FULL_SPEED_TX_STATUS_ADDRESS),
        u32::from(FULL_SPEED_TX_READY),
        "lowering request must arm the SRAM mailbox"
    );
}

fn new_transmitter() -> Brick {
    let program = compile_full_speed_transmitter().expect("fixed transmitter must compile");
    assert_eq!(program.len(), 59, "staging and the bit loops must fit IMEM");
    let mut brick = Brick::new();
    brick
        .load(&program)
        .expect("transmitter must fit Brick IMEM");
    wait_ready(&mut brick);
    brick
}

#[derive(Debug)]
struct Observation {
    outputs: Vec<(u64, u8)>,
    trace: Vec<(u64, u8)>,
    requests: Vec<u64>,
    load_cycles: Vec<u64>,
    complete: u64,
    etpu_completions: usize,
}

fn transmit(
    brick: &mut Brick,
    buffer: &FullSpeedTxBuffer,
    mut drive: impl FnMut(&mut Brick),
) -> Observation {
    assert_eq!(
        brick.word(FULL_SPEED_TX_STATUS_ADDRESS),
        u32::from(FULL_SPEED_TX_READY),
        "the producer must own the mailbox before changing it"
    );
    for (address, word) in (0..FULL_SPEED_TX_STATUS_ADDRESS).zip(buffer.words()) {
        brick.set_word(address, *word);
    }
    let mut observation = Observation {
        outputs: Vec::new(),
        trace: Vec::new(),
        requests: Vec::new(),
        load_cycles: Vec::new(),
        complete: 0,
        etpu_completions: 0,
    };
    let mut load_started = [None; FULL_SPEED_TX_WORDS];
    let mut saw_busy = false;
    brick.set_pins_in(REQUEST);
    for _ in 0..2048 {
        drive(brick);
        brick.step().expect("runtime transmitter must not trap");
        let cycle = brick.cycles();
        saw_busy |= brick.word(FULL_SPEED_TX_STATUS_ADDRESS) == u32::from(FULL_SPEED_TX_BUSY);
        observation.trace.push((cycle, brick.pins_out()));
        observation.etpu_completions += usize::from(brick.etpu_done());
        if let Some(pins) = brick.cpu().last_out() {
            observation.outputs.push((cycle, pins));
        }
        if let Some(request) = brick.cpu().memory().request() {
            observation.requests.push(cycle);
            if !request.write && request.addr % 2 == 0 {
                load_started[usize::from(request.addr / 2)].get_or_insert(cycle);
            }
        }
        if let Some(Access::Load { addr, .. }) = brick.cpu().last_access() {
            let first = load_started[usize::from(addr)]
                .expect("each completed load must have issued a low-half SRAM request");
            observation.load_cycles.push(cycle - first + 1);
        }
        if brick.word(FULL_SPEED_TX_STATUS_ADDRESS) == u32::from(FULL_SPEED_TX_COMPLETE) {
            observation.complete = cycle;
            break;
        }
    }
    assert_ne!(observation.complete, 0, "bounded transfer must complete");
    assert!(
        saw_busy,
        "an accepted request must publish BUSY before COMPLETE"
    );
    for (address, word) in (0..FULL_SPEED_TX_STATUS_ADDRESS).zip(buffer.words()) {
        assert_eq!(brick.word(address), *word, "staging must not consume SRAM");
    }
    observation
}

fn assert_waveform(observation: &Observation, expected: &[u8]) {
    let data_slots = expected.len() - 3;
    let first = observation.outputs[0].0;
    let mut expected_outputs: Vec<_> = expected
        .iter()
        .take(data_slots)
        .enumerate()
        .map(|(index, pins)| {
            (
                first + u64::try_from(index).expect("bounded slot index fits") * 8,
                *pins,
            )
        })
        .collect();
    let eop = first + u64::try_from(data_slots).expect("bounded length fits") * 8;
    expected_outputs.extend([(eop, 0), (eop + 16, 1)]);
    assert_eq!(
        observation.outputs, expected_outputs,
        "every OUT, including chunk boundaries, stuffing and EOP, must have exact timing"
    );
    for &(cycle, pins) in &observation.trace {
        let expected_pins = if cycle < first || cycle >= eop + 16 {
            1
        } else {
            expected[usize::try_from((cycle - first) / 8).expect("bounded trace index fits")]
        };
        assert_eq!(
            pins, expected_pins,
            "D+/D- and unused outputs must match at cycle {cycle}"
        );
    }
    assert!(
        observation.complete >= eop + 24,
        "COMPLETE cannot precede the final eight-clock J slot"
    );
    assert!(
        observation
            .requests
            .iter()
            .all(|cycle| *cycle < first || *cycle >= eop + 24),
        "no shared-SRAM request may occur in any packet bit cell"
    );
    assert_eq!(
        observation.load_cycles.len(),
        FULL_SPEED_TX_WORDS,
        "all five words, including zeroed unused words, must be loaded at runtime"
    );
    assert!(
        observation.load_cycles.iter().all(|cycles| *cycles >= 5),
        "this is the actual stalling Brick port, not IdealMemory"
    );
}

fn acknowledge(brick: &mut Brick) {
    for _ in 0..64 {
        brick.step().expect("holding request must not trap");
        assert_eq!(brick.pins_out(), 1, "the completed packet leaves idle J");
        assert_eq!(brick.cpu().last_out(), None, "a held request cannot replay");
        assert_eq!(
            brick.word(FULL_SPEED_TX_STATUS_ADDRESS),
            u32::from(FULL_SPEED_TX_COMPLETE),
            "completion remains published until acknowledgement"
        );
    }
    wait_ready(brick);
}

#[test]
fn reference_crc_has_known_usb_check_values() {
    assert_eq!(reference_crc16(&[]), 0, "the empty DATA CRC is zero");
    assert_eq!(
        reference_crc16(b"123456789"),
        0xb4c8,
        "the independent MSB-first CRC must match the CRC-16/USB check value"
    );
}

#[test]
fn one_instruction_image_transmits_runtime_selected_packets_and_lengths() {
    let mut brick = new_transmitter();
    let payloads = [
        vec![0xff; 12],
        vec![],
        vec![0],
        vec![0xff],
        vec![0xff; 2],
        vec![0; 8],
        vec![0xff; 8],
        vec![0xa5, 0x5a, 0, 0xff, 0x7e, 0x81, 0x12, 0x34],
        vec![0; 15],
    ];
    for (pid, wire_pid) in [(DataPid::Data0, 0xc3), (DataPid::Data1, 0x4b)] {
        for payload in &payloads {
            let expected = reference_data(wire_pid, payload);
            let buffer = FullSpeedTxBuffer::new(&UsbPacket::data(pid, payload.clone()))
                .expect("bounded test DATA packet must fit the staging registers");
            assert_eq!(buffer.bit_slots(), expected.len() - 3, "stuffed length");
            let observation = transmit(&mut brick, &buffer, |_| {});
            assert_waveform(&observation, &expected);
            assert_eq!(observation.load_cycles, [5; FULL_SPEED_TX_WORDS]);
            acknowledge(&mut brick);
        }
    }
    for (pid, wire_pid) in [
        (HandshakePid::Ack, 0xd2),
        (HandshakePid::Nak, 0x5a),
        (HandshakePid::Stall, 0x1e),
    ] {
        let buffer = FullSpeedTxBuffer::new(&UsbPacket::handshake(pid))
            .expect("runtime-selected handshake must fit");
        let observation = transmit(&mut brick, &buffer, |_| {});
        assert_waveform(&observation, &reference_slots(wire_pid, []));
        acknowledge(&mut brick);
    }
    for (pid, wire_pid) in [
        (TokenPid::Out, 0xe1),
        (TokenPid::In, 0x69),
        (TokenPid::Setup, 0x2d),
    ] {
        let packet = UsbPacket::token(pid, 127, 15).expect("token fields fit");
        let buffer = FullSpeedTxBuffer::new(&packet).expect("token fits staging");
        let observation = transmit(&mut brick, &buffer, |_| {});
        assert_waveform(&observation, &reference_token(wire_pid, 0x7ff));
        acknowledge(&mut brick);
    }
    let sof = UsbPacket::sof(0x456).expect("SOF frame fits");
    let observation = transmit(
        &mut brick,
        &FullSpeedTxBuffer::new(&sof).expect("SOF fits staging"),
        |_| {},
    );
    assert_waveform(&observation, &reference_token(0xa5, 0x456));
    acknowledge(&mut brick);
}

#[test]
fn exactly_full_staging_buffer_runs_and_the_next_bit_is_rejected() {
    let payload = [
        0xac, 0xaf, 0x3f, 0xf5, 0x3b, 0xfe, 0xda, 0x13, 0x9a, 0xab, 0x4f, 0x55, 0xc0, 0x2c, 0x21,
    ];
    let expected = reference_data(0xc3, &payload);
    assert_eq!(
        expected.len() - 3,
        155,
        "independent exact-capacity fixture"
    );
    let buffer = FullSpeedTxBuffer::new(&UsbPacket::data(DataPid::Data0, payload.to_vec()))
        .expect("exactly 155 NRZI samples must fit");
    assert_eq!(buffer.bit_slots(), FULL_SPEED_TX_MAX_BIT_SLOTS);
    assert!(
        buffer.words().iter().all(|word| word & (1 << 31) != 0),
        "each full word preserves its top-bit sentinel through 32-bit SRAM loads"
    );
    let mut brick = new_transmitter();
    let observation = transmit(&mut brick, &buffer, |_| {});
    assert_waveform(&observation, &expected);
    println!(
        "full buffer: {} NRZI slots, load EX cycles {:?}, first OUT {}, COMPLETE {}",
        buffer.bit_slots(),
        observation.load_cycles,
        observation.outputs[0].0,
        observation.complete
    );

    let too_long = [
        0xfd, 0xa5, 0xff, 0xff, 0x67, 0x70, 0x04, 0xae, 0xa2, 0xa4, 0x12, 0x4b, 0x83, 0x4f, 0xc2,
    ];
    assert_eq!(
        reference_data(0xc3, &too_long).len() - 3,
        156,
        "independent one-bit-over-capacity fixture"
    );
    assert_eq!(
        FullSpeedTxBuffer::new(&UsbPacket::data(DataPid::Data0, too_long.to_vec())),
        Err(FullSpeedTxError::TooManyBitSlots {
            bit_slots: 156,
            capacity: 155,
        }),
        "capacity is checked after CRC and bit stuffing, without truncation"
    );
}

#[test]
fn high_speed_only_pids_are_rejected_before_staging() {
    let packets = [
        UsbPacket::token(TokenPid::Ping, 1, 0).expect("PING fields fit"),
        UsbPacket::data(DataPid::Data2, vec![]),
        UsbPacket::data(DataPid::Mdata, vec![]),
        UsbPacket::handshake(HandshakePid::Nyet),
    ];
    for packet in &packets {
        assert_eq!(
            FullSpeedTxBuffer::new(packet),
            Err(FullSpeedTxError::UnsupportedPacket),
            "a host-encoded waveform must not silently admit High-Speed-only PIDs"
        );
    }
}

#[test]
fn ready_wait_neither_loads_the_mailbox_nor_emits_a_packet() {
    let mut brick = new_transmitter();
    brick.set_word(0, 0xffff_ffff);
    for _ in 0..200 {
        brick.step().expect("waiting for a request must not trap");
        assert_eq!(brick.pins_out(), 1, "READY holds idle J");
        assert_eq!(brick.cpu().last_out(), None, "no request means no packet");
        if let Some(request) = brick.cpu().memory().request() {
            assert!(
                request.write && request.addr / 2 == FULL_SPEED_TX_STATUS_ADDRESS,
                "READY may finish its status store but must not access the waveform buffer"
            );
        }
    }
}

#[test]
fn arbitration_changes_staging_latency_but_not_any_packet_bit_cell() {
    let program = compile_full_speed_transmitter().expect("transmitter compiles");
    let job = EtpuJob {
        base: 32,
        stream_addr: 34,
        stream_count: 16,
        result_addr: 60,
    };
    let mut brick = Brick::with_job(job);
    brick.load(&program).expect("transmitter fits");
    let mut config = FabricConfig::default();
    config.route_ext(0, 1);
    config.route_int(0, 2);
    config.route_int(1, 3);
    config.route_int(2, 4);
    brick
        .load_config(&config)
        .expect("fabric configuration must not trap the CPU");
    wait_ready(&mut brick);
    // The serial client repeatedly writes physical word 58, outside the CPU mailbox and eTPU result.
    let command = (1_u32 << 22) | (58 << 16) | 0xbeef;
    for shift in (0..23).rev() {
        let bit = u8::try_from((command >> shift) & 1).expect("serial bit fits");
        brick.set_ext_in(4 | (bit << 1));
        brick.step().expect("serial command staging must not trap");
    }
    brick.set_ext_in(0);
    brick.step().expect("finish shifting before GO");

    let payload = vec![0xff; 8];
    let buffer = FullSpeedTxBuffer::new(&UsbPacket::data(DataPid::Data1, payload.clone()))
        .expect("eight-byte DATA fits staging");
    let observation = transmit(&mut brick, &buffer, |target| {
        let clock = target.cycles();
        let etpu_start = u8::from(clock % 16 == 0);
        let serial_go = if clock % 8 < 4 { 8 } else { 0 };
        target.set_ext_in(etpu_start | serial_go);
    });
    assert_waveform(&observation, &reference_data(0x4b, &payload));
    assert!(
        observation.load_cycles.iter().any(|cycles| *cycles > 5),
        "real round-robin contention must have stalled at least one staging load"
    );
    assert!(
        observation.etpu_completions > 0,
        "the eTPU must actually execute competing SRAM work during the packet"
    );
    assert_eq!(
        brick.sram(58),
        0xbeef,
        "the competing eFPGA client must write SRAM"
    );
    println!(
        "contended staging: load EX cycles {:?}, eTPU completions {}, first OUT {}, COMPLETE {}",
        observation.load_cycles,
        observation.etpu_completions,
        observation.outputs[0].0,
        observation.complete
    );
    acknowledge(&mut brick);
}
