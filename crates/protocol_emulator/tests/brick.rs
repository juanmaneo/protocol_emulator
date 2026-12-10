// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the brick model: the CPU's data memory in the bridge SRAM, the eTPU jobs, and the eFPGA
//! with its serial client. Each test states the wiring it relies on, which `rtl/br_brick.sv` and
//! `rtl/br_etpu_grid.sv` set.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::fs;

use etpu::{Etpu, Op, parse_ops};
use protocol_emulator::asm::assemble;
use protocol_emulator::brick::{Brick, CFG_BITS, EtpuJob, FabricConfig};
use protocol_emulator::cpu::{Cpu, IdealMemory, ProgramTooLong, Trap};

/// Holds the `ext_in` bit that starts a job in the tests, which `start_config` routes to `ext_out`.
const START: u8 = 0b01;
/// Holds the `ext_in` bit that selects port b, which `start_config` routes to the sel output.
const SEL_B: u8 = 0b10;
/// Holds the `ext_in` bit that shifts a bit into the serial client, which `serial_config` routes.
const SHIFT: u8 = 0b010;
/// Holds the `ext_in` bit that raises `go` on the serial client.
const GO: u8 = 0b100;

/// Returns the words of an assembled program.
fn assemble_words(source: &str) -> Vec<u16> {
    assemble(source)
        .expect("program assembles")
        .iter()
        .map(|item| item.word)
        .collect()
}

/// Returns a brick at reset with `source` in its instruction memory.
fn brick_with(source: &str) -> Brick {
    let mut brick = Brick::new();
    brick.load(&assemble_words(source)).expect("program fits");
    brick
}

/// Clocks `brick` `cycles` times, and panics on a trap.
fn run(brick: &mut Brick, cycles: usize) {
    for _ in 0..cycles {
        brick.step().expect("no trap");
    }
}

/// Checks every SRAM word of the brick against `expected`, a list of (bridge, word, value). A word
/// that the list does not name must be zero.
fn assert_sram(brick: &Brick, expected: &[(usize, u8, u16)]) {
    for bridge in 0..4 {
        for word in 0..64u8 {
            let want = expected
                .iter()
                .find(|&&(b, w, _)| b == bridge && w == word)
                .map_or(0, |&(_, _, value)| value);
            assert_eq!(
                brick.sram(bridge, word),
                want,
                "bridge {bridge} word {word}"
            );
        }
    }
}

/// Returns the 32-bit value that address `addr` holds in the memory-map test.
fn pattern(addr: u8) -> u32 {
    u32::from(addr) * 0x0101_0001 + 0x0203_0405
}

/// Returns the four operand words of `crates/etpu/tests/vectors/matmul.ops`: the two weight rows
/// and the two activation pairs, which a job reads from SRAM in that order.
fn matmul_operands() -> [u16; 4] {
    let path = common::repo_root().join("crates/etpu/tests/vectors/matmul.ops");
    let text = fs::read_to_string(&path).expect("read matmul vector");
    let ops = parse_ops(&text).expect("matmul vector parses");
    let [
        Op::Load(w0),
        Op::Load(w1),
        Op::Stream(a0),
        Op::Stream(a1),
        ..,
    ] = ops.as_slice()
    else {
        panic!("matmul vector starts with two loads and two streams");
    };
    [*w0, *w1, *a0, *a1]
}

/// Returns the two accumulator rows that a job with `operands` reads, as the matrix model computes
/// them. The model applies an operation one clock after it, so the NOPs flush the last READ.
fn expected_rows(operands: [u16; 4]) -> [u32; 2] {
    let [w0, w1, a0, a1] = operands;
    let ops = [
        Op::Load(w0),
        Op::Load(w1),
        Op::Stream(a0),
        Op::Stream(a1),
        Op::Read,
        Op::Read,
        Op::Nop,
        Op::Nop,
    ];
    let mut unit = Etpu::default();
    let rows: Vec<u32> = ops
        .into_iter()
        .map(|op| unit.step(op))
        .filter(|out| out.valid)
        .map(|out| out.data)
        .collect();
    [rows[0], rows[1]]
}

/// Returns the four SRAM words that a job writes for `operands`: the low and high halves of
/// each row.
fn expected_results(operands: [u16; 4]) -> [u16; 4] {
    let [row0, row1] = expected_rows(operands);
    [
        row0 as u16,
        (row0 >> 16) as u16,
        row1 as u16,
        (row1 >> 16) as u16,
    ]
}

/// Writes `words` into the SRAM of bridge `bridge` from word 0.
fn preload(brick: &mut Brick, bridge: usize, words: [u16; 4]) {
    for (word, value) in (0u8..).zip(words) {
        brick.set_sram(bridge, word, value);
    }
}

/// Returns the configuration that routes `ext_in` bit 0 to eTPU start and bit 1 to sel, on the
/// bridge that holds eTPU 0's control bits.
fn start_config() -> FabricConfig {
    let mut config = FabricConfig::default();
    config.route_ext(0, 1);
    config.route_ext(1, 2);
    config
}

/// Clocks `brick` until eTPU `k` signals done, and returns the clocks that it was busy for.
fn run_job(brick: &mut Brick, k: usize) -> usize {
    let mut busy = 0;
    for _ in 0..1000 {
        busy += usize::from(brick.etpu_busy(k));
        brick.step().expect("no trap");
        if brick.etpu_done(k) {
            return busy;
        }
    }
    panic!("eTPU {k} did not finish");
}

/// Returns the configuration that wires one bridge's eFPGA as a serial link: `bit_in`, `shift` and
/// `go` come from `ext_in` bits 0, 1 and 2, and `busy` and `rsp_bit` go to `ext_out` bits 0 and 1.
fn serial_config() -> FabricConfig {
    let mut config = FabricConfig::default();
    config.route_int(0, 1);
    config.route_int(1, 2);
    config.route_int(2, 3);
    config.route_ext(0, 13);
    config.route_ext(1, 14);
    config
}

/// Returns the 23-bit serial command `{write, addr[5:0], data}`.
fn command(write: bool, addr: u8, data: u16) -> u32 {
    (u32::from(write) << 22) | (u32::from(addr) << 16) | u32::from(data)
}

/// Shifts `command` into the serial client of bridge `bridge`, write bit first, and then raises go
/// for one clock.
fn send_command(brick: &mut Brick, bridge: usize, command: u32) {
    for bit in (0..23).rev() {
        let value = ((command >> bit) & 1) as u8;
        brick.set_ext_in(bridge, SHIFT | value);
        brick.step().expect("no trap");
    }
    brick.set_ext_in(bridge, GO);
    brick.step().expect("no trap");
    brick.set_ext_in(bridge, 0);
}

/// Clocks the serial client of bridge `bridge` until it is idle, and returns the clocks it was
/// busy.
fn wait_idle(brick: &mut Brick, bridge: usize) -> usize {
    let mut busy = 0;
    while (brick.ext_out(bridge) & 1) == 1 {
        busy += 1;
        assert!(busy < 100, "serial client stays busy");
        brick.step().expect("no trap");
    }
    busy
}

/// Shifts the 16-bit response of the serial client of bridge `bridge` out, most significant bit
/// first, and returns it.
fn read_response(brick: &mut Brick, bridge: usize) -> u16 {
    let mut value = 0;
    for _ in 0..16 {
        value = (value << 1) | u16::from((brick.ext_out(bridge) >> 1) & 1);
        brick.set_ext_in(bridge, SHIFT);
        brick.step().expect("no trap");
    }
    brick.set_ext_in(bridge, 0);
    value
}

#[test]
fn cpu_addresses_map_to_one_bridge_and_its_two_sram_words() {
    let mut brick = Brick::new();
    for addr in 0..128u8 {
        brick.set_word(addr, pattern(addr));
    }
    for addr in 0..128u8 {
        let bridge = usize::from(addr >> 5);
        let word = 2 * (addr & 31);
        assert_eq!(
            brick.sram(bridge, word),
            pattern(addr) as u16,
            "address {addr} low"
        );
        assert_eq!(
            brick.sram(bridge, word + 1),
            (pattern(addr) >> 16) as u16,
            "address {addr} high"
        );
        assert_eq!(brick.word(addr), pattern(addr), "address {addr}");
    }
}

#[test]
fn stores_land_in_the_bridge_sram_words_with_both_halves() {
    let mut brick = brick_with(
        "
        ld r1, 1        ; bridge 0, words 2 and 3
        st r1, 98       ; 0x62: bridge 3, words 4 and 5
        ldi r2, 90      ; 0x5A
        st r2, 35       ; 0x23: bridge 1, words 6 and 7
        ldi r3, 195     ; 0xC3
        st r3, 69       ; 0x45: bridge 2, words 10 and 11
        ld r4, 69
        ld r5, 98
done:   jmp done",
    );
    brick.set_word(1, 0xCAFE_F00D);
    run(&mut brick, 120);
    assert_eq!(brick.cpu().reg(4), 0xC3);
    assert_eq!(brick.cpu().reg(5), 0xCAFE_F00D);
    assert_sram(
        &brick,
        &[
            (0, 2, 0xF00D),
            (0, 3, 0xCAFE),
            (3, 4, 0xF00D),
            (3, 5, 0xCAFE),
            (1, 6, 0x005A),
            (2, 10, 0x00C3),
        ],
    );
}

#[test]
fn loads_read_the_word_of_each_bridge() {
    let mut brick = brick_with(
        "
        ld r1, 0        ; bridge 0
        ld r2, 32       ; bridge 1
        ld r3, 64       ; bridge 2
        ld r4, 96       ; bridge 3
done:   jmp done",
    );
    brick.set_word(0, 0x0001_0002);
    brick.set_word(32, 0x0003_0004);
    brick.set_word(64, 0x0005_0006);
    brick.set_word(96, 0x0007_0008);
    run(&mut brick, 60);
    assert_eq!(brick.cpu().reg(1), 0x0001_0002);
    assert_eq!(brick.cpu().reg(2), 0x0003_0004);
    assert_eq!(brick.cpu().reg(3), 0x0005_0006);
    assert_eq!(brick.cpu().reg(4), 0x0007_0008);
}

#[test]
fn an_access_holds_ex_for_five_clocks_when_uncontended() {
    let mut brick = brick_with(
        "
        st r1, 0
        ld r2, 0
        st r1, 1
done:   jmp done",
    );
    let mut completions = Vec::new();
    for clock in 0..30 {
        brick.step().expect("no trap");
        if brick.cpu().last_access().is_some() {
            completions.push(clock);
        }
    }
    assert_eq!(completions.len(), 3, "three accesses complete");
    assert_eq!(
        completions[1] - completions[0],
        5,
        "the load after the store"
    );
    assert_eq!(
        completions[2] - completions[1],
        5,
        "the store after the load"
    );
}

#[test]
fn cpu_on_ideal_memory_has_the_default_cpu_behaviour() {
    let source = "
        ldi r1, 7
        st r1, 3
        ld r2, 3
        out r2
done:   jmp done";
    let words = assemble_words(source);
    let mut ideal = Cpu::<8, IdealMemory>::with_memory(IdealMemory::default());
    let mut default = Cpu::<8>::new();
    ideal.load(&words).expect("program fits");
    default.load(&words).expect("program fits");
    for _ in 0..12 {
        assert_eq!(ideal.step(), default.step());
        assert_eq!(ideal.last_access(), default.last_access());
        assert_eq!(ideal.pins_out(), default.pins_out());
    }
    assert_eq!(ideal.reg(2), 7);
}

#[test]
fn cpu_loads_and_the_job_share_bridge_zero() {
    let operands = matmul_operands();
    let mut brick = brick_with(
        "
loop:   ld r1, 0
        ld r2, 0
        jmp loop",
    );
    brick.load_config(0, &start_config()).expect("no trap");
    preload(&mut brick, 0, operands);
    brick.set_ext_in(0, START);
    assert_eq!(run_job(&mut brick, 0), 34);
    assert_sram(
        &brick,
        &[
            (0, 0, operands[0]),
            (0, 1, operands[1]),
            (0, 2, operands[2]),
            (0, 3, operands[3]),
            (0, 4, expected_results(operands)[0]),
            (0, 5, expected_results(operands)[1]),
            (0, 6, expected_results(operands)[2]),
            (0, 7, expected_results(operands)[3]),
        ],
    );
    assert_eq!(
        brick.cpu().reg(1),
        u32::from(operands[0]) | (u32::from(operands[1]) << 16)
    );
    assert_eq!(
        brick.cpu().reg(2),
        u32::from(operands[0]) | (u32::from(operands[1]) << 16)
    );
}

#[test]
fn job_reads_the_matmul_vector_and_writes_the_matrix_results() {
    let operands = matmul_operands();
    assert_eq!(operands, [0xFE03, 0x0401, 0xFF05, 0x02FD]);
    assert_eq!(expected_rows(operands), [4, 6]);

    let mut brick = Brick::new();
    brick.load_config(0, &start_config()).expect("no trap");
    preload(&mut brick, 0, operands);
    brick.set_ext_in(0, START);
    assert_eq!(run_job(&mut brick, 0), 34, "busy for 4 * 2 + 26 clocks");
    assert_eq!(brick.sram(0, 4), 4);
    assert_eq!(brick.sram(0, 5), 0);
    assert_eq!(brick.sram(0, 6), 6);
    assert_eq!(brick.sram(0, 7), 0);
    assert_eq!(brick.word(2), 4, "CPU word 2 reads the row 0 result");
}

#[test]
fn job_busy_time_is_four_clocks_per_stream_word_plus_26() {
    for stream_count in 0..4u8 {
        let job = EtpuJob {
            stream_count,
            ..EtpuJob::default()
        };
        let mut brick = Brick::with_job(job);
        brick.load_config(0, &start_config()).expect("no trap");
        preload(&mut brick, 0, matmul_operands());
        brick.set_ext_in(0, START);
        let busy = run_job(&mut brick, 0);
        assert_eq!(
            busy,
            4 * usize::from(stream_count) + 26,
            "stream count {stream_count}"
        );
    }
}

#[test]
fn a_stream_word_that_was_never_written_reads_as_zero() {
    let job = EtpuJob {
        stream_count: 3,
        ..EtpuJob::default()
    };
    let mut brick = Brick::with_job(job);
    brick.load_config(0, &start_config()).expect("no trap");
    preload(&mut brick, 0, matmul_operands());
    brick.set_ext_in(0, START);
    assert_eq!(run_job(&mut brick, 0), 38);
    // SRAM word 4 is the third stream word, and no access writes it before the job reads it. The
    // model's SRAM starts at zero, so that stream word adds nothing. The RTL starts at X there.
    assert_eq!(brick.word(2), 4);
    assert_eq!(brick.word(3), 6);
}

#[test]
fn each_etpu_port_runs_its_job_on_the_bridge_the_grid_wires_it_to() {
    // Per eTPU: the bridge and ext_out bits of its start and sel, and the bridge of port a and b.
    let control: [(usize, usize, usize); 4] = [(0, 0, 1), (0, 2, 3), (3, 0, 1), (3, 2, 3)];
    let ports = [[0, 1], [0, 2], [3, 1], [3, 2]];
    let operands = matmul_operands();
    let results = expected_results(operands);
    for (k, &(bridge, start_bit, sel_bit)) in control.iter().enumerate() {
        for port in 0..2 {
            let job_bridge = ports[k][port];
            let other_bridge = ports[k][1 - port];
            let mut config = FabricConfig::default();
            config.route_ext(start_bit, 1);
            config.route_ext(sel_bit, 2);
            let mut brick = Brick::new();
            brick.load_config(bridge, &config).expect("no trap");
            preload(&mut brick, job_bridge, operands);
            brick.set_ext_in(bridge, START | ((port as u8) << 1));
            assert_eq!(run_job(&mut brick, k), 34, "eTPU {k} port {port}");
            for (offset, value) in results.into_iter().enumerate() {
                let word = 4 + offset as u8;
                assert_eq!(
                    brick.sram(job_bridge, word),
                    value,
                    "eTPU {k} port {port} result {offset}"
                );
                assert_eq!(
                    brick.sram(other_bridge, word),
                    0,
                    "eTPU {k} port {port} other bridge"
                );
            }
        }
    }
}

#[test]
fn job_addresses_wrap_modulo_64() {
    let job = EtpuJob {
        base: 63,
        stream_addr: 2,
        stream_count: 2,
        result_addr: 62,
    };
    let operands = matmul_operands();
    let mut brick = Brick::with_job(job);
    brick.load_config(0, &start_config()).expect("no trap");
    brick.set_sram(0, 63, operands[0]);
    brick.set_sram(0, 0, operands[1]);
    brick.set_sram(0, 2, operands[2]);
    brick.set_sram(0, 3, operands[3]);
    brick.set_ext_in(0, START);
    assert_eq!(run_job(&mut brick, 0), 34);
    let [r0_low, r0_high, r1_low, r1_high] = expected_results(operands);
    assert_eq!(brick.sram(0, 62), r0_low);
    assert_eq!(brick.sram(0, 63), r0_high);
    assert_eq!(brick.sram(0, 0), r1_low);
    assert_eq!(brick.sram(0, 1), r1_high);
    assert_eq!(
        brick.sram(0, 2),
        operands[2],
        "the stream word is read, not written"
    );
}

#[test]
fn start_is_edge_triggered_and_ignored_while_busy() {
    let mut brick = Brick::new();
    brick.load_config(0, &start_config()).expect("no trap");
    preload(&mut brick, 0, matmul_operands());
    // Start rises at clock 0 and falls at clock 10. It rises again at clock 11, while the job is
    // still busy, and that rising edge must not start a second job.
    let mut busy = 0;
    for clock in 0..120 {
        let start = clock == 0 || clock >= 11;
        brick.set_ext_in(0, if start { START } else { 0 });
        busy += usize::from(brick.etpu_busy(0));
        brick.step().expect("no trap");
    }
    assert_eq!(busy, 34, "one job in 120 clocks");

    brick.set_ext_in(0, 0);
    brick.step().expect("no trap");
    brick.set_ext_in(0, START);
    assert_eq!(run_job(&mut brick, 0), 34, "a new rising edge starts a job");
}

#[test]
fn a_fabric_lut_output_starts_an_etpu_job() {
    let mut config = FabricConfig::default();
    config.lut(0, 0x0002, [1, 0, 0, 0], false);
    config.route_ext(0, 9);
    config.route_ext(1, 2);
    let mut brick = Brick::new();
    brick.load_config(0, &config).expect("no trap");
    preload(&mut brick, 0, matmul_operands());
    assert!(!brick.etpu_busy(0));
    brick.set_ext_in(0, START);
    assert_eq!(
        brick.ext_out(0) & 1,
        1,
        "the LUT copies ext_in bit 0 to ext_out bit 0"
    );
    assert_eq!(run_job(&mut brick, 0), 34);
    assert_eq!(brick.sram(0, 4), 4);
}

/// Checks the truth table index (in0 + 2 in1) and the input selects, as the RTL does. Truth
/// 0x8 is AND of the inputs 0 and 1, which are ext_in bits 0 and 1 (buses 1 and 2).
#[test]
fn lut_truth_table_index_is_in0_plus_two_in1() {
    let mut config = FabricConfig::default();
    config.lut(0, 0x0008, [1, 2, 0, 0], false);
    config.route_ext(0, 9);
    let mut brick = Brick::new();
    brick.load_config(0, &config).expect("no trap");
    for (input, want) in [(0, 0), (1, 0), (2, 0), (3, 1)] {
        brick.set_ext_in(0, input);
        assert_eq!(brick.ext_out(0) & 1, want, "ext_in {input}");
    }
}

/// Runs the job of `tb/tb_br_brick.sv`, which the RTL passes: the CPU stores 2 and 3 in bridge 0,
/// eTPU 0 runs from port a, and the CPU reads back 6. The RTL busy count of this job is 34 clocks.
#[test]
fn job_of_the_brick_testbench_reads_back_six() {
    let mut brick = brick_with(
        "
        ldi r1, 2
        st r1, 0
        ldi r2, 3
        st r2, 1
        ldi r6, 77
        out r6
        wait high, 0
        ld r7, 2
        out r7
done:   jmp done",
    );
    brick.load_config(0, &start_config()).expect("no trap");
    brick.set_ext_in(0, START);
    assert_eq!(run_job(&mut brick, 0), 34);
    assert_eq!(brick.sram(0, 4), 6);
    assert_eq!(brick.sram(0, 5), 0);
    brick.set_pins_in(1);
    run(&mut brick, 40);
    assert_eq!(brick.pins_out(), 6);
}

#[test]
fn etpu_jobs_do_not_start_without_their_control_bits() {
    let mut brick = Brick::new();
    brick.load_config(0, &start_config()).expect("no trap");
    brick.set_ext_in(0, SEL_B);
    run(&mut brick, 5);
    for k in 0..4 {
        assert!(!brick.etpu_busy(k), "eTPU {k} started without a start edge");
    }
}

#[test]
fn lut_and_of_two_external_inputs_drives_external_output_zero() {
    let mut config = FabricConfig::default();
    config.lut(0, 0x8888, [1, 2, 0, 0], false);
    config.route_ext(0, 9);
    let mut brick = Brick::new();
    brick.load_config(2, &config).expect("no trap");
    for inputs in 0..4u8 {
        brick.set_ext_in(2, inputs);
        let expected = u8::from(inputs == 3);
        assert_eq!(brick.ext_out(2), expected, "inputs {inputs:02b}");
    }
}

#[test]
fn registered_lut_output_follows_its_input_one_clock_later() {
    let mut config = FabricConfig::default();
    config.lut(0, 0x0002, [1, 0, 0, 0], true);
    config.route_ext(0, 9);
    let mut brick = Brick::new();
    brick.load_config(1, &config).expect("no trap");
    brick.set_ext_in(1, 1);
    assert_eq!(
        brick.ext_out(1),
        0,
        "the register still holds the old value"
    );
    brick.step().expect("no trap");
    assert_eq!(
        brick.ext_out(1),
        1,
        "the register takes the input on the clock"
    );
    brick.set_ext_in(1, 0);
    assert_eq!(brick.ext_out(1), 1);
    brick.step().expect("no trap");
    assert_eq!(brick.ext_out(1), 0);
}

#[test]
fn lut_inputs_read_the_registered_value_of_other_luts() {
    let mut config = FabricConfig::default();
    config.lut(0, 0x0001, [1, 0, 0, 0], false);
    config.lut(1, 0x0002, [9, 0, 0, 0], false);
    config.route_ext(0, 10);
    let mut brick = Brick::new();
    brick.load_config(3, &config).expect("no trap");
    brick.set_ext_in(3, 0);
    run(&mut brick, 2);
    assert_eq!(brick.ext_out(3), 1, "NOT of 0 is 1");
    brick.set_ext_in(3, 1);
    assert_eq!(
        brick.ext_out(3),
        1,
        "LUT 1 still sees the register of LUT 0"
    );
    brick.step().expect("no trap");
    assert_eq!(brick.ext_out(3), 0, "one clock after the input changes");
}

#[test]
fn configuration_bits_follow_the_documented_layout() {
    assert_eq!(CFG_BITS, 176);
    let mut config = FabricConfig::default();
    config.lut(1, 0x8888, [1, 2, 3, 4], true);
    config.route_ext(0, 9);
    config.route_int(2, 14);
    let bits = config.bits();
    assert!(bits[33 + 3], "truth table bit 3 of LUT 1");
    assert!(!bits[33 + 2], "truth table bit 2 of LUT 1 is clear");
    assert_eq!(
        &bits[33 + 16..33 + 20],
        &[true, false, false, false],
        "input 0 selects line 1"
    );
    assert_eq!(
        &bits[33 + 20..33 + 24],
        &[false, true, false, false],
        "input 1 selects line 2"
    );
    assert!(bits[33 + 32], "LUT 1 is registered");
    assert_eq!(
        &bits[132..136],
        &[true, false, false, true],
        "external output 0 selects line 9"
    );
    assert_eq!(
        &bits[172..176],
        &[false, true, true, true],
        "internal output 2 selects line 14"
    );
}

#[test]
fn serial_client_writes_and_reads_the_bridge_sram_in_three_clocks() {
    let mut brick = Brick::new();
    brick.load_config(1, &serial_config()).expect("no trap");
    send_command(&mut brick, 1, command(true, 5, 0xBEEF));
    assert_eq!(
        wait_idle(&mut brick, 1),
        3,
        "busy for the grant, the wait and the response"
    );
    assert_eq!(brick.sram(1, 5), 0xBEEF);
    send_command(&mut brick, 1, command(false, 5, 0));
    assert_eq!(wait_idle(&mut brick, 1), 3);
    assert_eq!(read_response(&mut brick, 1), 0xBEEF);
}

#[test]
fn a_serial_write_responds_with_the_word_written() {
    let mut brick = Brick::new();
    brick.load_config(1, &serial_config()).expect("no trap");
    send_command(&mut brick, 1, command(true, 5, 0xBEEF));
    wait_idle(&mut brick, 1);
    assert_eq!(read_response(&mut brick, 1), 0xBEEF);
}

#[test]
fn go_held_high_starts_one_command() {
    let mut brick = Brick::new();
    brick.load_config(1, &serial_config()).expect("no trap");
    send_command(&mut brick, 1, command(true, 6, 0x1234));
    brick.set_ext_in(1, GO);
    let mut busy = 0;
    for _ in 0..15 {
        busy += usize::from((brick.ext_out(1) & 1) == 1);
        brick.step().expect("no trap");
    }
    assert_eq!(
        busy, 3,
        "go stays high after the command, which starts once"
    );
    assert_eq!(brick.sram(1, 6), 0x1234);
}

#[test]
fn serial_client_waits_for_the_grant_when_the_cpu_wins_the_bridge() {
    // After reset the round robin starts at client 0, so a CPU request beats the eFPGA when both
    // ask in one clock. The serial command is issued in clock 202: 177 clocks of configuration,
    // then 24 clocks of shifting. A DLY of 198 puts the CPU's first load on bridge 1 in that clock.
    let mut contended = false;
    for delay in 190..210 {
        let source = format!("dly {delay}\nld r1, 32\ndone: jmp done");
        let mut brick = brick_with(&source);
        brick.set_word(32, 0x1234_5678);
        brick.load_config(1, &serial_config()).expect("no trap");
        send_command(&mut brick, 1, command(true, 5, 0xBEEF));
        let busy = wait_idle(&mut brick, 1);
        run(&mut brick, 20);
        assert_eq!(brick.sram(1, 5), 0xBEEF, "delay {delay}");
        assert_eq!(brick.cpu().reg(1), 0x1234_5678, "delay {delay}");
        contended |= busy > 3;
    }
    assert!(
        contended,
        "no delay made the serial client wait for the grant"
    );
}

#[test]
fn ext_outputs_drive_nothing_without_a_configuration() {
    let mut brick = Brick::new();
    brick.set_ext_in(0, 0xFF);
    brick.set_ext_in(3, 0xFF);
    run(&mut brick, 3);
    for bridge in 0..4 {
        assert_eq!(brick.ext_out(bridge), 0, "bridge {bridge}");
    }
}

#[test]
fn cycles_count_every_clock_without_a_trap() {
    let mut brick = brick_with("loop: jmp loop");
    run(&mut brick, 10);
    assert_eq!(brick.cycles(), 10);
    assert_eq!(brick.cpu().cycles(), 10);
}

#[test]
fn pins_and_pc_follow_the_cpu() {
    let source = "in r1\nout r1\ndone: jmp done";
    let mut brick = brick_with(source);
    let mut alone = Cpu::<8>::new();
    alone.load(&assemble_words(source)).expect("program fits");
    brick.set_pins_in(0xA5);
    alone.set_pins_in(0xA5);
    for _ in 0..8 {
        brick.step().expect("no trap");
        alone.step().expect("no trap");
        assert_eq!(brick.pc(), alone.pc());
        assert_eq!(brick.pins_out(), alone.pins_out());
    }
    assert_eq!(brick.pins_out(), 0xA5);
}

#[test]
fn trap_is_reported_by_the_step_that_causes_it_and_then_repeats() {
    let mut brick = brick_with(".word 0x8E00");
    let mut trap = None;
    for _ in 0..10 {
        if let Err(found) = brick.step() {
            trap = Some(found);
            break;
        }
    }
    assert_eq!(
        trap,
        Some(Trap {
            pc: 0,
            word: 0x8E00
        })
    );
    assert_eq!(
        brick.step(),
        Err(Trap {
            pc: 0,
            word: 0x8E00
        })
    );
}

#[test]
fn load_config_returns_the_trap_and_still_loads_the_configuration() {
    let mut config = FabricConfig::default();
    config.route_ext(0, 1);
    let mut brick = brick_with(".word 0x8E00");
    let result = brick.load_config(0, &config);
    assert_eq!(
        result,
        Err(Trap {
            pc: 0,
            word: 0x8E00
        })
    );
    brick.set_ext_in(0, 1);
    assert_eq!(brick.ext_out(0), 1);
}

#[test]
fn load_rejects_a_program_longer_than_instruction_memory() {
    let mut brick = Brick::default();
    let error = brick.load(&[0; 65]).expect_err("65 words do not fit");
    assert_eq!(
        error,
        ProgramTooLong {
            words: 65,
            capacity: 64
        }
    );
}

#[test]
#[should_panic(expected = "LUT 4 is not one of 4")]
fn lut_index_out_of_range_panics() {
    FabricConfig::default().lut(4, 0, [0; 4], false);
}

#[test]
#[should_panic(expected = "bus line 16 does not exist")]
fn lut_input_line_out_of_range_panics() {
    FabricConfig::default().lut(0, 0, [16, 0, 0, 0], false);
}

#[test]
#[should_panic(expected = "external output 8 is not one of 8")]
fn external_output_out_of_range_panics() {
    FabricConfig::default().route_ext(8, 0);
}

#[test]
#[should_panic(expected = "bus line 16 does not exist")]
fn external_route_line_out_of_range_panics() {
    FabricConfig::default().route_ext(0, 16);
}

#[test]
#[should_panic(expected = "internal output 3 is not one of 3")]
fn internal_output_out_of_range_panics() {
    FabricConfig::default().route_int(3, 0);
}

#[test]
#[should_panic(expected = "bus line 16 does not exist")]
fn internal_route_line_out_of_range_panics() {
    FabricConfig::default().route_int(0, 16);
}
