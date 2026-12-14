// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-API, real-Brick regression tests for the three preload-only programs.
//! Optional RTL reproduction (requires iverilog/vvp):
//! cargo test -p protocol_emulator --test qdf_preloaded rtl_preloaded -- --ignored --nocapture
//! The generated harness, images, trace files and simulator remain under target/qdf_preloaded/rtl.

// Fixture and tool failures are test assertions, not production error handling.
#![allow(clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use protocol_emulator::asm::assemble;
use protocol_emulator::brick::Brick;
use protocol_emulator::cpu::Access;
use protocol_emulator::isa::{Cond, IMEM_WORDS, Instr, NOP_WORD, decode};
use protocol_emulator::qdf::{
    BookLevel, InstrumentDefinition, Message, Packet, Quaternion, WireCapture, WireSample,
};

const MIN_CLOCKS: u64 = 48; // Exactly 500 ns at 96 MHz; firmware deliberately budgets >=50.
const IDLE_CLOCKS: u64 = 96;
const MAX_CLOCKS: u64 = 100_000;

struct Vector {
    name: &'static str,
    assembly: &'static str,
    hex: &'static str,
    memory: &'static str,
    bytes: &'static str,
    instructions: usize,
    sram_words: usize,
}

const VECTORS: [Vector; 3] = [
    Vector {
        name: "qdf_1001",
        assembly: include_str!("../../../examples/qdf_1001.asm"),
        hex: include_str!("../../../examples/qdf_1001.hex"),
        memory: include_str!("../../../examples/qdf_1001.mem"),
        bytes: "2f000201e903000000f0d9ce1a1f00000e492a0041434d4520202020fe640f4c2a00dc05000001008d4f05020439b8",
        instructions: 62,
        sram_words: 16,
    },
    Vector {
        name: "qdf_1002",
        assembly: include_str!("../../../examples/qdf_1002.asm"),
        hex: include_str!("../../../examples/qdf_1002.hex"),
        memory: include_str!("../../../examples/qdf_1002.mem"),
        bytes: "12000001ea03000000ba740a1b1f0000b05e",
        instructions: 47,
        sram_words: 8,
    },
    Vector {
        name: "qdf_1003",
        assembly: include_str!("../../../examples/qdf_1003.asm"),
        hex: include_str!("../../../examples/qdf_1003.hex"),
        memory: include_str!("../../../examples/qdf_1003.mem"),
        bytes: "16000101eb03000000840f461b1f000004432a0097a2",
        instructions: 47,
        sram_words: 8,
    },
];

fn expected_bytes(vector: &Vector) -> Vec<u8> {
    vector
        .bytes
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("ASCII hex"), 16)
                .expect("valid fixture hex")
        })
        .collect()
}

fn hex_program(vector: &Vector) -> Vec<u16> {
    vector
        .hex
        .lines()
        .map(|line| u16::from_str_radix(line, 16).expect("instruction hex"))
        .collect()
}

fn raw_packet(vector: &Vector) -> Vec<u8> {
    let mut bytes = vector
        .memory
        .lines()
        .flat_map(|line| {
            u32::from_str_radix(line, 16)
                .expect("raw .mem u32")
                .to_le_bytes()
        })
        .collect::<Vec<_>>();
    let length = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    assert_eq!(bytes.len(), length.div_ceil(4) * 4);
    assert!(bytes[length..].iter().all(|byte| *byte == 0));
    bytes.truncate(length);
    assert_eq!(bytes, expected_bytes(vector));
    bytes
}

fn preload(vector: &Vector) -> Vec<u32> {
    let bytes = raw_packet(vector);
    let mut words = bytes
        .chunks(3)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .fold(1_u32 << (8 * chunk.len()), |word, (slot, byte)| {
                    word | (u32::from(byte.reverse_bits()) << (8 * slot))
                })
        })
        .collect::<Vec<_>>();
    words.resize(words.len().div_ceil(4) * 4, 0);
    assert_eq!(words.len(), vector.sram_words);
    assert!(
        words.len() <= 32,
        "real SRAM is 32 CPU words, not ISA's 128"
    );
    words
}

// Bit-wise polynomial division, independent of the host codec's byte recurrence.
fn reference_crc(bytes: &[u8]) -> u16 {
    let mut remainder = 0xffff_u32;
    for byte in bytes {
        for bit in (0..8).rev() {
            let feedback = (remainder >> 15) ^ u32::from((byte >> bit) & 1);
            remainder = (remainder << 1) & 0xffff;
            if feedback != 0 {
                remainder ^= 0x1021;
            }
        }
    }
    u16::try_from(remainder).expect("16-bit CRC")
}

#[test]
fn sources_hex_preloads_and_exact_spec_vectors_are_reproducible() {
    let spec = include_str!("../../../docs/quaternion_depth_feed_spec.md");
    let compact_spec = spec
        .split("## 9. Test vectors")
        .nth(1)
        .expect("published vectors section")
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>();
    for vector in &VECTORS {
        let listing = assemble(vector.assembly).expect("public assembler");
        let program = listing
            .iter()
            .map(|statement| statement.word)
            .collect::<Vec<_>>();
        assert_eq!(program.len(), vector.instructions);
        assert!(program.len() <= IMEM_WORDS);
        assert_eq!(
            program,
            hex_program(vector),
            "{} generated hex",
            vector.name
        );
        let image = preload(vector);
        let mut addresses = Vec::new();
        for word in program {
            let instruction = decode(word).expect("legal instruction");
            assert!(
                !matches!(
                    instruction,
                    Instr::Store { .. } | Instr::In { .. } | Instr::Wait { .. }
                ),
                "no SRAM stores or runtime feeder/input operations: {instruction:?}"
            );
            match instruction {
                Instr::Load { addr, .. } => {
                    assert!(usize::from(addr) < image.len());
                    addresses.push(addr);
                }

                Instr::Jmp { cond, .. } => {
                    assert!(!matches!(cond, Cond::PinHigh | Cond::PinLow));
                }
                _ => {}
            }
        }
        addresses.sort_unstable();
        assert_eq!(addresses, (0_u8..).take(image.len()).collect::<Vec<_>>());
        // Keep the hardware preload recipe in the program itself executable and accurate.
        for (address, word) in image.iter().enumerate() {
            assert!(vector.assembly.contains(&format!("{address}:{word:08X}")));
        }
        assert!(compact_spec.contains(vector.bytes));
        let bytes = raw_packet(vector);
        let crc_at = bytes.len() - 2;
        assert_eq!(
            reference_crc(&bytes[..crc_at]).to_le_bytes(),
            bytes[crc_at..]
        );
    }
    assert_eq!(reference_crc(b"123456789"), 0x29b1);
}

#[test]
fn vectors_preserve_timestamps_messages_and_semantic_values() {
    let messages = [
        vec![
            Message::Instrument(
                InstrumentDefinition::new(42, "ACME", -2, 100).expect("definition"),
            ),
            Message::Level(
                BookLevel::new(
                    42,
                    1500,
                    true,
                    0,
                    Quaternion::new(10125, 5, 2, 4).expect("quaternion"),
                )
                .expect("level"),
            ),
        ],
        vec![],
        vec![Message::Clear(42)],
    ];
    for (index, (vector, expected_messages)) in VECTORS.iter().zip(messages).enumerate() {
        let packet = Packet::decode(&raw_packet(vector)).expect("strict packet validation");
        assert_eq!(packet.header().channel, 1);
        assert_eq!(
            packet.header().seq_num,
            1001 + u32::try_from(index).expect("small index")
        );
        assert_eq!(
            packet.header().send_time,
            34_200_000_000_000 + u64::try_from(index).expect("small index") * 1_000_000_000
        );
        assert_eq!(packet.messages(), expected_messages);
    }
}

struct Session {
    trace: Vec<(u64, u8)>,
    loads: Vec<(u8, u32, u64)>,
}

fn run_brick(vector: &Vector, program: &[u16], pins_in: u8) -> Session {
    let image = preload(vector);
    let mut brick = Brick::new();
    let mut imem = program.to_vec();
    imem.resize(IMEM_WORDS, NOP_WORD);
    brick.load(&imem).expect("64-word IMEM");
    brick.set_pins_in(pins_in);
    for address in 0_u8..32 {
        brick.set_word(address, 0xa5a5_0000 | u32::from(address));
    }
    for (address, word) in (0_u8..32).zip(&image) {
        brick.set_word(address, *word);
    }
    let before = (0_u8..32)
        .map(|address| brick.word(address))
        .collect::<Vec<_>>();
    // From this point onwards the test only clocks and observes: no mailbox or data injection.
    let mut session = Session {
        trace: Vec::new(),
        loads: Vec::new(),
    };
    let mut pending_load = None;
    let mut active_seen = false;
    let mut idle_seen = false;
    let mut finish = None;
    for _ in 0..MAX_CLOCKS {
        brick.step().expect("firmware must not trap");
        let cycle = brick.cycles();
        let pins = brick.pins_out();
        session.trace.push((cycle, pins));
        if brick
            .cpu()
            .memory()
            .request()
            .is_some_and(|request| !request.write)
            && pending_load.is_none()
        {
            pending_load = Some(cycle);
        }
        if let Some(access) = brick.cpu().last_access() {
            assert!(
                matches!(access, Access::Load { .. }),
                "firmware may only read SRAM"
            );
            if let Access::Load { addr, value } = access {
                let first = pending_load
                    .take()
                    .expect("LD must traverse the actual SRAM port");
                session.loads.push((addr, value, cycle - first + 1));
            }
        }
        idle_seen |= pins == 4;
        active_seen |= idle_seen && pins & 4 == 0;
        if active_seen && pins == 4 && finish.is_none() {
            finish = Some(cycle);
        }
        if finish.is_some_and(|end| cycle - end >= IDLE_CLOCKS) {
            break;
        }
    }
    assert!(
        finish.is_some(),
        "{} must finish without a feeder",
        vector.name
    );
    let after = (0_u8..32)
        .map(|address| brick.word(address))
        .collect::<Vec<_>>();
    assert_eq!(
        before, after,
        "all SRAM must remain unchanged, including unused words"
    );
    assert_eq!(session.loads.len(), image.len());
    for ((address, value, clocks), (expected_address, expected_word)) in
        session.loads.iter().zip((0_u8..32).zip(image))
    {
        assert_eq!((*address, *value), (expected_address, expected_word));
        assert!(
            *clocks >= 5,
            "real Rust Brick SRAM access, not bare Cpu ideal memory"
        );
    }
    session
}

#[derive(Debug)]
struct Timing {
    duration: u64,
    setup: u64,
    hold: u64,
    initial_idle: u64,
    high_min: u64,
    high_max: u64,
    low_min: u64,
    low_max: u64,
}

// Independent MSB-first decoder plus timestamped checks at EVERY signal edge.
// WireCapture is also checked, but does not itself know timing.
fn audit_trace(trace: &[(u64, u8)], expected: &[u8]) -> Timing {
    let mut capture = WireCapture::new();
    let mut captured = Vec::new();
    let mut decoded = Vec::new();
    let mut accumulator = 0_u8;
    let mut bit_count = 0;
    let mut previous = 0_u8;
    let mut initialized = false;
    let mut active = false;
    let mut start = None;
    let mut end = None;
    let mut idle_at = 0;
    let mut falling_at = 0;
    let mut rising_at = 0;
    let mut data_at = 0;
    let mut highs = Vec::new();
    let mut lows = Vec::new();
    let mut setup = 0;
    let mut hold = 0;
    let mut initial_idle = 0;
    for &(cycle, pins) in trace {
        assert_eq!(pins & !7, 0, "unused outputs at clock {cycle}");
        if !initialized {
            initialized = pins == 4;
            idle_at = cycle;
            previous = pins;
            continue;
        }
        if previous & 4 != 0 && pins & 4 == 0 {
            assert!(start.is_none(), "exactly one packet, no accidental replay");
            assert_eq!(previous & 2, 0, "SCK low before CS assertion");
            assert_eq!(pins & 2, 0, "SCK low at CS assertion");
            active = true;
            start = Some(cycle);
            falling_at = cycle;
            data_at = cycle;
            initial_idle = cycle - idle_at;
            assert!(initial_idle >= MIN_CLOCKS, "initial CS high duration");
        }
        if previous & 1 != pins & 1 {
            assert_eq!(
                previous & 2,
                0,
                "DATA must not change at a falling clock edge"
            );
            assert_eq!(pins & 2, 0, "DATA changes only during the low phase");
            data_at = cycle;
        }
        if previous & 2 == 0 && pins & 2 != 0 {
            assert!(
                active && pins & 4 == 0,
                "rising edge only inside one CS window"
            );
            assert!(
                cycle - falling_at >= MIN_CLOCKS,
                "every SCK low phase at {cycle}"
            );
            assert!(
                cycle - data_at >= MIN_CLOCKS,
                "conservative DATA setup at {cycle}"
            );
            if highs.is_empty() {
                setup = cycle - start.expect("CS already asserted");
                assert!(setup >= MIN_CLOCKS, "CS setup");
            }
            lows.push(cycle - falling_at);
            rising_at = cycle;
            accumulator = (accumulator << 1) | (pins & 1);
            bit_count += 1;
            if bit_count == 8 {
                decoded.push(accumulator);
                accumulator = 0;
                bit_count = 0;
            }
        }
        if previous & 2 != 0 && pins & 2 == 0 {
            assert!(active, "no clocks while CS is high");
            assert!(
                cycle - rising_at >= MIN_CLOCKS,
                "every SCK high phase at {cycle}"
            );
            highs.push(cycle - rising_at);
            falling_at = cycle;
        }
        if previous & 4 == 0 && pins & 4 != 0 {
            assert!(active);
            assert_eq!(previous & 2, 0, "last falling edge precedes CS release");
            assert_eq!(pins, 4, "idle DATA/SCK low, CS high");
            assert_eq!(
                bit_count, 0,
                "no partial bytes or transmitted sentinel bits"
            );
            hold = cycle - falling_at;
            assert!(hold >= MIN_CLOCKS, "CS hold");
            end = Some(cycle);
            active = false;
        }
        if let Some(packet) = capture
            .sample(WireSample {
                cs: pins & 4 != 0,
                sck: pins & 2 != 0,
                data: pins & 1 != 0,
            })
            .expect("public wire decoder")
        {
            captured.push(packet);
        }
        if end.is_some() {
            assert_eq!(pins, 4, "one-shot completion holds idle forever");
        }
        previous = pins;
    }
    assert!(!active, "packet completed");
    assert_eq!(
        decoded, expected,
        "independently decoded exact wire bytes including CRC"
    );
    assert_eq!(
        captured,
        [expected],
        "public WireCapture agrees independently"
    );
    assert_eq!(highs.len(), expected.len() * 8);
    assert_eq!(lows.len(), expected.len() * 8);
    let finish = end.expect("CS release");
    assert!(trace.last().expect("trace").0 - finish >= IDLE_CLOCKS);
    Timing {
        duration: finish - start.expect("CS assertion"),
        setup,
        hold,
        initial_idle,
        high_min: *highs.iter().min().expect("rising edges"),
        high_max: *highs.iter().max().expect("rising edges"),
        low_min: *lows.iter().min().expect("falling edges"),
        low_max: *lows.iter().max().expect("falling edges"),
    }
}

fn report(vector: &Vector, implementation: &str, timing: &Timing) {
    let us = f64::from(u32::try_from(timing.duration).expect("bounded test duration")) / 96.0;
    println!(
        "{} {implementation}: CS-low {} clocks / {us:.6} us at 96 MHz; high {}..{}, low {}..{}, setup {}, hold {}, initial idle {} clocks",
        vector.name,
        timing.duration,
        timing.high_min,
        timing.high_max,
        timing.low_min,
        timing.low_max,
        timing.setup,
        timing.hold,
        timing.initial_idle
    );
}

#[test]
fn each_preloaded_program_emits_one_exact_packet_and_meets_every_edge_minimum() {
    for vector in &VECTORS {
        let program = hex_program(vector);
        let session = run_brick(vector, &program, 0);
        let timing = audit_trace(&session.trace, &expected_bytes(vector));
        assert!(timing.high_min >= 50 && timing.low_min >= 50);
        report(vector, "Rust Brick", &timing);
        // Inputs cannot act as a hidden READY/feeder handshake.
        let high_inputs = run_brick(vector, &program, 0xff);
        assert_eq!(session.trace, high_inputs.trace);
        assert_eq!(session.loads, high_inputs.loads);
    }
}

#[test]
#[ignore = "requires iverilog/vvp; leaves reproducible harness and traces in target/qdf_preloaded/rtl"]
fn rtl_preloaded_programs_emit_the_same_bytes_with_real_sram_latency() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root");
    let build = root.join("target/qdf_preloaded/rtl");
    fs::create_dir_all(&build).expect("isolated generated RTL artifacts");
    let bench = build.join("tb_qdf_preloaded.sv");
    fs::write(&bench, RTL_BENCH).expect("retain reproducible harness");
    let executable = build.join("qdf_preloaded.vvp");
    let sources = [
        "systemverilog/rtl/pe_pkg.sv",
        "systemverilog/rtl/pe_alu_slice.sv",
        "systemverilog/rtl/pe_nibble.sv",
        "systemverilog/rtl/pe_instruction_memory_bank.sv",
        "systemverilog/rtl/pe_instruction_memory.sv",
        "systemverilog/rtl/protocol_emulator.sv",
        "systemverilog/rtl/pe_cpu32.sv",
        "systemverilog/rtl/br_cpu_sram_client.sv",
        "systemverilog/rtl/br_sram_arbiter.sv",
        "systemverilog/rtl/br_efpga.sv",
        "systemverilog/rtl/br_efpga_client.sv",
        "systemverilog/rtl/etpu.sv",
        "systemverilog/rtl/etpu_port.sv",
        "systemverilog/rtl/etpu_single.sv",
        "fpga/br_sram_macro.sv",
        "systemverilog/rtl/br_brick.sv",
    ];
    let compiler = Command::new("iverilog")
        .args(["-g2012", "-s", "tb_qdf_preloaded", "-o"])
        .arg(&executable)
        .args(sources.iter().map(|source| root.join(source)))
        .arg(&bench)
        .output()
        .expect("iverilog must be installed for this opt-in test");
    fs::write(build.join("compile.log"), &compiler.stderr).expect("retain RTL compiler log");
    assert!(
        compiler.status.success(),
        "iverilog: {}",
        String::from_utf8_lossy(&compiler.stderr)
    );
    for vector in &VECTORS {
        let program_path = build.join(format!("{}.hex", vector.name));
        let sram_path = build.join(format!("{}.sram", vector.name));
        let trace_path = build.join(format!("{}.trace", vector.name));
        let mut program = hex_program(vector);
        program.resize(IMEM_WORDS, NOP_WORD);
        let image = preload(vector);
        let sram = (0_u8..32)
            .map(|address| {
                image
                    .get(usize::from(address))
                    .copied()
                    .unwrap_or(0xa5a5_0000 | u32::from(address))
            })
            .map(|word| format!("{word:08X}\n"))
            .collect::<String>();
        fs::write(&sram_path, sram).expect("complete startup SRAM image");
        fs::write(
            &program_path,
            program
                .iter()
                .map(|word| format!("{word:04X}\n"))
                .collect::<String>(),
        )
        .expect("complete 64-word instruction image");
        let simulation = Command::new("vvp")
            .arg(&executable)
            .arg(format!("+PROGRAM={}", program_path.display()))
            .arg(format!("+SRAM={}", sram_path.display()))
            .arg(format!("+TRACE={}", trace_path.display()))
            .output()
            .expect("vvp must be installed for this opt-in test");
        fs::write(
            build.join(format!("{}.log", vector.name)),
            &simulation.stdout,
        )
        .expect("retain simulation output");
        assert!(
            simulation.status.success(),
            "RTL {}: {} {}",
            vector.name,
            String::from_utf8_lossy(&simulation.stdout),
            String::from_utf8_lossy(&simulation.stderr)
        );
        let text = fs::read_to_string(&trace_path).expect("real RTL pin trace");
        let trace = text
            .lines()
            .map(|line| {
                let fields = line.split_whitespace().collect::<Vec<_>>();
                assert_eq!(fields.len(), 3);
                let cycle = fields[0].parse::<u64>().expect("decimal RTL cycle");
                let pc = u8::from_str_radix(fields[1], 16).expect("known RTL PC");
                assert!(pc < 64);
                (
                    cycle,
                    u8::from_str_radix(fields[2], 16).expect("known RTL pins"),
                )
            })
            .collect::<Vec<_>>();
        let timing = audit_trace(&trace, &expected_bytes(vector));
        assert!(timing.high_min >= 50 && timing.low_min >= 50);
        report(vector, "SystemVerilog Brick", &timing);
    }
}

// No modified DUT: full production CPU/client/arbiter/fabric/eTPU plus FPGA SRAM model.
// Hierarchical writes below are STARTUP PRELOAD ONLY, while rst_n is low. They are
// not a proposed TT loader. All SRAM writes after start are fatal; every word is
// compared at completion, including poisoned unused memory. Rust audits every edge.
const RTL_BENCH: &str = r#"`timescale 1ns/1ps
module tb_qdf_preloaded;
  reg clk = 0;
  always #(1000.0 / 192.0) clk = ~clk;
  reg rst_n = 0;
  reg imem_we = 0;
  reg [5:0] imem_addr = 0;
  reg [15:0] imem_data = 0;
  wire [7:0] pins_out;
  wire [5:0] pc;
  wire trap;
  wire [5:0] trap_pc;
  wire [15:0] trap_word;
  reg [15:0] program_image [0:63];
  reg [31:0] sram_image [0:31];
  reg [7:0] previous = 0;
  integer i, trace_file, cycles = 0, completed = 0;
  integer frames = 0;
  reg idle_seen = 0;
  reg active = 0;
  string program_path, sram_path, trace_path;

  br_brick dut (
    .clk(clk), .rst_n(rst_n), .pins_in(8'hff), .pins_out(pins_out), .pc(pc),
    .imem_we(imem_we), .imem_addr(imem_addr), .imem_data(imem_data),
    .trap(trap), .trap_pc(trap_pc), .trap_word(trap_word),
    .carry_lo_in(1'b0), .zero_lo_in(1'b1),
    .shl_lo_in_f(1'b0), .shl_lo_in_q(1'b0),
    .shr_hi_in_f(1'b0), .shr_hi_in_q(1'b0),
    .flag_c_hi_in(1'b0), .flag_z_hi_in(1'b0),
    .ext_in(32'b0), .cfg_shift(4'b0), .cfg_in(4'b0), .cfg_update(4'b0)
  );

  initial begin
    if (!$value$plusargs("PROGRAM=%s", program_path) ||
        !$value$plusargs("SRAM=%s", sram_path) ||
        !$value$plusargs("TRACE=%s", trace_path)) $fatal(1, "missing paths");
    $readmemh(program_path, program_image);
    $readmemh(sram_path, sram_image);
    trace_file = $fopen(trace_path, "w");
    if (!trace_file) $fatal(1, "cannot open trace");
    for (i = 0; i < 64; i = i + 1) begin
      @(negedge clk);
      imem_we = 1;
      imem_addr = i;
      imem_data = program_image[i];
    end
    @(negedge clk);
    imem_we = 0;
    for (i = 0; i < 32; i = i + 1) begin
      dut.data_sram.mem[2*i] = sram_image[i][15:0];
      dut.data_sram.mem[2*i+1] = sram_image[i][31:16];
    end
    repeat (2) @(negedge clk);
    rst_n = 1;
  end

  always @(posedge clk) begin
    if (rst_n) begin
      if (dut.sram_ce && dut.sram_we) $fatal(1, "runtime SRAM write");
      #1;
      cycles = cycles + 1;
      if (trap) $fatal(1, "CPU trap pc=%h word=%h", trap_pc, trap_word);
      if ((^pins_out) === 1'bx) $fatal(1, "unknown output");
      $fdisplay(trace_file, "%0d %02h %02h", cycles, pc, pins_out);
      if (pins_out == 4) idle_seen = 1;
      if (idle_seen && previous[2] && !pins_out[2]) begin
        frames = frames + 1;
        if (frames != 1) $fatal(1, "more than one packet");
        active = 1;
      end
      if (active && !previous[2] && pins_out[2]) begin
        completed = cycles;
        active = 0;
      end
      if (completed != 0 && pins_out != 4) $fatal(1, "not idle after packet");
      if (completed != 0 && cycles - completed >= 96) begin
        for (i = 0; i < 32; i = i + 1) begin
          if ({dut.data_sram.mem[2*i+1], dut.data_sram.mem[2*i]} !== sram_image[i])
            $fatal(1, "SRAM word %0d changed", i);
        end
        $fclose(trace_file);
        $display("PASS one preloaded frame, unchanged SRAM, %0d clocks", cycles);
        $finish;
      end
      if (cycles >= 100000) $fatal(1, "one-shot timeout");
      previous = pins_out;
    end
  end
endmodule
"#;
