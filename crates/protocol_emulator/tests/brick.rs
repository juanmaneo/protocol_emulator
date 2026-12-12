// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the revised single-brick model: one CPU, one shared SRAM, one eFPGA and one eTPU.

#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::asm::assemble;
use protocol_emulator::brick::{Brick, EtpuJob, FabricConfig};
use protocol_emulator::cpu::Trap;

fn words(source: &str) -> Vec<u16> {
    assemble(source)
        .expect("program assembles")
        .iter()
        .map(|instruction| instruction.word)
        .collect()
}

fn brick_with(source: &str) -> Brick {
    let mut brick = Brick::new();
    brick.load(&words(source)).expect("program fits");
    brick
}

fn run(brick: &mut Brick, clocks: usize) {
    for _ in 0..clocks {
        brick.step().expect("no trap");
    }
}

fn start_config() -> FabricConfig {
    let mut config = FabricConfig::default();
    config.route_ext(0, 1);
    config
}

fn run_job(brick: &mut Brick) -> usize {
    let mut busy_clocks = 0;
    for _ in 0..256 {
        busy_clocks += usize::from(brick.etpu_busy());
        brick.step().expect("no trap");
        if brick.etpu_done() {
            return busy_clocks;
        }
    }
    panic!("eTPU job did not finish");
}

#[test]
fn one_sram_maps_32_cpu_words_low_half_first_and_rejects_aliasing() {
    let mut brick = Brick::new();
    for addr in 0..32u8 {
        let value = 0xA500_0000 | u32::from(addr);
        brick.set_word(addr, value);
        assert_eq!(brick.word(addr), value);
        assert_eq!(brick.sram(addr * 2), value as u16);
        assert_eq!(brick.sram(addr * 2 + 1), (value >> 16) as u16);
    }

    brick.set_word(32, 0xDEAD_BEEF);
    assert_eq!(brick.word(32), 0);
    assert_eq!(brick.sram(0), 0);
}

#[test]
fn cpu_load_store_uses_one_sram_and_out_of_range_reads_zero() {
    let mut brick =
        brick_with("\n        ld r1, 31\n        ld r2, 32\n        st r1, 30\ndone:   jmp done");
    brick.set_word(31, 0xCAFE_F00D);
    run(&mut brick, 80);
    assert_eq!(brick.cpu().reg(1), 0xCAFE_F00D);
    assert_eq!(brick.cpu().reg(2), 0);
    assert_eq!(brick.word(30), 0xCAFE_F00D);
}

#[test]
fn etpu_runs_one_job_through_its_single_sram_client() {
    let job = EtpuJob::default();
    let mut brick = Brick::with_job(job);
    brick.set_sram(0, 0xFE03);
    brick.set_sram(1, 0x0401);
    brick.set_sram(2, 0xFF05);
    brick.set_sram(3, 0x02FD);
    brick.load_config(&start_config()).expect("no trap");

    brick.set_ext_in(1);
    assert_eq!(run_job(&mut brick), 34);
    assert_eq!(brick.sram(4), 4);
    assert_eq!(brick.sram(5), 0);
    assert_eq!(brick.sram(6), 6);
    assert_eq!(brick.sram(7), 0);
    assert_eq!(brick.word(2), 4);
}

#[test]
fn cpu_observes_etpu_writeback_through_the_shared_sram() {
    let mut brick = brick_with("ld r1, 2\nloop: jmp 0");
    brick.set_sram(0, 0xFE03);
    brick.set_sram(1, 0x0401);
    brick.set_sram(2, 0xFF05);
    brick.set_sram(3, 0x02FD);
    brick.load_config(&start_config()).expect("no trap");

    brick.set_ext_in(1);
    for _ in 0..128 {
        brick.step().expect("no trap");
        if brick.etpu_done() {
            break;
        }
    }
    assert!(brick.etpu_done(), "eTPU result writes completed");
    assert_eq!(brick.sram(4), 4);
    assert_eq!(brick.sram(5), 0);

    run(&mut brick, 32);
    assert_eq!(brick.cpu().reg(1), 4);
}

#[test]
fn serial_efpga_client_shares_the_sram_and_returns_written_data() {
    let mut config = FabricConfig::default();
    config.route_int(0, 1); // bit_in from ext_in[0]
    config.route_int(1, 2); // shift from ext_in[1]
    config.route_int(2, 3); // go from ext_in[2]
    config.route_ext(0, 13); // busy
    config.route_ext(1, 14); // response MSB

    let mut brick = brick_with("done: jmp done");
    brick.load_config(&config).expect("no trap");
    let command = (1u32 << 22) | (9 << 16) | 0xBEEF;
    for bit in (0..23).rev() {
        brick.set_ext_in(2 | (((command >> bit) & 1) as u8));
        brick.step().expect("no trap");
    }
    brick.set_ext_in(4);
    brick.step().expect("no trap");
    brick.set_ext_in(0);

    for _ in 0..8 {
        if brick.ext_out() & 1 == 0 {
            break;
        }
        brick.step().expect("no trap");
    }
    assert_eq!(brick.sram(9), 0xBEEF);
    assert_eq!(brick.ext_out() & 1, 0);
}

#[test]
fn cpu_and_accelerators_share_one_arbitrated_memory_without_cpu_traps() {
    let mut brick = brick_with("ld r1, 0\ndone: jmp done");
    brick.set_word(0, 0x1234_5678);
    for _ in 0..32 {
        let result: Result<(), Trap> = brick.step();
        assert!(result.is_ok());
    }
    assert_eq!(brick.cpu().reg(1), 0x1234_5678);
}
