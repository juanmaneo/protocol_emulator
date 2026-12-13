// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use protocol_emulator::asm::assemble;
use protocol_emulator::brick::Brick;

#[test]
fn public_cpu_memory_accesses_outside_the_map_read_zero_and_do_not_write_sram() {
    let program = assemble("ld r1, 32\nst r1, 127\nloop: jmp loop")
        .expect("program assembles")
        .iter()
        .map(|instruction| instruction.word)
        .collect::<Vec<_>>();
    let mut brick = Brick::new();
    brick
        .load(&program)
        .expect("program fits instruction memory");
    brick.set_sram(0, 0xBEEF);
    brick.set_sram(63, 0xCAFE);

    for _ in 0..80 {
        brick.step().expect("program runs without a trap");
    }

    assert_eq!(brick.cpu().reg(1), 0, "out-of-range CPU reads return zero");
    assert_eq!(
        brick.sram(0),
        0xBEEF,
        "out-of-range writes do not alias word zero"
    );
    assert_eq!(
        brick.sram(63),
        0xCAFE,
        "out-of-range writes do not alias the last word"
    );
}
