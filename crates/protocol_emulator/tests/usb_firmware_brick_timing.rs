// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Measures the real SRAM path and preserves the legacy receiver's IdealMemory-only boundary.

// Assertions use expect for invalid test setup, as permitted by the repository's test rules.
#![allow(clippy::expect_used)]

use protocol_emulator::brick::Brick;
use protocol_emulator::cpu::Access;
use protocol_emulator::isa::{Cond, Instr};
use protocol_emulator::usb::PacketError;
use protocol_emulator::usb::firmware::{
    FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS, FirmwareReceiveError,
    compile_full_speed_handshake_receiver, decode_full_speed_capture,
};

#[test]
fn uncontended_brick_load_and_store_each_take_five_ex_cycles() {
    let instructions = [
        Instr::Ldi { reg: 0, imm: 0x5a },
        Instr::Store { reg: 0, addr: 0 },
        Instr::Load { reg: 1, addr: 0 },
        Instr::Jmp {
            cond: Cond::Always,
            pin: 0,
            addr: 3,
        },
    ];
    let words: Vec<_> = instructions
        .iter()
        .map(|instruction| instruction.encode().expect("probe instruction must encode"))
        .collect();
    let mut brick = Brick::new();
    brick.load(&words).expect("timing probe fits IMEM");
    let mut first_store_request = None;
    let mut first_load_request = None;
    let mut durations = Vec::new();
    for _ in 0..40 {
        brick.step().expect("memory probe must not trap");
        let cycle = brick.cycles();
        if let Some(request) = brick.cpu().memory().request() {
            if request.write {
                first_store_request.get_or_insert(cycle);
            } else {
                first_load_request.get_or_insert(cycle);
            }
        }
        match brick.cpu().last_access() {
            Some(Access::Store {
                addr: 0,
                value: 0x5a,
            }) => durations
                .push(cycle - first_store_request.expect("store must first request SRAM") + 1),
            Some(Access::Load {
                addr: 0,
                value: 0x5a,
            }) => durations
                .push(cycle - first_load_request.expect("load must first request SRAM") + 1),
            access => assert_eq!(access, None, "only the two probe accesses may complete"),
        }
    }
    assert_eq!(
        durations,
        [5, 5],
        "two SRAM halves each return two cycles after grant"
    );
    assert_eq!(
        brick.cpu().reg(1),
        0x5a,
        "the measured load must read real stored data"
    );
    println!(
        "uncontended Brick EX cycles: store {}, load {}",
        durations[0], durations[1]
    );
}

#[test]
fn legacy_per_sample_store_receiver_is_not_full_speed_on_brick() {
    const ACK: [u8; 19] = [2, 1, 2, 1, 2, 1, 2, 2, 1, 1, 2, 1, 1, 2, 2, 2, 0, 0, 1];
    const IDLE_CLOCKS: usize = 48;
    let program = compile_full_speed_handshake_receiver().expect("legacy capture compiles");
    let mut brick = Brick::new();
    brick
        .load(&program)
        .expect("bounded legacy receiver fits IMEM");
    let mut stores = Vec::new();
    for cycle in 0..400 {
        let pins = if cycle < IDLE_CLOCKS {
            1
        } else {
            ACK.get((cycle - IDLE_CLOCKS) / 8).copied().unwrap_or(1)
        };
        brick.set_pins_in(pins);
        brick
            .step()
            .expect("legacy receiver instructions must not trap");
        if let Some(Access::Store { addr, value }) = brick.cpu().last_access()
            && addr < FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS
        {
            stores.push((brick.cycles(), value));
        }
    }
    assert_eq!(
        stores.len(),
        ACK.len(),
        "the one-shot receiver still completes"
    );
    assert!(
        stores.windows(2).all(|pair| pair[1].0 - pair[0].0 == 12),
        "a five-cycle store changes the legacy eight-clock sample spacing to twelve"
    );
    let captured: Vec<_> = (0..FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS)
        .map(|address| u8::try_from(brick.word(address)).expect("captured pins fit one byte"))
        .collect();
    assert_ne!(
        captured, ACK,
        "the SRAM stalls must not be presented as line-rate reception"
    );
    assert_eq!(
        decode_full_speed_capture(&captured),
        Err(FirmwareReceiveError::Packet(PacketError::InvalidFraming)),
        "the missed EOP is not a successful runtime receive"
    );
    assert_eq!(
        brick.word(FULL_SPEED_HANDSHAKE_COMPLETE_ADDRESS),
        1,
        "capture completion by itself is not evidence of correct line timing"
    );
    println!(
        "legacy Brick capture: {} samples, {} clocks between samples (FS requires 8)",
        stores.len(),
        stores[1].0 - stores[0].0
    );
}
