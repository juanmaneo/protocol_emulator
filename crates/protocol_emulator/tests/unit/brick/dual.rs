// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use protocol_emulator::brick::{Brick, EtpuJob, FabricConfig};

fn run_etpu_job(brick: &mut Brick) {
    let mut completed = false;
    for _ in 0..256 {
        brick.step().expect("brick runs without a CPU trap");
        if brick.etpu_done() {
            completed = true;
            break;
        }
    }
    assert!(completed, "the eTPU job completes within the cycle budget");
}

fn configured_brick(job: EtpuJob) -> Brick {
    let mut config = FabricConfig::default();
    config.route_ext(0, 1);
    let mut brick = Brick::with_job(job);
    brick
        .load_config(&config)
        .expect("configuration runs without a trap");
    brick.set_ext_in(1);
    brick
}

#[test]
fn public_brick_runs_the_default_matrix_job_and_writes_results() {
    let mut brick = configured_brick(EtpuJob::default());
    brick.set_sram(0, 0xFE03);
    brick.set_sram(1, 0x0401);
    brick.set_sram(2, 0xFF05);
    brick.set_sram(3, 0x02FD);

    run_etpu_job(&mut brick);

    assert_eq!(brick.sram(4), 4, "the first result is written");
    assert_eq!(brick.sram(5), 0, "the first result high half is written");
    assert_eq!(brick.sram(6), 6, "the second result is written");
    assert_eq!(brick.sram(7), 0, "the second result high half is written");
}

#[test]
fn public_brick_completes_a_job_with_no_stream_words() {
    let job = EtpuJob {
        stream_count: 0,
        ..EtpuJob::default()
    };
    let mut brick = configured_brick(job);
    for addr in 4..8 {
        brick.set_sram(addr, u16::MAX);
    }

    run_etpu_job(&mut brick);

    for addr in 4..8 {
        assert_eq!(brick.sram(addr), 0, "empty stream writes a zero result");
    }
}
