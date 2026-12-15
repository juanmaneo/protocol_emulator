// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public compiler/receiver boundaries adjacent to defensive, unreachable error paths.

// Invalid fixtures and failed public API calls must produce descriptive test failures.
#![allow(clippy::expect_used)]

use protocol_emulator::cpu::Cpu;
use protocol_emulator::isa::{Cond, IMEM_WORDS, Instr, decode};
use protocol_emulator::usb::firmware::{
    FirmwareError, FirmwareReceiveError, compile_full_speed_handshake_receiver,
    compile_full_speed_packet, compile_low_speed_packet, decode_full_speed_capture,
};
use protocol_emulator::usb::{
    DataPid, FULL_SPEED_CLOCKS_PER_BIT, HandshakePid, LOW_SPEED_CLOCKS_PER_BIT, LineState,
    PacketError, TokenPid, UsbPacket,
};

const fn pins(state: LineState, low_speed: bool) -> u8 {
    match (state, low_speed) {
        (LineState::J, false) | (LineState::K, true) => 1,
        (LineState::K, false) | (LineState::J, true) => 2,
        (LineState::Se0, _) => 0,
    }
}

#[test]
fn exactly_full_program_encodes_address_63_and_executes_its_park_loop() {
    // This one-byte packet needs exactly thirty OUT/DLY pairs, plus setup and JMP.
    let packet = UsbPacket::data(DataPid::Data0, vec![0x03]);
    for low_speed in [false, true] {
        let (program, clocks) = if low_speed {
            (
                compile_low_speed_packet(&packet).expect("64-word Low-Speed packet must fit"),
                LOW_SPEED_CLOCKS_PER_BIT,
            )
        } else {
            (
                compile_full_speed_packet(&packet).expect("64-word Full-Speed packet must fit"),
                FULL_SPEED_CLOCKS_PER_BIT,
            )
        };
        assert_eq!(
            program.len(),
            IMEM_WORDS,
            "the fixture must fill IMEM exactly"
        );
        assert_eq!(
            decode(program[IMEM_WORDS - 1]),
            Ok(Instr::Jmp {
                cond: Cond::Always,
                pin: 0,
                addr: 63,
            }),
            "the terminal jump must use the last legal six-bit address"
        );
        for &word in &program {
            let instruction = decode(word).expect("every generated instruction must be legal");
            assert_eq!(
                instruction.encode(),
                Ok(word),
                "generated fields must round-trip without truncation"
            );
        }
        let mut cpu = Cpu::<2>::new();
        cpu.load(&program).expect("exactly-full program must load");
        cpu.run(6).expect("compiler setup must execute");
        for state in packet.full_speed_line_states() {
            for _ in 0..clocks {
                cpu.step().expect("generated waveform must not trap");
                assert_eq!(cpu.pins_out(), pins(state, low_speed), "bit-cell timing");
            }
        }
        for _ in 0..128 {
            cpu.step()
                .expect("terminal jump must not fall through or trap");
            assert_eq!(cpu.pins_out(), pins(LineState::J, low_speed), "parked idle");
            assert_eq!(cpu.last_out(), None, "park loop must not retransmit");
            assert_eq!(
                cpu.last_access(),
                None,
                "packet compiler must not access SRAM"
            );
        }
    }
}

#[test]
fn first_unrepresentable_program_reports_exact_size_at_both_line_rates() {
    // A zero byte changes the waveform to thirty-one runs: 66 words, not a bad JMP.
    let packet = UsbPacket::data(DataPid::Data0, vec![0]);
    for result in [
        compile_full_speed_packet(&packet),
        compile_low_speed_packet(&packet),
    ] {
        assert_eq!(
            result,
            Err(FirmwareError::ProgramTooLong {
                words: 66,
                capacity: IMEM_WORDS,
            }),
            "the size guard must precede jump-address encoding"
        );
    }
}

#[test]
fn all_high_speed_only_pids_are_rejected_before_size_or_timing_checks() {
    let packets = [
        UsbPacket::token(TokenPid::Ping, 127, 15).expect("PING fields are valid"),
        UsbPacket::data(DataPid::Data2, vec![0; 1024]),
        UsbPacket::data(DataPid::Mdata, vec![0xff; 1024]),
        UsbPacket::handshake(HandshakePid::Nyet),
    ];
    for packet in packets {
        assert_eq!(
            compile_full_speed_packet(&packet),
            Err(FirmwareError::UnsupportedPacket),
            "Full-Speed cannot compile this PID, even when the payload is oversized"
        );
        assert_eq!(
            compile_low_speed_packet(&packet),
            Err(FirmwareError::UnsupportedPacket),
            "Low-Speed cannot compile this PID, even when the payload is oversized"
        );
    }
}

#[test]
fn sof_frame_field_boundaries_are_full_speed_only() {
    for frame in [0, 2047] {
        let packet = UsbPacket::sof(frame).expect("boundary frame fits eleven bits");
        let program = compile_full_speed_packet(&packet).expect("Full-Speed supports SOF");
        assert!(
            program.len() <= IMEM_WORDS,
            "SOF must fit the compiler's IMEM"
        );
        assert_eq!(
            compile_low_speed_packet(&packet),
            Err(FirmwareError::UnsupportedPacket),
            "Low-Speed must reject SOF before invoking the shared compiler"
        );
    }
}

#[test]
fn bit_stuffing_bounds_delays_even_when_total_program_size_overflows() {
    // The normal NRZI limit is seven slots. Allow eight across SYNC, whose final one
    // is not counted by the packet stuffer. Neither rate can approach a 12-bit DLY.
    for pid in [DataPid::Data0, DataPid::Data1] {
        for length in [0, 1, 2, 1023, 1024, 4096] {
            let packet = UsbPacket::data(pid, vec![0xff; length]);
            let states = packet.full_speed_line_states();
            let mut longest = 1;
            let mut current = 1;
            for pair in states.windows(2) {
                current = if pair[0] == pair[1] { current + 1 } else { 1 };
                longest = longest.max(current);
            }
            assert!(
                longest <= 8,
                "stuffing must bound runs independently of payload length"
            );
            for result in [
                compile_full_speed_packet(&packet),
                compile_low_speed_packet(&packet),
            ] {
                match result {
                    Ok(program) => {
                        assert!(program.len() <= IMEM_WORDS, "successful program must fit");
                        for word in program {
                            let instruction =
                                decode(word).expect("generated encoding must be legal");
                            if let Instr::Dly { cycles } = instruction {
                                assert!(
                                    (6..=510).contains(&cycles),
                                    "nonempty runs at 8/64 clocks fit the guarded delay conversion"
                                );
                            }
                        }
                    }
                    Err(error) => assert!(
                        matches!(error, FirmwareError::ProgramTooLong { words, capacity }
                            if words > capacity && capacity == IMEM_WORDS),
                        "long stuffed packets fail on program size, not delay or encoding: {error}"
                    ),
                }
            }
        }
    }
}

#[test]
fn fixed_handshake_receiver_contains_only_encodable_public_instructions() {
    let program = compile_full_speed_handshake_receiver().expect("fixed receiver must assemble");
    assert_eq!(program.len(), IMEM_WORDS, "bounded receiver fills IMEM");
    let mut sample_addresses = Vec::new();
    for &word in &program {
        let instruction = decode(word).expect("fixed receiver fields must encode");
        assert_eq!(
            instruction.encode(),
            Ok(word),
            "receiver encoding round-trip"
        );
        if let Instr::Store { reg, addr } = instruction {
            assert_eq!(reg, 0, "fixed receiver uses a legal register");
            sample_addresses.push(addr);
        }
    }
    let expected: Vec<_> = std::iter::once(19).chain(0..19).chain([19]).collect();
    assert_eq!(
        sample_addresses, expected,
        "only the documented sample/status words are written"
    );
}

#[test]
fn every_incomplete_handshake_prefix_is_rejected_without_fabricating_eop() {
    let packet = UsbPacket::handshake(HandshakePid::Ack);
    let samples: Vec<_> = packet
        .full_speed_line_states()
        .into_iter()
        .skip(1)
        .map(|state| pins(state, false))
        .collect();
    for length in 0..samples.len() {
        assert_eq!(
            decode_full_speed_capture(&samples[..length]),
            Err(FirmwareReceiveError::Packet(PacketError::InvalidFraming)),
            "an incomplete {length}-slot handshake cannot be accepted"
        );
    }
    assert_eq!(
        decode_full_speed_capture(&samples),
        Ok(packet),
        "complete EOP"
    );
}

#[test]
fn receive_errors_preserve_first_se1_index_and_all_unmasked_input_bits() {
    let packet = UsbPacket::handshake(HandshakePid::Ack);
    let samples: Vec<_> = packet
        .full_speed_line_states()
        .into_iter()
        .skip(1)
        .map(|state| pins(state, false))
        .collect();
    for upper in (0_u8..=252).step_by(4) {
        let mut noisy: Vec<_> = samples.iter().map(|sample| sample | upper).collect();
        assert_eq!(
            decode_full_speed_capture(&noisy),
            Ok(packet.clone()),
            "upper input bits"
        );
        noisy[3] = upper | 3;
        noisy[8] = 0xff;
        assert_eq!(
            decode_full_speed_capture(&noisy),
            Err(FirmwareReceiveError::InvalidLineState {
                index: 3,
                pins: upper | 3,
            }),
            "SE1 must report the first bad sample and retain its original pin byte"
        );
    }
}

#[test]
fn public_encoding_error_conversion_retains_the_typed_cause_and_display() {
    // This exercises the public From contract, not the unreachable private compiler arm.
    let cause = Instr::Dly { cycles: 4096 }
        .encode()
        .expect_err("12-bit DLY must reject 4096");
    let error = FirmwareError::from(cause);
    assert_eq!(
        error,
        FirmwareError::InstructionEncoding(cause),
        "typed encode error"
    );
    assert_eq!(
        error.to_string(),
        cause.to_string(),
        "transparent error display"
    );
}
