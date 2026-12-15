// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Exercises model contracts through the crate's exported APIs, without private-module imports.

// Expected successes and failures are assertions in these integration tests.
#![allow(clippy::expect_used)]

use protocol_emulator::asm::{AsmError, assemble};
use protocol_emulator::brick::{Brick, FabricConfig};
use protocol_emulator::cpu::{DataMemory, IdealMemory};
use protocol_emulator::isa::{MEM_WORDS, NUM_REGS};
use protocol_emulator::usb::superspeed::gen4::{
    Gen4Error, correct_rs_fec, encode_rs_fec, verify_rs_fec,
};

fn step_brick(brick: &mut Brick, clocks: usize) {
    for _ in 0..clocks {
        brick
            .step()
            .expect("the public-contract program must not trap");
    }
}

#[test]
fn default_brick_has_reset_state_and_executes_like_new() {
    let mut default_brick = Brick::default();
    let mut new_brick = Brick::new();
    assert_eq!(default_brick.cycles(), 0);
    assert_eq!(default_brick.pc(), 0);
    assert_eq!(default_brick.pins_out(), 0);
    assert_eq!(default_brick.ext_out(), 0);
    assert!(!default_brick.etpu_busy());
    assert!(!default_brick.etpu_done());
    for word in 0..64 {
        assert_eq!(default_brick.sram(word), 0, "reset SRAM word {word}");
    }
    for reg in 0..NUM_REGS {
        let address = u8::try_from(reg).expect("register addresses fit in u8");
        assert_eq!(default_brick.cpu().reg(address), 0, "reset register {reg}");
    }
    let program: Vec<_> = assemble("ldi r1, 165\nst r1, 31\nld r2, 31\nout r2\nend: jmp end")
        .expect("the load/store program assembles")
        .into_iter()
        .map(|instruction| instruction.word)
        .collect();
    default_brick.load(&program).expect("program fits");
    new_brick.load(&program).expect("program fits");
    for cycle in 0..80 {
        default_brick.step().expect("default brick must execute");
        new_brick.step().expect("new brick must execute");
        assert_eq!(default_brick.pc(), new_brick.pc(), "cycle {cycle}");
        assert_eq!(
            default_brick.pins_out(),
            new_brick.pins_out(),
            "cycle {cycle}"
        );
        assert_eq!(default_brick.word(31), new_brick.word(31), "cycle {cycle}");
    }
    assert_eq!(default_brick.pins_out(), 165);
    assert_eq!(default_brick.word(31), 165);
    assert_eq!(default_brick.cycles(), 80);
}

#[test]
fn default_ideal_memory_is_zeroed_immediate_and_independent() {
    let mut memory = IdealMemory::default();
    for addr in 0..MEM_WORDS {
        let address = u8::try_from(addr).expect("memory addresses fit in u8");
        assert_eq!(memory.access(false, address, u32::MAX), Some(0));
        let value = 0xa5ff_0000 | u32::from(address);
        assert_eq!(memory.access(true, address, value), Some(value));
    }
    let mut fresh_memory = IdealMemory::default();
    for addr in 0..MEM_WORDS {
        let address = u8::try_from(addr).expect("memory addresses fit in u8");
        assert_eq!(
            memory.access(false, address, 0),
            Some(0xa5ff_0000 | u32::from(address)),
            "writing another address must not alias address {address}"
        );
        assert_eq!(fresh_memory.access(false, address, 0), Some(0));
    }
}

#[test]
fn all_luts_follow_their_truth_tables_and_reconfiguration_clears_old_bits() {
    let tables = [0xa55a_u16, 0x6996, 0x0001, 0xffff];
    let mut config = FabricConfig::default();
    for (lut, truth) in tables.into_iter().enumerate() {
        config.lut(lut, truth, [1, 2, 3, 4], false);
        // Output zero is the eTPU start input, so keep it low during LUT evaluation.
        config.route_ext(lut + 1, 9 + u8::try_from(lut).expect("four LUTs"));
    }
    let mut brick = Brick::new();
    brick.load_config(&config).expect("idle CPU must not trap");
    for input in 0_u8..16 {
        brick.set_ext_in(input);
        let expected = tables.iter().enumerate().fold(0_u8, |value, (lut, truth)| {
            value | (u8::from((truth >> input) & 1 != 0) << (lut + 1))
        });
        assert_eq!(brick.ext_out(), expected, "LUT input {input:04b}");
    }
    for lut in 0..4 {
        config.lut(lut, 0, [0; 4], false);
    }
    brick
        .load_config(&config)
        .expect("reconfiguration must not trap");
    for input in [0, 15, 255] {
        brick.set_ext_in(input);
        assert_eq!(
            brick.ext_out(),
            0,
            "reconfiguration must clear old truth bits"
        );
    }
}

#[test]
fn registered_lut_changes_only_on_a_brick_clock() {
    let mut config = FabricConfig::default();
    config.lut(0, 0xaaaa, [1, 0, 0, 0], false);
    config.lut(3, 0xaaaa, [1, 0, 0, 0], true);
    config.route_ext(1, 9);
    config.route_ext(7, 12);
    let mut brick = Brick::new();
    brick.load_config(&config).expect("idle CPU must not trap");
    assert_eq!(brick.ext_out(), 0);

    brick.set_ext_in(1);
    assert_eq!(
        brick.ext_out(),
        0x02,
        "combinational output changes before the clock"
    );
    step_brick(&mut brick, 1);
    assert_eq!(
        brick.ext_out(),
        0x82,
        "registered output captures the input"
    );
    brick.set_ext_in(0);
    assert_eq!(
        brick.ext_out(),
        0x80,
        "registered output holds between clocks"
    );
    step_brick(&mut brick, 1);
    assert_eq!(
        brick.ext_out(),
        0,
        "registered output captures the falling input"
    );

    config.lut(3, 0xaaaa, [1, 0, 0, 0], false);
    brick
        .load_config(&config)
        .expect("register bypass update must not trap");
    brick.set_ext_in(1);
    assert_eq!(
        brick.ext_out(),
        0x82,
        "clearing the register bit enables bypass"
    );
}

#[test]
#[should_panic(expected = "LUT 4 is not one of 4")]
fn lut_builder_rejects_an_out_of_range_lut() {
    FabricConfig::default().lut(4, 0, [0; 4], false);
}

#[test]
fn lut_builder_rejects_an_out_of_range_bus_line_in_every_input() {
    for input in 0..4 {
        let mut inputs = [0; 4];
        inputs[input] = 16;
        let error = std::panic::catch_unwind(|| {
            FabricConfig::default().lut(0, 0, inputs, false);
        })
        .expect_err("every LUT input must reject a bus line above 15");
        let message = error.downcast_ref::<String>().map(String::as_str);
        assert_eq!(message, Some("bus line 16 does not exist"));
    }
}

fn etpu_job_with_second_read_contention(contended: bool) -> usize {
    let mut brick = Brick::new();
    for (addr, value) in [
        (0, 0xfe03),
        (1, 0x0401),
        (2, 0xff05),
        (3, 0x02fd),
        (31, 0x8000),
    ] {
        brick.set_sram(addr, value);
    }
    let mut config = FabricConfig::default();
    config.route_ext(0, 1);
    config.route_ext(1, 13);
    config.route_ext(2, 14);
    config.route_int(0, 2);
    config.route_int(1, 3);
    config.route_int(2, 4);
    brick.load_config(&config).expect("idle CPU must not trap");

    let command = 31_u32 << 16;
    for bit in (0..23).rev() {
        let serial_bit = u8::try_from((command >> bit) & 1).expect("one command bit");
        brick.set_ext_in(4 | (serial_bit << 1));
        step_brick(&mut brick, 1);
    }
    brick.set_ext_in(0);
    step_brick(&mut brick, 1);

    let mut elapsed = None;
    for cycle in 0..100 {
        // The serial request at cycle 4 competes with the eTPU's second operand read.
        // Round-robin priority follows the first eTPU read, so the serial client wins once.
        brick.set_ext_in(if contended && cycle == 3 { 9 } else { 1 });
        step_brick(&mut brick, 1);
        if cycle == 3 && contended {
            assert_eq!(
                brick.ext_out() & 2,
                2,
                "serial client must have issued its read"
            );
        }
        if brick.etpu_done() {
            elapsed = Some(cycle + 1);
            break;
        }
    }
    let clocks = elapsed.expect("eTPU must complete despite the competing SRAM read");
    assert!(!brick.etpu_busy());
    assert_eq!(brick.sram(4), 4);
    assert_eq!(brick.sram(5), 0);
    assert_eq!(brick.sram(6), 6);
    assert_eq!(brick.sram(7), 0);
    if contended {
        assert_eq!(
            brick.ext_out() & 6,
            4,
            "serial read must finish and expose its response MSB"
        );
    }
    step_brick(&mut brick, 1);
    assert!(!brick.etpu_done(), "completion is a pulse, not a held flag");
    assert!(!brick.etpu_busy(), "held start must not launch another job");
    clocks
}

#[test]
fn etpu_second_operand_read_retries_after_losing_arbitration() {
    let uncontended = etpu_job_with_second_read_contention(false);
    let contended = etpu_job_with_second_read_contention(true);
    assert_eq!(
        uncontended, 35,
        "default job takes 34 busy clocks after accepting start"
    );
    assert_eq!(
        contended,
        uncontended + 1,
        "the losing operand read must retry on the next clock"
    );
}

#[test]
fn assembler_rejects_wide_fields_before_instruction_encoding() {
    // These bounds explain why the private encode_failure adapter is not reached by assembly text.
    for (statement, message) in [
        ("ld r8, 0", "bad register \"r8\", expected r0..r7"),
        ("ld r7, 128", "address 128 out of range 0..=127"),
        ("jmp 64", "address 64 out of range 0..=63"),
        ("wait high, 8", "pin 8 out of range 0..=7"),
        ("dly 4096", "delay 4096 out of range 0..=4095"),
        ("ldi r7, 256", "immediate 256 out of range 0..=255"),
    ] {
        assert_eq!(
            assemble(&format!("nop\n{statement}\n")),
            Err(AsmError {
                line: 2,
                message: message.into()
            }),
            "invalid statement {statement}"
        );
    }
    let boundary = assemble("ld r7, 127\njmp 63\nwait high, 7\ndly 4095\nldi r7, 255\n.word 65535")
        .expect("maximum legal fields and raw words remain accepted");
    assert_eq!(boundary.len(), 6);
    assert_eq!(
        boundary[5].word,
        u16::MAX,
        "raw words bypass instruction encoding"
    );
}

#[test]
fn fec_rejects_an_uncorrectable_nonzero_block_without_mutating_it() {
    let payload = std::array::from_fn(|index| {
        u16::try_from((index * 37 + 0x155) & 0x7ff).expect("eleven-bit payload symbol")
    });
    let original = encode_rs_fec(&payload).expect("payload symbols fit");
    let mut received = original;
    for index in 0..13 {
        received[index * 17] ^= u16::try_from((index + 1) * 7).expect("eleven-bit error");
    }
    let damaged = received;
    assert_eq!(
        correct_rs_fec(&mut received),
        Err(Gen4Error::RsUncorrectable)
    );
    assert_eq!(
        received, damaged,
        "rejection must not partially apply a correction"
    );
}

#[test]
fn fec_corrects_twelve_parity_errors_without_changing_the_payload() {
    let payload = std::array::from_fn(|index| {
        u16::try_from((index * 71 + 0x2aa) & 0x7ff).expect("eleven-bit payload symbol")
    });
    let original = encode_rs_fec(&payload).expect("payload symbols fit");
    let mut received = original;
    for (index, symbol) in received[480..].iter_mut().step_by(2).enumerate() {
        *symbol ^= u16::try_from(index + 1).expect("small nonzero error");
    }
    assert_eq!(correct_rs_fec(&mut received), Ok(12));
    assert_eq!(received, original);
    assert_eq!(verify_rs_fec(&received), Ok(()));
}
