// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the USB 1.1 full-speed token and ACK waveforms at the CPU pins. The expected waveform
//! comes from the encoder in this file, which follows the USB 2.0 signalling rules.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use testkit::{assert_only_driven, program, run_closed_loop};

// Full-speed line levels, with D+ on bit 0 and D- on bit 1 as in usb_ls.asm. The full-speed
// idle state J has D+ high, the reverse of the low-speed J (`0b10`).
const J: u8 = 0b01;
const K: u8 = 0b10;
const SE0: u8 = 0b00;
// The target clock (`clock_hz` in `tiny_tapeout/info.yaml`) and the full-speed bit rate
// (USB 2.0 section 7.1.11, 12 Mb/s).
const CLOCK_HZ: usize = 96_000_000;
const FULL_SPEED_BPS: usize = 12_000_000;
const BIT_CYCLES: usize = 8;
// At the target clock a bit of BIT_CYCLES is exactly one full-speed bit time.
const _: () = assert!(BIT_CYCLES * FULL_SPEED_BPS == CLOCK_HZ);
// The first OUT is the fourth instruction. It is fetched in cycle 4 and drives pins_out at the
// end of cycle 7 (docs/isa.md section 4). Before that the pins hold their reset value, SE0.
const FIRST_SLOT_CYCLE: usize = 7;
// The longest packet, the token, ends at cycle 302. The rest of the trace is idle J.
const TRACE_CYCLES: usize = 400;
// PID values from USB 2.0 chapter 8, as recalled. The PID byte holds the 4-bit value in its low
// nibble and the complement in its high nibble, so ACK is 0xD2, as in usb_ls.asm.
const PID_OUT: u8 = 0b0001;
const PID_SETUP: u8 = 0b1101;
const PID_IN: u8 = 0b1001;
const PID_ACK: u8 = 0b0010;
const PID_NAK: u8 = 0b1010;
const PID_SOF: u8 = 0b0101;
// The frame number that examples/usb_fs_sof.asm sends.
const SOF_FRAME: u16 = 0x123;
const PID_STALL: u8 = 0b1110;
// The token that examples/usb_fs_token.asm sends.
const TOKEN_ADDRESS: u8 = 7;
const TOKEN_ENDPOINT: u8 = 0;

/// Returns the low `width` bits of `value`, LSB first, one bit per entry.
fn lsb_first(value: u8, width: u32) -> Vec<u8> {
    (0..width).map(|bit| (value >> bit) & 1).collect()
}

/// Returns the low `width` bits of `value`, MSB first.
fn msb_first(value: u8, width: u32) -> Vec<u8> {
    (0..width).rev().map(|bit| (value >> bit) & 1).collect()
}

/// Packs eight bits sent LSB first into a byte.
fn pack_lsb_first(bits: &[u8]) -> u8 {
    bits.iter()
        .enumerate()
        .fold(0, |byte, (bit, &value)| byte | (value << bit))
}

/// Returns the byte that carries a PID: the 4-bit PID, then its complement.
const fn pid_byte(pid: u8) -> u8 {
    pid | ((!pid & 0b1111) << 4)
}

/// Runs the CRC5 shift register over `bits`: polynomial x^5 + x^2 + 1, started at all ones (USB
/// 2.0 chapter 8, as recalled). Returns the register before the final complement.
fn crc5_register(bits: &[u8]) -> u8 {
    bits.iter().fold(0b11111, |crc, &bit| {
        let feedback = ((crc >> 4) & 1) ^ bit;
        let shifted = (crc << 1) & 0b11111;
        if feedback == 1 {
            shifted ^ 0b00101
        } else {
            shifted
        }
    })
}

/// Returns the CRC5 for an address and endpoint field: the one's complement of the register.
fn crc5(fields: &[u8]) -> u8 {
    !crc5_register(fields) & 0b11111
}

/// Returns the data bits of a token: the PID byte, the address and endpoint LSB first, then the
/// CRC5 MSB first, as recalled (the residual test below checks this order). `packet_slots` applies
/// bit stuffing and NRZI.
fn token_bits(pid: u8, address: u8, endpoint: u8) -> Vec<u8> {
    let fields = [lsb_first(address, 7), lsb_first(endpoint, 4)].concat();
    let mut bits = lsb_first(pid_byte(pid), 8);
    bits.extend(&fields);
    bits.extend(msb_first(crc5(&fields), 5));
    bits
}

/// Inserts a 0 after every six consecutive 1s, as bit stuffing does before NRZI encoding.
fn stuff(bits: &[u8]) -> Vec<u8> {
    let mut stuffed = Vec::with_capacity(bits.len());
    let mut ones = 0;
    for &bit in bits {
        stuffed.push(bit);
        ones = if bit == 1 { ones + 1 } else { 0 };
        if ones == 6 {
            stuffed.push(0);
            ones = 0;
        }
    }
    stuffed
}

/// NRZI-encodes `bits` from an idle J line: a 0 toggles the line, a 1 keeps it.
fn nrzi(bits: &[u8]) -> Vec<u8> {
    let mut line = J;
    let mut levels = Vec::with_capacity(bits.len());
    for &bit in bits {
        if bit == 0 {
            line = if line == J { K } else { J };
        }
        levels.push(line);
    }
    levels
}

/// Returns the level of each bit slot of a packet with the given data bits: an idle J slot, then
/// SYNC and the stuffed data, NRZI-encoded, then the EOP slots SE0 SE0 J.
fn packet_slots(data: &[u8]) -> Vec<u8> {
    // SYNC is 00000001 sent LSB first. NRZI-encoded it is KJKJKJKK (USB 2.0 chapter 8).
    const SYNC: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];
    let mut bits = SYNC.to_vec();
    bits.extend(stuff(data));
    let mut slots = vec![J];
    slots.extend(nrzi(&bits));
    // EOP is SE0 for two bit times, then J for one bit time (USB 2.0 chapter 7).
    slots.extend([SE0, SE0, J]);
    slots
}

/// Expands the slots to one pin value per cycle, as the CPU drives them: SE0 until the first slot,
/// then each slot for BIT_CYCLES cycles, then idle J.
fn expected_trace(slots: &[u8]) -> Vec<u8> {
    let mut trace = vec![SE0; FIRST_SLOT_CYCLE - 1];
    for &slot in slots {
        trace.extend([slot; BIT_CYCLES]);
    }
    assert!(trace.len() <= TRACE_CYCLES, "the packet outlasts the trace");
    trace.resize(TRACE_CYCLES, J);
    trace
}

/// Runs `examples/<name>.asm` and returns the pins after each cycle. Every level change must fall
/// on the bit grid, which starts at the first slot.
fn pins_trace(name: &str) -> Vec<u8> {
    let trace = run_closed_loop(&program(name), TRACE_CYCLES, |_, _| 0);
    assert_only_driven(&trace, 0b11);
    for (index, pair) in trace.windows(2).enumerate() {
        if pair[0] != pair[1] {
            let cycle = index + 2;
            assert!(
                cycle >= FIRST_SLOT_CYCLE && (cycle - FIRST_SLOT_CYCLE) % BIT_CYCLES == 0,
                "{name}: the level changes at cycle {cycle}, off the {BIT_CYCLES}-cycle bit grid"
            );
        }
    }
    trace
}

/// Fails at the first cycle where the program's pins differ from the encoder's.
fn assert_waveform(trace: &[u8], expected: &[u8]) {
    if let Some(index) = trace
        .iter()
        .zip(expected)
        .position(|(pins, want)| pins != want)
    {
        panic!(
            "cycle {} drives pins {:02b}, the encoder expects {:02b}",
            index + 1,
            trace[index],
            expected[index]
        );
    }
}

#[test]
fn token_waveform_matches_the_encoder() {
    let slots = packet_slots(&token_bits(PID_OUT, TOKEN_ADDRESS, TOKEN_ENDPOINT));
    assert_waveform(&pins_trace("usb_fs_token"), &expected_trace(&slots));
}

#[test]
fn in_waveform_matches_the_encoder() {
    let slots = packet_slots(&token_bits(PID_IN, TOKEN_ADDRESS, TOKEN_ENDPOINT));
    assert_waveform(&pins_trace("usb_fs_in"), &expected_trace(&slots));
}

#[test]
fn sof_waveform_matches_the_encoder() {
    let fields: Vec<u8> = (0..11).map(|bit| ((SOF_FRAME >> bit) & 1) as u8).collect();
    let data = [
        lsb_first(pid_byte(PID_SOF), 8),
        fields.clone(),
        msb_first(crc5(&fields), 5),
    ]
    .concat();
    assert_waveform(
        &pins_trace("usb_fs_sof"),
        &expected_trace(&packet_slots(&data)),
    );
}

#[test]
fn nak_waveform_matches_the_encoder() {
    let slots = packet_slots(&lsb_first(pid_byte(PID_NAK), 8));
    assert_waveform(&pins_trace("usb_fs_nak"), &expected_trace(&slots));
}

#[test]
fn stall_waveform_matches_the_encoder() {
    let slots = packet_slots(&lsb_first(pid_byte(PID_STALL), 8));
    assert_waveform(&pins_trace("usb_fs_stall"), &expected_trace(&slots));
}

#[test]
fn ack_waveform_matches_the_encoder() {
    let slots = packet_slots(&lsb_first(pid_byte(PID_ACK), 8));
    assert_waveform(&pins_trace("usb_fs_ack"), &expected_trace(&slots));
}

#[test]
fn stuffing_inserts_a_zero_after_six_ones() {
    assert_eq!(stuff(&[1, 1, 1, 1, 1, 1]), [1, 1, 1, 1, 1, 1, 0]);
    assert_eq!(
        stuff(&[1, 1, 1, 1, 1, 1, 1, 0, 1, 1]),
        [1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 1]
    );
}

#[test]
fn crc5_residual_is_0x0c_for_every_address_and_endpoint() {
    // A receiver that runs the CRC over the fields and then the CRC, MSB first, is left with 01100,
    // the residual as recalled from USB 2.0 chapter 8.
    for address in 0..128 {
        for endpoint in 0..16 {
            let fields = [lsb_first(address, 7), lsb_first(endpoint, 4)].concat();
            let crc = msb_first(crc5(&fields), 5);
            let received = [fields, crc].concat();
            assert_eq!(
                crc5_register(&received),
                0b01100,
                "address {address}, endpoint {endpoint}"
            );
        }
    }
}

#[test]
fn setup_token_to_address_zero_has_the_usual_wire_bytes() {
    // SETUP to address 0, endpoint 0 is 2D 00 10 on the wire, as recalled from USB captures. This
    // is not checked against the specification text.
    let bytes: Vec<u8> = token_bits(PID_SETUP, 0, 0)
        .chunks(8)
        .map(pack_lsb_first)
        .collect();
    assert_eq!(bytes, [0x2D, 0x00, 0x10]);
}
